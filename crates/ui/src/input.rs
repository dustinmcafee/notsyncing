//! Device-independent input.
//!
//! The UI never sees key codes or touch coordinates in pixels. Each frontend
//! (terminal, browser, Android) translates its own events into these.

use notsyncing_core::Dir;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    Move(Dir),
    Wait,
    /// Take the exit.
    Descend,
    /// Enter, or the primary button on a touch screen.
    Confirm,
    /// Escape, or the back button.
    Cancel,
    Help,
    /// Cycle the bottom panel in the compact layout.
    NextPanel,
    /// A click or tap on a screen cell, in buffer coordinates.
    TapCell {
        x: u16,
        y: u16,
    },
    /// Start a new run from the end-of-run screen.
    Restart,
    /// Ask to leave the run (confirmed in-game) or the program (from the title).
    Quit,
    /// Leave the program immediately.
    ForceQuit,
    /// A key with no binding. It does nothing in play, but still dismisses
    /// "press any key" overlays.
    Other,
}

impl Input {
    /// The standard binding for a printable key. Frontends handle
    /// non-printable keys (arrows, Enter, Escape, Tab) themselves.
    pub fn from_char(c: char) -> Option<Input> {
        Some(match c {
            'k' | '8' => Input::Move(Dir::N),
            'j' | '2' => Input::Move(Dir::S),
            'h' | '4' => Input::Move(Dir::W),
            'l' | '6' => Input::Move(Dir::E),
            'y' | '7' => Input::Move(Dir::NW),
            'u' | '9' => Input::Move(Dir::NE),
            'b' | '1' => Input::Move(Dir::SW),
            'n' | '3' => Input::Move(Dir::SE),
            '.' | '5' | ' ' | 's' => Input::Wait,
            '>' => Input::Descend,
            '?' => Input::Help,
            'q' => Input::Quit,
            'r' => Input::Restart,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vi_keys_and_numpad_agree() {
        for (a, b) in [('k', '8'), ('j', '2'), ('h', '4'), ('l', '6')] {
            assert_eq!(Input::from_char(a), Input::from_char(b));
        }
        assert_eq!(Input::from_char('y'), Some(Input::Move(Dir::NW)));
        assert_eq!(Input::from_char('n'), Some(Input::Move(Dir::SE)));
        assert_eq!(Input::from_char('Z'), None);
    }
}
