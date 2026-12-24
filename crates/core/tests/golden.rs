//! Golden runs: whole games whose every step is pinned.
//!
//! Each row is a seed and class played to the end by the built-in bot, with
//! how many actions it took, where it ended, and the hash of the final
//! state. If any rule, any content number or the bot itself changes how a
//! game unfolds, a row here stops matching.
//!
//! That is the point: it catches changes nobody meant to make. When a
//! change is meant, regenerate the table with
//!
//!     cargo run -p notsyncing-core --release --example golden
//!
//! and bump `REPLAY_VERSION` if recordings players have made would no
//! longer play back.

use notsyncing_core::bot::{self, Bot};
use notsyncing_core::{Class, Game, Replay};

/// (seed, class, actions, final depth, final tick, final state hash)
const GOLDEN: [(u64, Class, usize, u32, u32, u64); 6] = [
    (1000, Class::Sh, 1039, 8, 899, 0xd684c14ed1b1d98e),
    (1001, Class::Daemon, 1147, 8, 1146, 0x5b9110e837f430ac),
    (1002, Class::Cron, 730, 7, 634, 0x6dd73589ecb6264f),
    (1003, Class::Python, 704, 6, 990, 0x7f0a33a4b04d095f),
    (1004, Class::Rust, 804, 5, 740, 0xdd4a77378e45d89d),
    (1005, Class::Kthread, 967, 8, 954, 0x1119149111fe30dc),
];

#[test]
fn recorded_runs_still_unfold_exactly_as_recorded() {
    for (seed, class, actions, depth, tick, hash) in GOLDEN {
        let (game, outcome) = bot::play(Game::new(seed, class), Bot::default(), 60_000);
        let got = (outcome.actions.len(), game.depth, game.tick, outcome.hash);
        assert_eq!(
            got,
            (actions, depth, tick, hash),
            "seed {seed} as {class:?} no longer plays out the same. If that is intended, \
             regenerate this table (see the top of this file)."
        );
        assert!(game.is_over());
    }
}

#[test]
fn a_golden_run_replays_from_its_actions_alone() {
    // Without the bot in the loop: the recorded actions, fed back in, must
    // reach the same state. This is what a player's replay file relies on.
    let (seed, class, _, _, _, hash) = GOLDEN[0];
    let (_, outcome) = bot::play(Game::new(seed, class), Bot::default(), 60_000);
    let replay = Replay::new(seed, class, outcome.actions, hash);
    let game = replay.verify().expect("the recording verifies");
    assert_eq!(game.state_hash(), hash);
}

#[test]
fn the_golden_set_covers_every_class_and_whole_games() {
    let classes: std::collections::BTreeSet<Class> = GOLDEN.iter().map(|g| g.1).collect();
    assert_eq!(classes.len(), Class::ALL.len());
    assert!(
        GOLDEN.iter().any(|g| g.3 == notsyncing_core::FINAL_DEPTH),
        "some run reaches the last floor, so every region is pinned"
    );
    assert!(
        GOLDEN.iter().all(|g| g.2 > 100),
        "every run is a real game, not a quick death"
    );
}
