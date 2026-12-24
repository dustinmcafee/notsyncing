//! The simulation behind Not Syncing.
//!
//! This crate is deterministic and has no I/O: the same seed and the same
//! sequence of [`Action`]s always produce the same [`Game`], on every
//! platform. Frontends call [`Game::step`] and present the returned
//! [`Event`]s however they like.

pub mod content;
pub mod entity;
pub mod event;
pub mod fov;
pub mod game;
pub mod grid;
pub mod map;
pub mod mapgen;
pub mod path;
pub mod rng;
pub mod sched;

mod ai;

pub use content::{FINAL_DEPTH, Kind, Region};
pub use entity::{Entity, PLAYER_PID, Pickup, Pid};
pub use event::{Event, Level};
pub use game::{Action, Game, RunState, Stats};
pub use grid::{Dir, Grid, Pos};
pub use map::{Map, Tile};
