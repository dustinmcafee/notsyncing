//! Tests for the game loop. Helpers live here; the tests are grouped by
//! subject in the submodules.

mod basics;
mod bestiary;
mod classes;
mod floors;
mod items;
mod memory;
mod syscalls;

use super::memory::{OOM_SPAWN_RING, RECLAIM_CREDIT_MB};
use super::*;
use crate::content::*;
use crate::entity::{OOM_KILLER_PID, Pickup, Pid};
use crate::path::UNREACHABLE;

const NO_PRESSURE: Rules = Rules {
    pressure: false,
    populate: true,
};
const BARE: Rules = Rules {
    pressure: false,
    populate: false,
};
const PRESSURE_ONLY: Rules = Rules {
    pressure: true,
    populate: false,
};

/// Checks everything that must hold after any step.
fn check_invariants(g: &Game) {
    assert_eq!(g.entities.iter().filter(|e| e.is_player()).count(), 1);
    assert!(g.entities.iter().filter(|e| e.is_kernel()).count() <= 1);
    assert!(
        g.entities.len() <= PROCESS_LIMIT + 2,
        "{} processes",
        g.entities.len()
    );
    assert!(g.children().count() + g.dead_children.len() <= g.max_children());
    assert!((0..=CPU_MAX).contains(&g.cpu), "cpu {}", g.cpu);
    assert!((0..=1000).contains(&g.pressure()));
    assert!(g.handlers <= HANDLERS_MAX);
    assert!(g.swapped >= 0);
    assert!(
        matches!(g.map.tiles[g.map.exit], Tile::Exit | Tile::Gate),
        "the exit was destroyed"
    );
    if g.map.gate_shut() {
        assert!(g.boss().is_some(), "a shut gate needs a living guardian");
    }
    let mut learned = g.learned.clone();
    learned.sort();
    learned.dedup();
    assert_eq!(
        learned.len(),
        g.learned.len(),
        "a syscall was learned twice"
    );

    for (i, e) in g.entities.iter().enumerate() {
        if e.is_kernel() {
            assert!(g.map.in_bounds(e.pos));
        } else {
            assert!(g.map.passable(e.pos), "{:?} stands on a solid cell", e.kind);
            assert!(
                e.rss <= e.rss_max,
                "{:?} rss {} > max {}",
                e.kind,
                e.rss,
                e.rss_max
            );
            assert!(
                e.rss > 0 || (e.is_player() && g.is_over()),
                "{:?} at {} rss",
                e.kind,
                e.rss
            );
        }
        assert!((sched::NICE_MIN..=sched::NICE_MAX).contains(&e.nice));
        match e.kind {
            Kind::Leak => assert!(e.rss_max <= LEAK_CAP),
            Kind::Zombie => assert!(
                g.entity(e.ppid).is_some_and(|s| s.kind == Kind::Supervisor),
                "a zombie outlived its supervisor"
            ),
            Kind::Mutex if e.link != 0 => {
                let other = g
                    .entity(e.link)
                    .expect("a mutex is linked to a dead process");
                assert_eq!((other.kind, other.link), (Kind::Mutex, e.pid));
            }
            _ => {}
        }
        for other in &g.entities[i + 1..] {
            assert_ne!(e.pos, other.pos, "two entities share a cell");
            assert_ne!(e.pid, other.pid, "duplicate pid");
        }
    }
    for (i, p) in g.pickups.iter().enumerate() {
        assert!(g.map.passable(p.pos), "loot on a solid cell");
        if let Loot::Pages(n) = p.loot {
            assert!(n > 0);
        }
        assert!(
            g.pickups[i + 1..].iter().all(|q| q.pos != p.pos),
            "two pickups share a cell"
        );
    }
    for p in g.map.tiles.positions() {
        if g.map.locked[p] {
            assert_ne!(g.map.tiles[p], Tile::Void, "a pinned cell was reclaimed");
        }
    }
    if !g.is_over() {
        // It is the player's turn: nobody is behind them in virtual time.
        let me = g.player();
        for e in &g.entities {
            assert!((me.vruntime, me.pid) <= (e.vruntime, e.pid));
        }
        assert!(g.timer_vruntime > me.vruntime);
        assert!(g.map.is_visible(me.pos));
    }
}

/// No memory pressure, and a player who cannot realistically be killed.
fn sturdy_game(seed: u64) -> Game {
    let mut g = Game::with_rules(seed, Class::Sh, NO_PRESSURE);
    toughen(&mut g);
    learn_all(&mut g);
    g
}

fn toughen(g: &mut Game) {
    let pid = g.player;
    let p = g.entity_mut(pid).unwrap();
    p.rss = 100_000;
    p.rss_max = 100_000;
}

/// No pressure, and nothing on the floor but the player.
fn bare_game(seed: u64) -> Game {
    Game::with_rules(seed, Class::Sh, BARE)
}

/// Normal pressure, and nothing on the floor but the player.
fn lonely_game(seed: u64) -> Game {
    Game::with_rules(seed, Class::Sh, PRESSURE_ONLY)
}

/// Forces pressure to at least `permille` by adjusting the kernel's share.
fn set_pressure(g: &mut Game, permille: i32) {
    let target_mb = (permille * FLOOR_RAM + 999) / 1000;
    g.kmem_q = (target_mb - g.process_rss()) * 4;
    g.kmem_floor_q = g.kmem_q - RECLAIM_CREDIT_MB * 4;
    assert!(g.pressure() >= permille);
    assert!(g.pressure() <= permille + 4);
}

/// Puts an awake process of `kind` on `pos`.
fn spawn_at(g: &mut Game, kind: Kind, pos: Pos) -> Pid {
    assert!(g.entity_at(pos).is_none(), "{pos:?} is occupied");
    let now = g.player().vruntime;
    let pid = if kind == Kind::OomKiller {
        g.entities
            .push(Entity::spawn(OOM_KILLER_PID, kind, pos, now));
        OOM_KILLER_PID
    } else {
        g.spawn(kind, pos, now)
    };
    g.entity_mut(pid).unwrap().awake = true;
    pid
}

fn set_rss(g: &mut Game, pid: Pid, rss: i32) {
    let e = g.entity_mut(pid).unwrap();
    e.rss = rss;
    e.rss_max = e.rss_max.max(rss);
}

/// Visible, walkable, empty floor cells, nearest to the player first.
fn open_cells(g: &Game) -> Vec<Pos> {
    let me = g.player_pos();
    let mut cells: Vec<Pos> = g
        .map
        .tiles
        .positions()
        .filter(|p| {
            g.map.is_visible(*p)
                && g.map.tiles[*p] == Tile::Floor
                && g.entity_at(*p).is_none()
                && g.pickup_at(*p).is_none()
        })
        .collect();
    cells.sort_by_key(|p| (me.dist2(*p), p.y, p.x));
    cells
}

/// An open cell exactly `d` steps from the player.
fn cell_at_distance(g: &Game, d: i32) -> Pos {
    let me = g.player_pos();
    open_cells(g)
        .into_iter()
        .find(|c| c.cheb(me) == d)
        .unwrap_or_else(|| panic!("no open cell {d} steps away"))
}

/// The walkable cell furthest from the player.
fn far_cell(g: &Game) -> Pos {
    let flow = path::flow_map(g.map.w(), g.map.h(), &[g.player_pos()], |p| {
        g.map.passable(p)
    });
    g.map
        .tiles
        .positions()
        .filter(|p| {
            g.map.tiles[*p] == Tile::Floor && flow[*p] != UNREACHABLE && g.entity_at(*p).is_none()
        })
        .max_by_key(|p| flow[*p])
        .unwrap()
}

fn learn(g: &mut Game, sys: Syscall) {
    if !g.knows(sys) {
        g.learned.push(sys);
    }
}

fn learn_all(g: &mut Game) {
    for sys in Syscall::ALL {
        learn(g, sys);
    }
}

/// Puts an item in the first free slot and returns the slot.
fn give_fd(g: &mut Game, item: FdItem) -> u8 {
    let slot = g
        .fds
        .iter()
        .position(|f| f.is_none())
        .expect("fd table is full");
    g.fds[slot] = Some(item);
    slot as u8
}

fn give_perk(g: &mut Game, perk: Perk) {
    g.perks.push(perk);
    g.refresh_nice();
}

fn sys(s: Syscall) -> Action {
    Action::Sys(s, None)
}

fn sys_at(s: Syscall, p: Pos) -> Action {
    Action::Sys(s, Some(p))
}

fn errno(call: &'static str, errno: Errno) -> Vec<Event> {
    vec![Event::Errno { call, errno }]
}

fn random_action(g: &Game, rng: &mut Rng) -> Action {
    let me = g.player_pos();
    let near = |rng: &mut Rng, r: i32| Pos::new(me.x + rng.range(-r, r), me.y + rng.range(-r, r));
    match rng.below(30) {
        0 => Action::Wait,
        1 => Action::Descend,
        2..=7 => {
            let s = Syscall::ALL[rng.below(Syscall::ALL.len() as u32) as usize];
            let target = s.targeted().then(|| near(rng, s.range() + 1));
            Action::Sys(s, target)
        }
        8 | 9 => {
            let slot = rng.below(FD_SLOTS as u32 + 1) as u8;
            let target = rng.chance(1, 2).then(|| near(rng, 6));
            Action::UseFd(slot, target)
        }
        _ => Action::Move(Dir::ALL[rng.below(8) as usize]),
    }
}

/// An action that makes progress: fight what is adjacent, deal with the
/// floor's boss if the gate is shut, otherwise walk to the exit and take it,
/// bridging reclaimed ground if the way is cut.
fn sensible_action(g: &Game) -> Action {
    let me = g.player_pos();
    let foe = g
        .entities
        .iter()
        .filter(|e| e.is_hostile() && !e.kind.invulnerable() && e.pos.cheb(me) == 1)
        .min_by_key(|e| (e.kind != Kind::Mutex, e.pid));
    if let Some(foe) = foe {
        return Action::Move(me.dir_to(foe.pos).unwrap());
    }
    if g.on_exit() {
        return Action::Descend;
    }
    let (w, h) = (g.map.w(), g.map.h());
    let goal = match g.boss() {
        Some(boss) if g.map.gate_shut() => boss.pos,
        _ => g.map.exit,
    };
    let flow = path::flow_map(w, h, &[goal], |p| g.map.passable(p));
    if let Some(next) = path::downhill(&flow, me, |p| g.entity_at(p).is_none()) {
        return Action::Move(me.dir_to(next).unwrap());
    }
    if flow[me] == UNREACHABLE {
        let through_void = path::flow_map(w, h, &[goal], |p| {
            g.map.passable(p) || g.map.tiles[p] == Tile::Void
        });
        if let Some(next) = path::downhill(&through_void, me, |p| g.entity_at(p).is_none()) {
            if g.map.passable(next) {
                return Action::Move(me.dir_to(next).unwrap());
            }
            if g.check(Syscall::Mmap, Some(next)).is_ok() {
                return sys_at(Syscall::Mmap, next);
            }
        }
    }
    // Something that cannot be killed is in the way: change places with it.
    if let Some(next) = path::downhill(&flow, me, |_| true)
        && g.entity_at(next).is_some_and(|e| e.kind.invulnerable())
        && g.check(Syscall::Dup2, Some(next)).is_ok()
    {
        return sys_at(Syscall::Dup2, next);
    }
    // Blocked, or out of quantum. Where waiting is not allowed, shuffle.
    if g.region.no_wait() || g.boss().is_some() {
        let step = Dir::ALL
            .into_iter()
            .find(|d| g.map.passable(me.step(*d)) && g.entity_at(me.step(*d)).is_none());
        if let Some(dir) = step {
            return Action::Move(dir);
        }
    }
    Action::Wait
}

fn find(ev: &[Event], pred: impl Fn(&Event) -> bool) -> Option<&Event> {
    ev.iter().find(|e| pred(e))
}

fn any(ev: &[Event], pred: impl Fn(&Event) -> bool) -> bool {
    ev.iter().any(pred)
}

/// Steps with `Wait` until an event matches, returning it.
fn wait_for(g: &mut Game, limit: usize, pred: impl Fn(&Event) -> bool) -> Event {
    for _ in 0..limit {
        let ev = g.step(Action::Wait);
        check_invariants(g);
        if let Some(e) = find(&ev, &pred) {
            return e.clone();
        }
        assert!(!g.is_over(), "run ended while waiting");
    }
    panic!("no matching event in {limit} steps");
}

/// Waits `n` turns and returns everything that happened.
fn wait(g: &mut Game, n: usize) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..n {
        all.extend(g.step(Action::Wait));
        check_invariants(g);
    }
    all
}
