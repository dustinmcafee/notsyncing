//! What a non-player process does with its turn.

use crate::content::{Faction, Kind, LEAK_CAP, LEAK_PERIOD, OOM_OFF};
use crate::entity::Pid;
use crate::event::Event;
use crate::game::{ACTION_COST, Game};
use crate::grid::{Dir, Grid, Pos};
use crate::path;

/// Walking distances computed once per step and shared by every actor.
pub(crate) struct Flows {
    /// To the nearest of the player and their forks.
    pub friends: Grid<u16>,
    /// To the player alone.
    pub player: Grid<u16>,
}

/// Children chase a hostile only if it is within this many steps.
const CHILD_CHASE_RANGE: u16 = 6;
/// Children stay within this distance of the player when idle.
const CHILD_LEASH: i32 = 2;

/// Runs one turn for `pid` and returns its cost.
pub(crate) fn act(g: &mut Game, pid: Pid, flows: &Flows, ev: &mut Vec<Event>) -> u32 {
    let Some(me) = g.entity_mut(pid) else {
        return ACTION_COST;
    };
    me.age += 1;
    match me.faction() {
        Faction::Hostile => hostile(g, pid, flows, ev),
        Faction::Ally => child(g, pid, flows, ev),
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
        && age.is_multiple_of(LEAK_PERIOD)
        && let Some(e) = g.entity_mut(pid)
        && e.rss_max < LEAK_CAP
    {
        e.rss_max += 1;
        e.rss += 1;
    }

    if !awake {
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

/// A fork of the player: fights what is next to it, chases what is close,
/// and otherwise stays near its parent.
fn child(g: &mut Game, pid: Pid, flows: &Flows, ev: &mut Vec<Event>) {
    let Some(me) = g.entity(pid) else { return };
    let pos = me.pos;

    let adjacent_foe = g
        .entities
        .iter()
        .filter(|e| e.is_hostile() && e.pos.cheb(pos) <= 1)
        .map(|e| e.pid)
        .min();
    if let Some(foe) = adjacent_foe {
        g.attack(pid, foe, ev);
        return;
    }

    let foes: Vec<Pos> = g
        .entities
        .iter()
        .filter(|e| e.is_hostile() && g.map.is_visible(e.pos))
        .map(|e| e.pos)
        .collect();
    if !foes.is_empty() {
        let flow = path::flow_map(g.map.w(), g.map.h(), &foes, |p| g.map.passable(p));
        if flow[pos] <= CHILD_CHASE_RANGE {
            approach(g, pid, pos, &flow, ev);
            return;
        }
    }

    if pos.cheb(g.player_pos()) > CHILD_LEASH {
        approach(g, pid, pos, &flows.player, ev);
    }
}

/// The OOM killer walks straight at whichever process holds the most
/// memory, through anything, and kills it on contact. It re-picks its target
/// every turn, and leaves once pressure has eased.
fn oom_killer(g: &mut Game, pid: Pid, ev: &mut Vec<Event>) {
    let permille = g.pressure();
    if permille < OOM_OFF {
        g.entities.retain(|e| e.pid != pid);
        ev.push(Event::OomDone { permille });
        return;
    }
    let Some(me) = g.entity(pid) else { return };
    let pos = me.pos;
    let Some(target) = g.oom_target() else { return };
    let (target_pid, target_pos) = (target.pid, target.pos);

    if pos.cheb(target_pos) <= 1 {
        g.oom_kill(target_pid, ev);
        return;
    }

    let dx = (target_pos.x - pos.x).signum();
    let dy = (target_pos.y - pos.y).signum();
    for (sx, sy) in [(dx, dy), (dx, 0), (0, dy)] {
        if (sx, sy) == (0, 0) {
            continue;
        }
        let to = Pos::new(pos.x + sx, pos.y + sy);
        if g.map.in_bounds(to) && g.entity_at(to).is_none() {
            if let Some(e) = g.entity_mut(pid) {
                e.pos = to;
            }
            ev.push(Event::Moved { pid, from: pos, to });
            return;
        }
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
