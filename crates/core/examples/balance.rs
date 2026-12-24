//! Plays many seeds with the built-in bot and prints how the runs ended.
//! Usage: cargo run -p notsyncing-core --release --example balance [runs] [explore-percent] [class]

use notsyncing_core::bot::{self, Bot};
use notsyncing_core::{Class, FINAL_DEPTH, Game, RunState};
use std::collections::BTreeMap;

fn main() {
    let arg = |n: usize| std::env::args().nth(n);
    let runs: u64 = arg(1).and_then(|s| s.parse().ok()).unwrap_or(300);
    let explore: u8 = arg(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let classes: Vec<Class> = match arg(3) {
        Some(name) => Class::ALL
            .into_iter()
            .filter(|c| c.comm() == name)
            .collect(),
        None => Class::ALL.to_vec(),
    };
    println!("bot explores {explore}% of each floor; {runs} runs per class\n");
    println!(
        "{:<8} {:>6} {:>7} {:>7} {:>6} {:>9} {:>5}  deaths by depth / top killers",
        "class", "win%", "depth", "ticks", "kills", "reclaim", "oom"
    );
    for class in classes {
        let mut wins = 0u64;
        let mut depth_at_death: BTreeMap<u32, u64> = BTreeMap::new();
        let mut killers: BTreeMap<&'static str, u64> = BTreeMap::new();
        let (mut depth, mut ticks, mut kills, mut reclaimed, mut oom) =
            (0u64, 0u64, 0u64, 0u64, 0u64);
        for seed in 0..runs {
            let (g, _) = bot::play(Game::new(seed, class), Bot { explore }, 60_000);
            depth += u64::from(g.depth);
            ticks += u64::from(g.tick);
            kills += u64::from(g.stats.kills);
            reclaimed += u64::from(g.stats.reclaimed);
            oom += u64::from(g.stats.oom_kills);
            match g.state {
                RunState::Won => wins += 1,
                RunState::Dead { by } => {
                    *depth_at_death.entry(g.depth).or_default() += 1;
                    *killers.entry(by.comm()).or_default() += 1;
                }
                RunState::Playing => println!("  seed {seed}: unfinished at depth {}", g.depth),
            }
        }
        let mean = |v: u64| v as f64 / runs as f64;
        let by_depth: Vec<String> = (1..=FINAL_DEPTH)
            .map(|d| depth_at_death.get(&d).copied().unwrap_or(0).to_string())
            .collect();
        let mut top: Vec<_> = killers.into_iter().collect();
        top.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let top: Vec<String> = top
            .iter()
            .take(4)
            .map(|(k, n)| format!("{k} {n}"))
            .collect();
        println!(
            "{:<8} {:>5.1}% {:>7.2} {:>7.0} {:>6.1} {:>9.0} {:>5.2}  [{}]  {}",
            class.comm(),
            wins as f64 * 100.0 / runs as f64,
            mean(depth),
            mean(ticks),
            mean(kills),
            mean(reclaimed),
            mean(oom),
            by_depth.join(" "),
            top.join(", ")
        );
    }
}
