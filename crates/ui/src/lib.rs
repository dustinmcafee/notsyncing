//! Screens and input handling for Not Syncing, shared by every frontend.
//!
//! A frontend owns an [`App`], feeds it [`Input`]s and elapsed time, and asks
//! it to draw into a ratatui buffer. Nothing here knows about a real
//! terminal, a browser or Android.

mod app;
mod input;
mod render;
mod theme;

pub use app::{App, Mode, Overlay, Panel, Screen};
pub use input::{ABILITY_KEYS, Input};
pub use render::buffer_text;

#[cfg(test)]
mod tests;
