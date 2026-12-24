//! Plays many seeds with a simple bot and prints how the runs ended.
//! Usage: cargo run -p notsyncing-core --release --example balance [runs] [explore-percent]
//!
//! With an explore percentage the bot uncovers that share of each floor
//! before heading for the exit, which is closer to how a curious person plays.

use notsyncing_core::path::{self, UNREACHABLE};
use notsyncing_core::{Action, Game, RunState, Syscall, Tile};
use std::collections::BTreeMap;

/// A competent but unimaginative player: fights what is adjacent, sheds
/// memory when the OOM killer is after it, signals what it can see, grabs
/// free pages when hurt, and otherwise heads for the exit.
fn bot(g: &Game, explore: usize) -> Action {
    let me = g.player_pos();
    let p = g.player();
    if let Some(foe) = g
        .entities
        .iter()
        .find(|e| e.is_hostile() && e.pos.cheb(me) == 1)
    {
        return Action::Move(me.dir_to(foe.pos).unwrap());
    }
    let hunted = g.oom_killer().is_some() && g.oom_target().is_some_and(|t| t.is_player());
    if hunted && g.check(Syscall::Madvise, None).is_ok() {
        return Action::Madvise;
    }
    if g.on_exit() {
        return Action::Descend;
    }
    if let Some(t) = g.targets(Syscall::Kill).first().copied()
        && g.check(Syscall::Kill, Some(t)).is_ok()
        && g.entity_at(t).is_some_and(|e| e.is_hostile() && e.awake)
    {
        return Action::Kill(t);
    }
    let (w, h) = (g.map.w(), g.map.h());
    let mut goals = vec![g.map.exit];
    if explore > 0 && !hunted {
        // Head for the nearest known cell that borders the unknown, until
        // enough of the floor has been uncovered.
        let floor = |c: &notsyncing_core::Pos| g.map.tiles[*c] != Tile::Wall;
        let total = g.map.tiles.positions().filter(floor).count();
        let seen = g
            .map
            .tiles
            .positions()
            .filter(|c| floor(c) && g.map.is_seen(*c))
            .count();
        if seen * 100 < total * explore {
            let frontier: Vec<_> = g
                .map
                .tiles
                .positions()
                .filter(|c| g.map.passable(*c) && g.map.is_seen(*c))
                .filter(|c| {
                    notsyncing_core::Dir::ALL.iter().any(|d| {
                        let n = c.step(*d);
                        g.map.in_bounds(n) && !g.map.is_seen(n)
                    })
                })
                .collect();
            let flow = path::flow_map(w, h, &frontier, |c| g.map.passable(c));
            if !frontier.is_empty() && flow[me] != UNREACHABLE {
                goals = frontier;
            }
        }
    }
    if p.rss * 3 < p.rss_max * 2 && !hunted {
        let seen: Vec<_> = g
            .pickups
            .iter()
            .filter(|k| g.map.is_seen(k.pos))
            .map(|k| k.pos)
            .collect();
        let flow = path::flow_map(w, h, &seen, |c| g.map.passable(c));
        if !seen.is_empty() && flow[me] != UNREACHABLE {
            goals = seen;
        }
    }
    let flow = path::flow_map(w, h, &goals, |c| g.map.passable(c));
    if let Some(next) = path::downhill(&flow, me, |c| g.entity_at(c).is_none()) {
        return Action::Move(me.dir_to(next).unwrap());
    }
    if flow[me] == UNREACHABLE {
        let open = path::flow_map(w, h, &goals, |c| {
            g.map.passable(c) || g.map.tiles[c] == Tile::Void
        });
        if let Some(next) = path::downhill(&open, me, |c| g.entity_at(c).is_none()) {
            if g.map.passable(next) {
                return Action::Move(me.dir_to(next).unwrap());
            }
            if g.check(Syscall::Mmap, Some(next)).is_ok() {
                return Action::Mmap(next);
            }
        }
    }
    Action::Wait
}

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(500);
    let explore: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut wins = 0u64;
    let mut death_depth: BTreeMap<u32, u64> = BTreeMap::new();
    let mut killers: BTreeMap<&'static str, u64> = BTreeMap::new();
    let (mut ticks, mut kills, mut reclaimed, mut oom_kills, mut peak_pressure) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    for seed in 0..runs {
        let mut g = Game::new(seed);
        let mut peak = 0;
        for _ in 0..20_000 {
            if g.is_over() {
                break;
            }
            let a = bot(&g, explore);
            g.step(a);
            peak = peak.max(g.pressure());
        }
        ticks += u64::from(g.tick);
        kills += u64::from(g.stats.kills);
        reclaimed += u64::from(g.stats.reclaimed);
        oom_kills += u64::from(g.stats.oom_kills);
        peak_pressure += peak as u64;
        match g.state {
            RunState::Won => wins += 1,
            RunState::Dead { by } => {
                *death_depth.entry(g.depth).or_default() += 1;
                *killers.entry(by.comm()).or_default() += 1;
            }
            RunState::Playing => println!("seed {seed}: unfinished"),
        }
    }
    let mean = |v: u64| v as f64 / runs as f64;
    println!(
        "runs {runs}  explore {explore}%  wins {wins} ({:.1}%)",
        wins as f64 * 100.0 / runs as f64
    );
    println!(
        "per run: ticks {:.0}  kills {:.1}  cells reclaimed {:.0}  oom kills of others {:.2}  peak pressure {:.0}%",
        mean(ticks),
        mean(kills),
        mean(reclaimed),
        mean(oom_kills),
        mean(peak_pressure) / 10.0
    );
    println!("deaths by depth: {death_depth:?}");
    println!("deaths by killer: {killers:?}");
}
