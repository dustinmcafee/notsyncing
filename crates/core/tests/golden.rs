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
    (1000, Class::Sh, 341, 3, 310, 0x835d41c3b21ed4f6),
    (1001, Class::Daemon, 1118, 8, 1117, 0xd14b839222ba8074),
    (1002, Class::Cron, 144, 2, 142, 0x9877b05ff2998aac),
    (1003, Class::Python, 935, 8, 1181, 0x0356006d3cc7012c),
    (1004, Class::Rust, 1018, 8, 939, 0x73fff028b41bad5f),
    (1005, Class::Kthread, 1105, 8, 1092, 0x1c80777ef471e6b8),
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
fn the_golden_set_covers_every_class_and_both_endings_of_the_machine() {
    let classes: std::collections::BTreeSet<Class> = GOLDEN.iter().map(|g| g.1).collect();
    assert_eq!(classes.len(), Class::ALL.len());
    assert!(
        GOLDEN.iter().any(|g| g.3 == notsyncing_core::FINAL_DEPTH),
        "some run reaches the last floor"
    );
    assert!(GOLDEN.iter().any(|g| g.3 < 4), "some run ends early");
}
