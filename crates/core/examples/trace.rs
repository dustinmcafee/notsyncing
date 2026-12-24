//! Plays one seed with the built-in bot and prints the log as it goes.
//! Usage: cargo run -p notsyncing-core --example trace [seed] [class] [explore] [tail]
//!
//! `tail` limits output to the last N lines, which is the useful part when
//! looking into how a run ended or why it stalled.

use notsyncing_core::bot::Bot;
use notsyncing_core::{Class, Game};

fn main() {
    let arg = |n: usize| std::env::args().nth(n);
    let seed: u64 = arg(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let class = arg(2)
        .and_then(|name| Class::ALL.into_iter().find(|c| c.comm() == name))
        .unwrap_or_default();
    let explore: u8 = arg(3).and_then(|s| s.parse().ok()).unwrap_or(40);
    let tail: usize = arg(4).and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);

    let mut g = Game::new(seed, class);
    let bot = Bot { explore };
    let mut lines = Vec::new();
    for _ in 0..60_000 {
        if g.is_over() {
            break;
        }
        let action = bot.choose(&g);
        let turns = g.stats.turns;
        let events = g.step(action);
        let p = g.player();
        let head = format!(
            "t{:<5} d{} rss {:>3}/{:<3} cpu {:>2} prs {:>3}% {:?}",
            g.tick,
            g.depth,
            p.rss,
            p.rss_max,
            g.cpu,
            g.pressure() / 10,
            action
        );
        let text: Vec<String> = events
            .iter()
            .filter_map(|e| e.describe(class))
            .map(|(_, t)| t)
            .collect();
        if !text.is_empty() || g.stats.turns == turns {
            lines.push(format!(
                "{head}{}",
                if g.stats.turns == turns {
                    "  (refused)"
                } else {
                    ""
                }
            ));
            lines.extend(text.into_iter().map(|t| format!("        {t}")));
        }
    }
    let skip = lines.len().saturating_sub(tail);
    for line in &lines[skip..] {
        println!("{line}");
    }
    println!(
        "\n{:?} at depth {} ({}) after {} ticks, {} turns; kills {}, known {:?}, perks {:?}",
        g.state,
        g.depth,
        g.region.name(),
        g.tick,
        g.stats.turns,
        g.stats.kills,
        g.learned.iter().map(|s| s.name()).collect::<Vec<_>>(),
        g.perks.iter().map(|p| p.name()).collect::<Vec<_>>()
    );
    let me = g.player_pos();
    println!(
        "oom killer: {:?}; oom target: {:?}",
        g.oom_killer().map(|k| k.pos),
        g.oom_target().map(|t| (t.kind, t.pid, t.pos, t.rss))
    );
    println!(
        "exit at {:?} (gate shut: {}); the map around the player:",
        g.map.exit,
        g.map.gate_shut()
    );
    for y in me.y - 6..=me.y + 6 {
        let row: String = (me.x - 20..=me.x + 20)
            .map(|x| {
                let p = notsyncing_core::Pos::new(x, y);
                if p == me {
                    return '@';
                }
                if let Some(e) = g.entity_at(p) {
                    return e.glyph();
                }
                match g.map.tiles.get(p) {
                    None => ' ',
                    Some(notsyncing_core::Tile::Wall) => '#',
                    Some(notsyncing_core::Tile::Floor) => {
                        if g.map.is_locked(p) {
                            ':'
                        } else {
                            '.'
                        }
                    }
                    Some(notsyncing_core::Tile::Void) => '~',
                    Some(notsyncing_core::Tile::Exit) => '>',
                    Some(notsyncing_core::Tile::Gate) => '=',
                    Some(notsyncing_core::Tile::Plt) => '^',
                }
            })
            .collect();
        println!("  {row}");
    }
    println!("player at {me:?}; nearby:");
    for e in g
        .entities
        .iter()
        .filter(|e| e.pos.cheb(me) <= 6 && !e.is_player())
    {
        println!(
            "  {:?} pid {} at {:?} rss {} awake {} puppet {}",
            e.kind, e.pid, e.pos, e.rss, e.awake, e.puppet
        );
    }
}
