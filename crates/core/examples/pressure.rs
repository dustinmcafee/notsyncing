//! How memory pressure behaves floor by floor under the built-in bot: how
//! long each floor takes, how high pressure gets, and how often the OOM
//! killer is called and whom it takes.
//! Usage: cargo run -p notsyncing-core --release --example pressure [runs] [explore-percent] [class]

use notsyncing_core::bot::Bot;
use notsyncing_core::{Class, Event, FINAL_DEPTH, Game};

#[derive(Default, Clone, Copy)]
struct Floor {
    visits: u64,
    ticks: u64,
    peak: u64,
    invoked: u64,
    floors_with_oom: u64,
    kills: u64,
    took_player: u64,
    reclaimed: u64,
}

fn main() {
    let arg = |n: usize| std::env::args().nth(n);
    let runs: u64 = arg(1).and_then(|s| s.parse().ok()).unwrap_or(200);
    let explore: u8 = arg(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let class = arg(3)
        .and_then(|name| Class::ALL.into_iter().find(|c| c.comm() == name))
        .unwrap_or(Class::Sh);
    let mut floors = [Floor::default(); FINAL_DEPTH as usize];
    for seed in 0..runs {
        let mut g = Game::new(seed, class);
        let bot = Bot { explore };
        let (mut entered, mut peak, mut seen_oom) = (g.tick, 0i32, false);
        let mut depth = g.depth;
        for _ in 0..60_000 {
            if g.is_over() {
                break;
            }
            let events = g.step(bot.choose(&g));
            let f = &mut floors[(depth - 1) as usize];
            for e in &events {
                match e {
                    Event::OomInvoked { .. } => {
                        f.invoked += 1;
                        seen_oom = true;
                    }
                    Event::OomKill { pid, .. } => {
                        f.kills += 1;
                        if *pid == notsyncing_core::PLAYER_PID {
                            f.took_player += 1;
                        }
                    }
                    Event::Reclaimed { .. } => f.reclaimed += 1,
                    _ => {}
                }
            }
            if g.depth == depth {
                peak = peak.max(g.pressure());
            }
            if g.depth != depth || g.is_over() {
                f.visits += 1;
                f.ticks += u64::from(g.tick - entered);
                f.peak += peak.max(0) as u64;
                f.floors_with_oom += u64::from(seen_oom);
                (entered, peak, seen_oom, depth) = (g.tick, 0, false, g.depth);
            }
        }
    }
    println!(
        "{} runs of {}, bot explores {explore}%\n",
        runs,
        class.comm()
    );
    println!(
        "depth visits  ticks  peak%  oom-floors%  invoked  oom-kills  took-you  reclaim-events"
    );
    for (i, f) in floors.iter().enumerate() {
        let v = f.visits.max(1) as f64;
        println!(
            "{:>5} {:>6} {:>6.0} {:>6.1} {:>11.1}% {:>8.2} {:>10.2} {:>9.2} {:>15.1}",
            i + 1,
            f.visits,
            f.ticks as f64 / v,
            f.peak as f64 / v / 10.0,
            f.floors_with_oom as f64 * 100.0 / v,
            f.invoked as f64 / v,
            f.kills as f64 / v,
            f.took_player as f64 / v,
            f.reclaimed as f64 / v
        );
    }
}
