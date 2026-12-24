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
    (1000, Class::Sh, 356, 3, 326, 0x5c265114871257bf),
    (1001, Class::Daemon, 1049, 8, 1048, 0xb1ab7384356d3776),
    (1002, Class::Cron, 857, 8, 742, 0x221e77916731521a),
    (1003, Class::Python, 685, 6, 1001, 0x8db143ab19c4eb51),
    (1004, Class::Rust, 880, 5, 810, 0xabb3481a51d001c6),
    (1005, Class::Kthread, 898, 8, 885, 0xbf1c991f2ae0b722),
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
