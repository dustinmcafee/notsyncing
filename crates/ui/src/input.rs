//! Device-independent input.
//!
//! The UI never sees key codes or touch coordinates in pixels. Each frontend
//! (terminal, browser, Android) translates its own events into these.

use notsyncing_core::{Dir, Syscall};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    /// Move the player, the targeting cursor, or a menu selection.
    Move(Dir),
    Wait,
    /// Keep moving this way until something is in the way or in view.
    Run(Dir),
    /// Walk to the nearest unexplored ground or loot, and keep going until
    /// there is something to look at.
    Explore,
    /// Stop walking, and nothing else: unlike `Cancel` it never opens a menu.
    StopWalk,
    /// Take the exit.
    Descend,
    /// Enter, or the primary button on a touch screen.
    Confirm,
    /// Escape, or the back button.
    Cancel,
    Help,
    /// Show the character sheet.
    Sheet,
    /// Cycle the bottom panel, the target, or the tab.
    NextPanel,
    /// Select a tab directly, by index.
    Tab(u8),
    /// Activate an item of the list on screen, by index.
    Pick(u16),
    /// A click or tap on a screen cell, in buffer coordinates.
    TapCell {
        x: u16,
        y: u16,
    },
    /// A click or tap on a cell of the map, in map coordinates. Views that
    /// do their own layout send this instead of `TapCell`.
    MapCell {
        x: i32,
        y: i32,
    },
    /// Make a syscall.
    Sys(Syscall),
    /// Use the file descriptor in this slot (0 is fd 3).
    Fd(u8),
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
    /// What this becomes with Shift held: a move is a run. The move letters
    /// arrive already capitalised; this is for arrows and the like.
    pub fn with_shift(self, shift: bool) -> Input {
        match self {
            Input::Move(dir) if shift => Input::Run(dir),
            other => other,
        }
    }

    /// The standard binding for a printable key. Frontends handle
    /// non-printable keys (arrows, Enter, Escape, Tab) themselves.
    pub fn from_char(c: char) -> Option<Input> {
        Some(match c {
            'k' => Input::Move(Dir::N),
            'j' => Input::Move(Dir::S),
            'h' => Input::Move(Dir::W),
            'l' => Input::Move(Dir::E),
            'y' => Input::Move(Dir::NW),
            'u' => Input::Move(Dir::NE),
            'b' => Input::Move(Dir::SW),
            'n' => Input::Move(Dir::SE),
            'K' => Input::Run(Dir::N),
            'J' => Input::Run(Dir::S),
            'H' => Input::Run(Dir::W),
            'L' => Input::Run(Dir::E),
            'Y' => Input::Run(Dir::NW),
            'U' => Input::Run(Dir::NE),
            'B' => Input::Run(Dir::SW),
            'N' => Input::Run(Dir::SE),
            's' => Input::Explore,
            '.' | ' ' => Input::Wait,
            '>' => Input::Descend,
            '?' => Input::Help,
            'c' => Input::Sheet,
            'q' => Input::Quit,
            'r' => Input::Restart,
            '3' => Input::Fd(0),
            '4' => Input::Fd(1),
            '5' => Input::Fd(2),
            _ => Input::Sys(Syscall::from_key(c)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notsyncing_core::content::{FD_BASE, FD_SLOTS};

    #[test]
    fn movement_keys_cover_all_eight_directions() {
        let mut dirs: Vec<Dir> = "hjklyubn"
            .chars()
            .map(|c| match Input::from_char(c) {
                Some(Input::Move(d)) => d,
                other => panic!("{c} is {other:?}"),
            })
            .collect();
        dirs.sort_by_key(|d| d.delta());
        dirs.dedup();
        assert_eq!(dirs.len(), 8);
        assert_eq!(Input::from_char('Z'), None);
    }

    #[test]
    fn every_syscall_and_fd_has_a_key() {
        for sys in Syscall::ALL {
            assert_eq!(Input::from_char(sys.key()), Some(Input::Sys(sys)));
        }
        for slot in 0..FD_SLOTS {
            let key = char::from_digit((slot + FD_BASE) as u32, 10).unwrap();
            assert_eq!(Input::from_char(key), Some(Input::Fd(slot as u8)));
        }
    }
}
