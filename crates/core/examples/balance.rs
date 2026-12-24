//! Plays many seeds with a simple bot and prints how the runs ended.
//! Usage: cargo run -p notsyncing-core --example balance [runs]

use notsyncing_core::path;
use notsyncing_core::{Action, Game, RunState};
use std::collections::BTreeMap;

/// Fights whatever is adjacent, grabs free pages when hurt, otherwise heads
/// for the exit.
fn bot(g: &Game) -> Action {
    let me = g.player_pos();
    if let Some(foe) = g
        .entities
        .iter()
        .find(|e| !e.is_player() && e.pos.cheb(me) == 1)
    {
        return Action::Move(me.dir_to(foe.pos).unwrap());
    }
    if g.on_exit() {
        return Action::Descend;
    }
    let p = g.player();
    let mut goals = vec![g.map.exit];
    if p.rss * 3 < p.rss_max * 2 {
        let seen: Vec<_> = g
            .pickups
            .iter()
            .filter(|k| g.map.is_seen(k.pos))
            .map(|k| k.pos)
            .collect();
        if !seen.is_empty() {
            goals = seen;
        }
    }
    let flow = path::flow_map(g.map.w(), g.map.h(), &goals, |c| g.map.passable(c));
    match path::downhill(&flow, me, |c| g.entity_at(c).is_none()) {
        Some(next) => Action::Move(me.dir_to(next).unwrap()),
        None => Action::Wait,
    }
}

fn main() {
    let runs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(500);
    let mut wins = 0u64;
    let mut death_depth: BTreeMap<u32, u64> = BTreeMap::new();
    let mut killers: BTreeMap<&'static str, u64> = BTreeMap::new();
    let (mut ticks, mut kills) = (0u64, 0u64);
    for seed in 0..runs {
        let mut g = Game::new(seed);
        for _ in 0..20_000 {
            if g.is_over() {
                break;
            }
            let a = bot(&g);
            g.step(a);
        }
        ticks += u64::from(g.tick);
        kills += u64::from(g.stats.kills);
        match g.state {
            RunState::Won => wins += 1,
            RunState::Dead { by } => {
                *death_depth.entry(g.depth).or_default() += 1;
                *killers.entry(by.comm()).or_default() += 1;
            }
            RunState::Playing => println!("seed {seed}: unfinished"),
        }
    }
    println!(
        "runs {runs}  wins {wins} ({:.1}%)",
        wins as f64 * 100.0 / runs as f64
    );
    println!(
        "mean ticks {:.0}  mean kills {:.1}",
        ticks as f64 / runs as f64,
        kills as f64 / runs as f64
    );
    println!("deaths by depth: {death_depth:?}");
    println!("deaths by killer: {killers:?}");
}
