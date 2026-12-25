//! Screens and input handling for Not Syncing, shared by every frontend.
//!
//! A frontend owns an [`App`], feeds it [`Input`]s and elapsed time, asks it
//! to draw into a ratatui buffer, and writes the profile somewhere durable
//! whenever [`App::take_save`] hands one back. Nothing here knows about a
//! real terminal, a browser or Android.

mod app;
pub mod cli;
mod input;
mod model;
mod profile;
mod render;
mod sound;
pub mod storage;
mod theme;
mod tips;

pub use app::{
    Aim, App, AppConfig, Effect, EffectKind, Floater, LogLine, Mode, Overlay, Panel, Screen,
    daily_seed,
};
pub use input::Input;
pub use model::{ClassRow, CodexEntry, MenuRow, ReplayStatus, Tag};
pub use profile::{Profile, RunRecord, date_string};
pub use render::buffer_text;
pub use sound::{Cue, Mood, SOUND_LEVELS, Scene, Sound};
pub use theme::{Palette, Theme, ThemeId, Tone};
pub use tips::Tip;

#[cfg(test)]
mod tests;
