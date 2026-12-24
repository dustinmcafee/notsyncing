//! A recorded run: everything needed to play it back exactly.

use crate::content::Class;
use crate::game::{Action, Game, RunState};
use serde::{Deserialize, Serialize};

/// Bumped whenever a change to the rules would make old recordings play
/// back differently.
pub const REPLAY_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replay {
    pub version: u32,
    pub seed: u64,
    pub class: Class,
    /// Every action that took game time, in order.
    pub actions: Vec<Action>,
    /// The state hash the run ended on, to detect a recording that no
    /// longer plays back as it was made.
    pub hash: u64,
}

/// Why a recording was rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReplayError {
    /// Made by a different version of the rules.
    Version { found: u32 },
    /// Plays back to a different ending than the one recorded.
    Diverged,
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReplayError::Version { found } => {
                write!(
                    f,
                    "recorded with rules version {found}, this is version {REPLAY_VERSION}"
                )
            }
            ReplayError::Diverged => {
                write!(f, "the recording does not play back to its recorded ending")
            }
        }
    }
}

impl Replay {
    pub fn new(seed: u64, class: Class, actions: Vec<Action>, hash: u64) -> Self {
        Replay {
            version: REPLAY_VERSION,
            seed,
            class,
            actions,
            hash,
        }
    }

    /// A fresh game set up as the recording began.
    pub fn start(&self) -> Game {
        Game::new(self.seed, self.class)
    }

    /// Plays the whole recording and returns where it ends.
    pub fn play(&self) -> Game {
        let mut game = self.start();
        for action in &self.actions {
            game.step(*action);
        }
        game
    }

    /// Checks that the recording is for this version and still plays back
    /// to the ending it recorded.
    pub fn verify(&self) -> Result<Game, ReplayError> {
        if self.version != REPLAY_VERSION {
            return Err(ReplayError::Version {
                found: self.version,
            });
        }
        let game = self.play();
        if game.state_hash() == self.hash {
            Ok(game)
        } else {
            Err(ReplayError::Diverged)
        }
    }
}

/// How a run ended, in a form worth keeping.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Ending {
    Won,
    Killed(crate::content::Kind),
    /// Abandoned, or still going.
    Unfinished,
}

impl From<RunState> for Ending {
    fn from(state: RunState) -> Self {
        match state {
            RunState::Won => Ending::Won,
            RunState::Dead { by } => Ending::Killed(by),
            RunState::Playing => Ending::Unfinished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::{self, Bot};

    fn record(seed: u64, class: Class) -> Replay {
        let (game, outcome) = bot::play(Game::new(seed, class), Bot::default(), 40_000);
        assert!(game.is_over());
        Replay::new(seed, class, outcome.actions, outcome.hash)
    }

    #[test]
    fn a_recording_verifies_and_reproduces_the_run() {
        for class in Class::ALL {
            let replay = record(4, class);
            let game = replay.verify().expect("plays back");
            assert!(game.is_over());
            assert_eq!(game.state_hash(), replay.hash);
            assert_eq!(game.class, class);
        }
    }

    #[test]
    fn tampering_and_version_changes_are_caught() {
        let replay = record(4, Class::Sh);
        let mut cut = replay.clone();
        cut.actions.truncate(cut.actions.len() / 2);
        assert_eq!(cut.verify().unwrap_err(), ReplayError::Diverged);

        let mut other_seed = replay.clone();
        other_seed.seed += 1;
        assert_eq!(other_seed.verify().unwrap_err(), ReplayError::Diverged);

        let mut old = replay;
        old.version = 0;
        assert_eq!(old.verify().unwrap_err(), ReplayError::Version { found: 0 });
        assert!(old.verify().unwrap_err().to_string().contains("version 0"));
    }

    #[test]
    fn endings_follow_the_run_state() {
        assert_eq!(Ending::from(RunState::Won), Ending::Won);
        assert_eq!(Ending::from(RunState::Playing), Ending::Unfinished);
        let by = crate::content::Kind::Leak;
        assert_eq!(Ending::from(RunState::Dead { by }), Ending::Killed(by));
    }
}
