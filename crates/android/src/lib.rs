//! The Android build of Not Syncing.
//!
//! Everything the game does lives in [`Session`], which is ordinary safe
//! Rust and is tested on the host. The `jni` module is a thin layer that
//! lets the Kotlin activity call it.

mod jni_glue;

use notsyncing_audio::Mixer;
use notsyncing_render::Renderer;
use notsyncing_ui::storage::Storage;
use notsyncing_ui::{App, AppConfig, Input};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// One running game: its state, its renderer and where it saves.
/// While playing, progress is written at most this often. Leaving the app
/// always writes it at once.
const SAVE_EVERY_MS: u32 = 5_000;

pub struct Session {
    app: App,
    renderer: Renderer,
    storage: Storage,
    /// Time since progress was last written.
    since_save_ms: u32,
    /// The synthesiser. It is shared with the thread that feeds the sound
    /// output, which must never have to wait for a frame to be drawn, so it
    /// has a lock of its own.
    mixer: Arc<Mutex<Mixer>>,
}

/// The sample rate assumed until the app says what the device uses.
const DEFAULT_SAMPLE_RATE: u32 = 48_000;

impl Session {
    /// Starts the game. `data_dir` is the app's private files directory.
    pub fn new(seed: u64, today: u32, data_dir: Option<PathBuf>) -> Self {
        let mut storage = Storage::new(data_dir);
        let app = App::new(AppConfig {
            seed,
            today,
            profile: storage.load_profile(),
        });
        Session {
            app,
            renderer: Renderer::new(),
            storage,
            since_save_ms: 0,
            mixer: Arc::new(Mutex::new(Mixer::new(DEFAULT_SAMPLE_RATE))),
        }
    }

    /// Advances time, draws a frame of `w` by `h` pixels and copies it into
    /// `out` as premultiplied RGBA, the layout of an `ARGB_8888` bitmap.
    /// Returns false, drawing nothing, if `out` is not exactly that size.
    pub fn frame(&mut self, out: &mut [u8], w: u32, h: u32, dt_ms: u32) -> bool {
        let needed = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4));
        if w == 0 || h == 0 || needed != Some(out.len()) {
            return false;
        }
        let dt = dt_ms.min(250);
        self.app.tick(dt);
        self.sync_sound();
        self.renderer.update(&self.app, dt);
        self.renderer.draw(&self.app, w, h);
        out.copy_from_slice(self.renderer.rgba());
        // Writing flushes to storage, and this is the thread that draws:
        // not on every frame that something changed.
        self.since_save_ms = self.since_save_ms.saturating_add(dt);
        if self.since_save_ms >= SAVE_EVERY_MS {
            self.persist();
        }
        true
    }

    /// Starts sound afresh at the device's sample rate, and returns the
    /// mixer for the output thread to draw samples from.
    pub fn start_sound(&mut self, sample_rate: u32) -> Arc<Mutex<Mixer>> {
        self.mixer = Arc::new(Mutex::new(Mixer::new(sample_rate)));
        self.sync_sound();
        self.mixer.clone()
    }

    /// Hands the mixer what the game has queued.
    fn sync_sound(&mut self) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.sync(&mut self.app);
        }
    }

    /// A touch at a pixel of the last frame.
    pub fn tap(&mut self, x: f32, y: f32) {
        if let Some(input) = self.renderer.input_at(x, y) {
            self.app.input(input);
        }
    }

    /// The system back gesture is Escape: it closes whatever is open, steps
    /// back a screen, opens the pause menu during a run, and leaves from the
    /// title.
    pub fn back(&mut self) {
        self.app.input(Input::Cancel);
    }

    /// A character from a hardware keyboard, or one of the named keys.
    pub fn key(&mut self, key: Key) {
        let input = match key {
            Key::Char(c) => Input::from_char(c).unwrap_or(Input::Other),
            Key::Enter => Input::Confirm,
            Key::Escape => Input::Cancel,
            Key::Tab => Input::NextPanel,
            Key::Up => Input::Move(notsyncing_core::Dir::N),
            Key::Down => Input::Move(notsyncing_core::Dir::S),
            Key::Left => Input::Move(notsyncing_core::Dir::W),
            Key::Right => Input::Move(notsyncing_core::Dir::E),
        };
        self.app.input(input);
    }

    /// Writes out anything unsaved. Called every frame, and when the
    /// activity is paused, which may be the last thing it ever hears.
    pub fn persist(&mut self) {
        self.since_save_ms = 0;
        if let Some(profile) = self.app.take_save() {
            self.storage.save_profile(&profile);
        }
        if let Some(replay) = self.app.take_replay() {
            self.storage.save_replay(&replay);
        }
    }

    pub fn should_quit(&self) -> bool {
        self.app.should_quit()
    }

    pub fn app(&self) -> &App {
        &self.app
    }
}

/// A key press from a hardware keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Tab,
    Up,
    Down,
    Left,
    Right,
}

impl Key {
    /// Decodes the integer the Kotlin side sends: a Unicode code point, or a
    /// negative number for a named key.
    pub fn from_code(code: i32) -> Option<Key> {
        Some(match code {
            -1 => Key::Enter,
            -2 => Key::Escape,
            -3 => Key::Tab,
            -4 => Key::Up,
            -5 => Key::Down,
            -6 => Key::Left,
            -7 => Key::Right,
            c if c > 0 => Key::Char(char::from_u32(c as u32)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notsyncing_ui::{Overlay, Screen};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "notsyncing-android-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// The centre of the first clickable region found by probing a grid.
    fn find_tap(s: &mut Session, w: u32, h: u32, want: Input) -> Option<(f32, f32)> {
        for y in (0..h).step_by(6) {
            for x in (0..w).step_by(6) {
                if s.renderer.input_at(x as f32, y as f32) == Some(want) {
                    return Some((x as f32 + 2.0, y as f32 + 2.0));
                }
            }
        }
        None
    }

    #[test]
    fn frames_fill_a_buffer_of_exactly_the_right_size() {
        let mut s = Session::new(1, 20_000, None);
        let (w, h) = (360u32, 780u32);
        let mut buf = vec![0u8; (w * h * 4) as usize];
        assert!(s.frame(&mut buf, w, h, 16));
        assert!(
            buf.chunks_exact(4).all(|p| p[3] == 255),
            "every pixel is opaque"
        );
        let distinct: std::collections::BTreeSet<[u8; 3]> = buf
            .chunks_exact(4)
            .step_by(11)
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        assert!(distinct.len() > 20, "the frame should not be blank");

        // The wrong size is refused and leaves the buffer alone.
        let mut small = vec![7u8; 16];
        assert!(!s.frame(&mut small, w, h, 16));
        assert!(small.iter().all(|b| *b == 7));
        assert!(!s.frame(&mut [], 0, 0, 16));
        assert!(!s.frame(&mut buf, u32::MAX, u32::MAX, 16));
    }

    #[test]
    fn touches_drive_the_game_from_title_to_play() {
        let mut s = Session::new(1, 20_000, None);
        let (w, h) = (360u32, 780u32);
        let mut buf = vec![0u8; (w * h * 4) as usize];
        s.frame(&mut buf, w, h, 16);
        assert_eq!(s.app().screen(), Screen::Title);
        let (x, y) =
            find_tap(&mut s, w, h, Input::Pick(0)).expect("the first menu row is on screen");
        s.tap(x, y);
        assert_eq!(s.app().screen(), Screen::Play);

        // A tap on the map next to the player walks there.
        s.frame(&mut buf, w, h, 16);
        let me = s.app().game().player_pos();
        let moved = notsyncing_core::Dir::ALL.into_iter().any(|d| {
            let to = me.step(d);
            let want = Input::MapCell { x: to.x, y: to.y };
            s.app().game().map.passable(to)
                && s.app().game().entity_at(to).is_none()
                && find_tap(&mut s, w, h, want).is_some_and(|(x, y)| {
                    s.tap(x, y);
                    true
                })
        });
        assert!(moved, "no neighbouring cell could be tapped");
        assert_ne!(s.app().game().player_pos(), me);
        // A tap on nothing is ignored.
        s.tap(-50.0, -50.0);
    }

    #[test]
    fn back_steps_out_one_level_at_a_time() {
        let mut s = Session::new(1, 20_000, None);
        s.key(Key::Enter);
        assert_eq!(s.app().screen(), Screen::Play);
        // In a run, back opens the menu, and back again closes it.
        s.back();
        assert_eq!(s.app().overlay(), Some(Overlay::Pause));
        s.back();
        assert_eq!(s.app().overlay(), None);
        assert_eq!(s.app().screen(), Screen::Play);

        // Leaving the run is on the menu, and asks first.
        s.back();
        for _ in 0..8 {
            s.key(Key::Down);
        }
        s.key(Key::Enter);
        assert_eq!(s.app().overlay(), Some(Overlay::ConfirmQuit));
        s.key(Key::Enter);
        assert_eq!(s.app().screen(), Screen::Title);
        assert!(!s.should_quit());
        s.back();
        assert!(s.should_quit());
    }

    #[test]
    fn keyboard_codes_decode() {
        assert_eq!(Key::from_code('h' as i32), Some(Key::Char('h')));
        assert_eq!(Key::from_code(-1), Some(Key::Enter));
        assert_eq!(Key::from_code(-7), Some(Key::Right));
        assert_eq!(Key::from_code(0), None);
        assert_eq!(Key::from_code(-99), None);
        assert_eq!(Key::from_code(0xD800), None, "not a character");

        let mut s = Session::new(1, 20_000, None);
        s.key(Key::Enter);
        let me = s.app().game().player_pos();
        for key in [
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::Char('y'),
            Key::Char('n'),
        ] {
            s.key(key);
        }
        s.key(Key::Char('?'));
        assert!(s.app().overlay().is_some());
        s.key(Key::Escape);
        assert!(s.app().overlay().is_none());
        let _ = me;
    }

    #[test]
    fn progress_is_saved_to_the_data_directory_and_read_back() {
        let dir = scratch("save");
        let mut s = Session::new(1, 20_000, Some(dir.clone()));
        s.key(Key::Enter); // Starting a run fills in the codex, which is worth saving.
        s.persist();
        let saved =
            std::fs::read_to_string(dir.join("profile.json")).expect("a profile was written");
        assert!(saved.contains("\"syscalls\""));

        let again = Session::new(2, 20_001, Some(dir.clone()));
        assert!(
            again.app().profile().codex_found() > 0,
            "the next launch sees it"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn playing_saves_now_and_then_and_leaving_saves_at_once() {
        let dir =
            std::env::temp_dir().join(format!("notsyncing-android-{}-pace", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::new(1, 20_000, Some(dir.clone()));
        let (w, h) = (64u32, 64u32);
        let mut out = vec![0u8; (w * h * 4) as usize];
        // Starting a run changes the profile, but one frame does not write it.
        s.key(Key::Enter);
        assert!(s.frame(&mut out, w, h, 16));
        assert!(!dir.join("profile.json").exists());
        // Leaving the app does, at once.
        s.persist();
        assert!(dir.join("profile.json").exists());

        // And so does simply playing on for long enough.
        std::fs::remove_file(dir.join("profile.json")).unwrap();
        s.key(Key::Escape);
        for _ in 0..3 {
            s.key(Key::Down);
        }
        s.key(Key::Enter); // a setting changed: something to save
        let mut frames = 0;
        while !dir.join("profile.json").exists() {
            assert!(s.frame(&mut out, w, h, 250));
            frames += 1;
            assert!(frames <= SAVE_EVERY_MS / 250 + 1, "never saved");
        }
        assert!(frames > 1, "not on the very next frame");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_happens_in_the_game_reaches_the_sound_output() {
        let mut s = Session::new(1, 20_000, None);
        let mixer = s.start_sound(44_100);
        assert_eq!(mixer.lock().unwrap().sample_rate(), 44_100);
        let (w, h) = (64u32, 64u32);
        let mut out = vec![0u8; (w * h * 4) as usize];

        // The title screen has music.
        assert!(s.frame(&mut out, w, h, 16));
        let mut samples = vec![0i16; 44_100 * 2];
        mixer.lock().unwrap().fill_i16(&mut samples);
        assert!(
            samples.iter().any(|v| v.unsigned_abs() > 200),
            "music plays"
        );

        // A key press is heard on the next frame, and only once.
        s.key(Key::Down);
        assert_eq!(mixer.lock().unwrap().voices(), 0, "not before the frame");
        assert!(s.frame(&mut out, w, h, 16));
        assert_eq!(mixer.lock().unwrap().voices(), 1);
        assert!(s.frame(&mut out, w, h, 16));
        assert_eq!(mixer.lock().unwrap().voices(), 1);
        assert!(s.app().scene().pressure == 0);

        // Starting sound again, as on returning to the app, begins clean.
        let again = s.start_sound(48_000);
        assert_eq!(again.lock().unwrap().voices(), 0);
        assert_eq!(again.lock().unwrap().sample_rate(), 48_000);
    }
}
