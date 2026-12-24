//! Screens and input handling for Not Syncing, shared by every frontend.
//!
//! A frontend owns an [`App`], feeds it [`Input`]s and elapsed time, asks it
//! to draw into a ratatui buffer, and writes the profile somewhere durable
//! whenever [`App::take_save`] hands one back. Nothing here knows about a
//! real terminal, a browser or Android.

mod app;
mod input;
mod profile;
mod render;
mod theme;
mod tips;

pub use app::{Aim, App, AppConfig, Mode, Overlay, Panel, Screen, daily_seed};
pub use input::Input;
pub use profile::{Profile, RunRecord, date_string};
pub use render::buffer_text;
pub use theme::{Theme, ThemeId};
pub use tips::Tip;

#[cfg(test)]
mod tests;
