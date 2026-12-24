//! What a non-player process does with its turn.

use crate::content::{self, Faction, Kind};
use crate::entity::Pid;
use crate::event::Event;
use crate::game::combat::Removal;
use crate::game::{ACTION_COST, Game};
use crate::grid::{Dir, Grid, Pos};
use crate::path::{self, UNREACHABLE};

/// Walking distances computed once per step and shared by every actor.
pub(crate) struct Flows {
    /// To the nearest of the player and their allies.
    pub friends: Grid<u16>,
    /// To the player alone.
    pub player: Grid<u16>,
}

/// Allies chase a hostile only if it is within this many steps.
const ALLY_CHASE_RANGE: u16 = 6;
/// Allies stay within this distance of the player when idle.
const ALLY_LEASH: i32 = 2;

/// Runs one turn for `pid` and returns its cost.
pub(crate) fn act(g: &mut Game, pid: Pid, flows: &Flows, ev: &mut Vec<Event>) -> u32 {
    let Some(me) = g.entity_mut(pid) else {
        return ACTION_COST;
    };
    me.age += 1;
    let kind = me.kind;
    if me.puppet > 0 {
        me.puppet -= 1;
        if me.puppet == 0 {
            ev.push(Event::Untraced { pid, kind });
        } else {
            ally(g, pid, flows, ev);
        }
        return ACTION_COST;
    }
    match kind.faction() {
        Faction::Hostile => hostile(g, pid, flows, ev),
        Faction::Ally => ally(g, pid, flows, ev),
        Faction::Kernel => oom_killer(g, pid, ev),
        Faction::Player => {}
    }
    ACTION_COST
}

fn hostile(g: &mut Game, pid: Pid, flows: &Flows, ev: &mut Vec<Event>) {
    let Some(me) = g.entity(pid) else { return };
    let (kind, pos, awake, age) = (me.kind, me.pos, me.awake, me.age);
    let player_pos = g.player_pos();
    let proto = kind.proto();

    // A leak leaks whether or not anyone is watching.
    if kind == Kind::Leak
        && age.is_multiple_of(content::LEAK_PERIOD)
        && let Some(e) = g.entity_mut(pid)
        && e.rss_max < content::LEAK_CAP
    {
        e.rss_max += 1;
        e.rss += 1;
    }

    if kind == Kind::Cron {
        // Dormant until the schedule fires; then it hunts for a while.
        if !awake {
            return;
        }
        if let Some(e) = g.entity_mut(pid) {
            e.timer = e.timer.saturating_sub(1);
            if e.timer == 0 {
                e.awake = false;
                return;
            }
        }
    } else if !awake {
        // Field of view is symmetric, so "the player sees my cell" doubles
        // as "I have line of sight to the player".
        if g.map.is_visible(pos) && pos.dist2(player_pos) <= proto.sight * proto.sight {
            if let Some(e) = g.entity_mut(pid) {
                e.awake = true;
            }
            ev.push(Event::Woke { pid, kind, pos });
        }
        return;
    }

    match kind {
        Kind::Race => {
            // Sometimes two turns to your one, sometimes none.
            let nice = if g.rng.chance(1, 2) { -8 } else { 8 };
            if let Some(e) = g.entity_mut(pid) {
                e.nice = nice;
            }
        }
        Kind::ForkBomb => {
            if fork_bomb(g, pid, pos, ev) {
                return;
            }
        }
        Kind::Supervisor => {
            supervisor(g, pid, pos, age, flows, ev);
            return;
        }
        Kind::Daemon => {
            // Signals the player from its post if it has a line to them.
            let in_range = pos.cheb(player_pos) <= content::DAEMON_RANGE && g.map.is_visible(pos);
            if in_range && pos.cheb(player_pos) > 1 {
                g.shoot(pid, g.player, ev);
                return;
            }
        }
        Kind::Scheduler => scheduler(g, pid, pos, age, ev),
        _ => {}
    }

    // Attack an adjacent friend, the player for preference.
    let victim = g
        .entities
        .iter()
        .filter(|e| e.is_friend() && e.pos.cheb(pos) <= 1)
        .min_by_key(|e| (!e.is_player(), e.pid))
        .map(|e| e.pid);
    if let Some(victim) = victim {
        g.attack(pid, victim, ev);
        return;
    }
    if kind.stationary() {
        return;
    }

    match kind {
        Kind::Orphan if g.rng.chance(1, 4) => {
            let dir = Dir::ALL[g.rng.below(8) as usize];
            try_move(g, pid, pos, pos.step(dir), ev);
        }
        Kind::WildPointer if pos.cheb(player_pos) > 2 && g.rng.chance(1, 4) => {
            if !dereference(g, pid, pos, player_pos, ev) {
                approach(g, pid, pos, &flows.friends, ev);
            }
        }
        _ => approach(g, pid, pos, &flows.friends, ev),
    }
}

/// Splits in two if it is time. Returns whether it did.
fn fork_bomb(g: &mut Game, pid: Pid, pos: Pos, ev: &mut Vec<Event>) -> bool {
    let Some(e) = g.entity_mut(pid) else {
        return false;
    };
    e.timer += 1;
    if e.timer < content::FORK_BOMB_PERIOD {
        return false;
    }
    e.timer = 0;
    let (rss, now) = (e.rss, e.vruntime);
    if rss < content::FORK_BOMB_MIN_RSS || g.entities.len() >= content::PROCESS_LIMIT {
        return false;
    }
    let Some(spot) = g.free_neighbour(pos) else {
        return false;
    };
    let half = rss / 2;
    if let Some(e) = g.entity_mut(pid) {
        e.rss -= half;
        e.rss_max = e.rss;
    }
    let child = g.spawn(Kind::ForkBomb, spot, now);
    if let Some(c) = g.entity_mut(child) {
        c.rss = half;
        c.rss_max = half;
        c.awake = true;
        c.ppid = pid;
    }
    ev.push(Event::Split {
        parent: pid,
        child,
        pos: spot,
    });
    true
}

/// Restarts dead daemons and keeps out of reach.
fn supervisor(g: &mut Game, pid: Pid, pos: Pos, age: u32, flows: &Flows, ev: &mut Vec<Event>) {
    if age.is_multiple_of(u32::from(content::SUPERVISOR_PERIOD)) {
        // A zombie of its own marks a daemon that needs restarting.
        let post = g
            .entities
            .iter()
            .filter(|z| z.kind == Kind::Zombie && z.ppid == pid)
            .map(|z| (z.pid, z.home))
            .find(|(_, home)| g.map.passable(*home) && g.entity_at(*home).is_none());
        if let Some((zombie, home)) = post
            && let Some(now) = g.entity(pid).map(|e| e.vruntime)
        {
            // Restarting it reaps the zombie it left.
            g.remove(zombie, Removal::Oom, ev);
            let daemon = g.spawn(Kind::Daemon, home, now);
            if let Some(d) = g.entity_mut(daemon) {
                d.ppid = pid;
                d.home = home;
                d.awake = true;
            }
            ev.push(Event::Respawned {
                pid: daemon,
                pos: home,
            });
            return;
        }
    }
    let near = flows.friends.get(pos).copied().unwrap_or(UNREACHABLE);
    if near > content::SUPERVISOR_SHY as u16 {
        return;
    }
    // Back away: step to the free neighbour furthest from any friend.
    let away = Dir::ALL
        .into_iter()
        .map(|d| pos.step(d))
        .filter(|p| g.map.passable(*p) && g.entity_at(*p).is_none())
        .filter(|p| flows.friends[*p] != UNREACHABLE && flows.friends[*p] > near)
        .max_by_key(|p| (flows.friends[*p], std::cmp::Reverse((p.y, p.x))));
    match away {
        Some(to) => {
            try_move(g, pid, pos, to, ev);
        }
        None => {
            // Cornered: fight.
            let victim = g
                .entities
                .iter()
                .filter(|e| e.is_friend() && e.pos.cheb(pos) <= 1)
                .min_by_key(|e| (!e.is_player(), e.pid))
                .map(|e| e.pid);
            if let Some(victim) = victim {
                g.attack(pid, victim, ev);
            }
        }
    }
}

/// The scheduler's two tricks, on their own timers. It still moves and
/// attacks afterwards.
fn scheduler(g: &mut Game, pid: Pid, pos: Pos, age: u32, ev: &mut Vec<Event>) {
    if age.is_multiple_of(u32::from(content::SCHED_RENICE_PERIOD)) && !g.class.unslowable() {
        g.slow = content::SCHED_RENICE_TICKS;
        g.refresh_nice();
        ev.push(Event::Reniced { ticks: g.slow });
    }
    if age.is_multiple_of(u32::from(content::SCHED_IRQ_PERIOD)) {
        let alive = g.entities.iter().filter(|e| e.kind == Kind::Irq).count();
        if alive < content::SCHED_IRQ_MAX
            && g.entities.len() < content::PROCESS_LIMIT
            && let Some(spot) = g.free_neighbour(pos)
            && let Some(now) = g.entity(pid).map(|e| e.vruntime)
        {
            let irq = g.spawn(Kind::Irq, spot, now);
            if let Some(e) = g.entity_mut(irq) {
                e.awake = true;
                e.ppid = pid;
            }
            ev.push(Event::IrqRaised {
                pid: irq,
                pos: spot,
            });
        }
    }
}

/// A fork of the player, or a traced hostile: fights what is next to it,
/// chases what is close, and otherwise stays near the player.
fn ally(g: &mut Game, pid: Pid, flows: &Flows, ev: &mut Vec<Event>) {
    let Some(me) = g.entity(pid) else { return };
    let (pos, stationary) = (me.pos, me.kind.stationary());

    let worth_hitting = |e: &crate::entity::Entity| e.is_hostile() && !e.kind.invulnerable();
    let adjacent_foe = g
        .entities
        .iter()
        .filter(|e| worth_hitting(e) && e.pos.cheb(pos) <= 1)
        .map(|e| e.pid)
        .min();
    if let Some(foe) = adjacent_foe {
        g.attack(pid, foe, ev);
        return;
    }
    if stationary {
        return;
    }

    let foes: Vec<Pos> = g
        .entities
        .iter()
        .filter(|e| worth_hitting(e) && g.map.is_visible(e.pos))
        .map(|e| e.pos)
        .collect();
    if !foes.is_empty() {
        let flow = path::flow_map(g.map.w(), g.map.h(), &foes, |p| g.map.passable(p));
        if flow[pos] <= ALLY_CHASE_RANGE {
            approach(g, pid, pos, &flow, ev);
            return;
        }
    }

    if pos.cheb(g.player_pos()) > ALLY_LEASH {
        approach(g, pid, pos, &flows.player, ev);
    }
}

/// The OOM killer walks straight at whichever process holds the most
/// memory, through anything, and kills it on contact. It re-picks its target
/// every turn, and leaves once pressure has eased.
fn oom_killer(g: &mut Game, pid: Pid, ev: &mut Vec<Event>) {
    let permille = g.pressure();
    if permille < content::OOM_OFF {
        g.entities.retain(|e| e.pid != pid);
        ev.push(Event::OomDone { permille });
        return;
    }
    let Some(me) = g.entity(pid) else { return };
    let pos = me.pos;
    let Some(target) = g.oom_target() else {
        // Nothing left that it may kill: it does not wait around in the way.
        g.entities.retain(|e| e.pid != pid);
        ev.push(Event::OomDone { permille });
        return;
    };
    let (target_pid, target_pos) = (target.pid, target.pos);

    if pos.cheb(target_pos) <= 1 {
        g.oom_kill(target_pid, ev);
        return;
    }

    // Terrain does not matter to it: only other processes are in its way,
    // and it finds the shortest way round them.
    let occupied: Vec<Pos> = g.entities.iter().map(|e| e.pos).collect();
    let flow = path::flow_map(g.map.w(), g.map.h(), &[target_pos], |p| {
        !occupied.contains(&p)
    });
    if let Some(to) = path::downhill(&flow, pos, |p| !occupied.contains(&p)) {
        if let Some(e) = g.entity_mut(pid) {
            e.pos = to;
        }
        ev.push(Event::Moved { pid, from: pos, to });
    }
}

fn try_move(g: &mut Game, pid: Pid, from: Pos, to: Pos, ev: &mut Vec<Event>) -> bool {
    if !g.map.passable(to) || g.entity_at(to).is_some() {
        return false;
    }
    if let Some(e) = g.entity_mut(pid) {
        e.pos = to;
    }
    ev.push(Event::Moved { pid, from, to });
    true
}

fn approach(g: &mut Game, pid: Pid, pos: Pos, flow: &Grid<u16>, ev: &mut Vec<Event>) {
    let next = path::downhill(flow, pos, |p| g.map.passable(p) && g.entity_at(p).is_none());
    if let Some(to) = next {
        try_move(g, pid, pos, to, ev);
    }
}

/// A wild pointer jumps to a random free cell near the player.
fn dereference(g: &mut Game, pid: Pid, from: Pos, player_pos: Pos, ev: &mut Vec<Event>) -> bool {
    for _ in 0..8 {
        let to = Pos::new(
            player_pos.x + g.rng.range(-3, 3),
            player_pos.y + g.rng.range(-3, 3),
        );
        if to == from || !g.map.passable(to) || g.entity_at(to).is_some() {
            continue;
        }
        let Some(e) = g.entity_mut(pid) else {
            return false;
        };
        e.pos = to;
        let kind = e.kind;
        let addr = g.addr(to);
        ev.push(Event::Teleported {
            pid,
            kind,
            from,
            to,
            addr,
        });
        return true;
    }
    false
}
