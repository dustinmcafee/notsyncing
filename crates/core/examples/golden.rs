//! Prints the table that `tests/golden.rs` checks. Run it after a deliberate
//! change to the rules or the bot, paste the output over the old table, and
//! bump `REPLAY_VERSION` if recordings made by players would be affected.
//! Usage: cargo run -p notsyncing-core --release --example golden

use notsyncing_core::bot::{self, Bot};
use notsyncing_core::{Class, Game};

fn main() {
    for (i, class) in Class::ALL.into_iter().enumerate() {
        let seed = 1000 + i as u64;
        let (game, outcome) = bot::play(Game::new(seed, class), Bot::default(), 60_000);
        println!(
            "    ({seed}, Class::{class:?}, {}, {}, {}, {:#018x}),",
            outcome.actions.len(),
            game.depth,
            game.tick,
            outcome.hash
        );
    }
}
