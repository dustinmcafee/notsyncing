//! The simulation behind Not Syncing.
//!
//! This crate is deterministic and has no I/O: the same seed, class and
//! sequence of [`Action`]s always produce the same [`Game`], on every
//! platform. Frontends call [`Game::step`] and present the returned
//! [`Event`]s however they like.

pub mod bot;
pub mod content;
pub mod entity;
pub mod event;
pub mod fov;
pub mod game;
pub mod grid;
pub mod map;
pub mod mapgen;
pub mod path;
pub mod replay;
pub mod rng;
pub mod sched;

mod ai;

pub use content::{Class, Errno, FINAL_DEPTH, Faction, FdItem, Kind, Loot, Perk, Region, Syscall};
pub use entity::{Entity, OOM_KILLER_PID, PLAYER_PID, Pickup, Pid};
pub use event::{Denial, Event, Level};
pub use game::{Action, Game, Rules, RunState, Stats};
pub use grid::{Dir, Grid, Pos};
pub use map::{Map, Tile};
pub use replay::{Ending, Replay, ReplayError};
