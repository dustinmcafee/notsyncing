//! Application state: which screen is up, the current run, and how input
//! and elapsed time change them. Drawing lives in `render`.

use crate::input::Input;
use crate::profile::{Profile, RunRecord, WALK_SPEEDS};
use crate::sound::{self, Cue, Mood, SOUND_LEVELS, Scene, Sound};
use crate::theme::{Theme, Tone};
use crate::tips::Tip;
use notsyncing_core::content::{FD_BASE, Loot};
use notsyncing_core::event::Denial;
use notsyncing_core::{
    Action, Class, Dir, Errno, Event, Game, Kind, PLAYER_PID, Pos, Region, Replay, RunState,
    Syscall, Tile, path, rng,
};
use ratatui::layout::{Position, Rect};
use std::collections::{BTreeSet, VecDeque};

const LOG_CAPACITY: usize = 300;
const HIT_MS: u32 = 160;
const DISSOLVE_MS: u32 = 420;
const SPARK_MS: u32 = 220;
const BEAM_MS: u32 = 130;
const FLOATER_MS: u32 = 900;
/// Taps are ignored this long after a run ends, so a tap meant for the game
/// does not immediately dismiss the summary.
const END_SCREEN_GUARD_MS: u32 = 600;
/// Playback speeds for the replay viewer, in milliseconds per action.
pub(crate) const REPLAY_SPEEDS: [u32; 5] = [400, 200, 100, 50, 20];
const DAILY_SALT: u64 = 0x6E6F_7473_796E_6369;

/// What a frontend hands the app at start-up.
#[derive(Clone, Debug, Default)]
pub struct AppConfig {
    /// Seed for the first ordinary run; later runs derive theirs from it.
    pub seed: u64,
    /// Days since 1970-01-01, for the daily run and for history.
    pub today: u32,
    /// The saved profile, if there is one.
    pub profile: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Classes,
    Codex,
    History,
    Settings,
    Play,
    End,
    Replay,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overlay {
    Help,
    Sheet,
    /// Abandon the run and go back to the title?
    ConfirmQuit,
    /// Abandon the run and leave the program?
    ConfirmExit,
    /// The menu Escape opens during a run.
    Pause,
}

/// The bottom panel shown in the compact layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Dmesg,
    Top,
    Sys,
}

impl Panel {
    pub(crate) const ALL: [Panel; 3] = [Panel::Dmesg, Panel::Top, Panel::Sys];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Panel::Dmesg => " dmesg ",
            Panel::Top => " top ",
            Panel::Sys => " sys ",
        }
    }
}

/// What is being aimed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aim {
    Sys(Syscall),
    /// A file descriptor slot.
    Fd(u8),
}

/// What movement keys and taps currently mean.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Normal,
    /// Choosing the cell something applies to.
    Target {
        aim: Aim,
        cursor: Pos,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TitleItem {
    Run,
    Daily,
    Class,
    Codex,
    History,
    Settings,
    Quit,
}

pub(crate) const TITLE_ITEMS: [TitleItem; 7] = [
    TitleItem::Run,
    TitleItem::Daily,
    TitleItem::Class,
    TitleItem::Codex,
    TitleItem::History,
    TitleItem::Settings,
    TitleItem::Quit,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SettingsItem {
    Sound,
    Music,
    Theme,
    Walk,
    Tips,
    ResetTips,
    Back,
}

/// The rows of the pause menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PauseItem {
    Resume,
    Help,
    Status,
    Sound,
    Music,
    Theme,
    Walk,
    Tips,
    Abandon,
    Exit,
}

pub(crate) const PAUSE_ITEMS: [PauseItem; 10] = [
    PauseItem::Resume,
    PauseItem::Help,
    PauseItem::Status,
    PauseItem::Sound,
    PauseItem::Music,
    PauseItem::Theme,
    PauseItem::Walk,
    PauseItem::Tips,
    PauseItem::Abandon,
    PauseItem::Exit,
];

/// Sounds wait here for a frontend to collect them. One that never does,
/// such as the terminal, must not make the queue grow for ever.
const CUES_MAX: usize = 48;

pub(crate) const SETTINGS_ITEMS: [SettingsItem; 7] = [
    SettingsItem::Sound,
    SettingsItem::Music,
    SettingsItem::Theme,
    SettingsItem::Walk,
    SettingsItem::Tips,
    SettingsItem::ResetTips,
    SettingsItem::Back,
];

pub(crate) const CODEX_TABS: [&str; 5] = ["procs", "calls", "files", "libs", "regions"];

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub stamp: String,
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EffectKind {
    /// Something was hit here.
    Hit,
    /// This cell is being reclaimed.
    Dissolve,
    /// Something appeared or changed here.
    Spark,
    /// A signal passing through.
    Beam,
}

/// Something brief happening on a map cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub pos: Pos,
    pub ttl_ms: u32,
    /// How long it lasts in all, so a view can tell how far along it is.
    pub life_ms: u32,
    pub kind: EffectKind,
}

/// A short text rising from a map cell: damage taken, memory gained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Floater {
    pub pos: Pos,
    pub text: String,
    pub tone: Tone,
    pub ttl_ms: u32,
    pub life_ms: u32,
}

/// Where the map was last drawn, for turning a tap into a map cell.
#[derive(Clone, Copy)]
pub(crate) struct MapView {
    pub area: Rect,
    pub origin: Pos,
}

/// A recording being played back.
pub(crate) struct Viewer {
    pub replay: Replay,
    pub index: usize,
    pub paused: bool,
    pub speed: usize,
    acc_ms: u32,
}

pub struct App {
    pub(crate) game: Game,
    pub(crate) screen: Screen,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) panel: Panel,
    pub(crate) mode: Mode,
    pub(crate) log: VecDeque<LogLine>,
    pub(crate) effects: Vec<Effect>,
    pub(crate) floaters: Vec<Floater>,
    /// Remaining cells of a tap-to-walk route, next step last.
    travel: Vec<Pos>,
    travel_ms: u32,
    /// True while auto-explore is choosing the routes.
    exploring: bool,
    /// Edges of the known map that auto-explore has already walked to on
    /// this floor, so that it never goes back for a corner it cannot see into.
    explore_done: BTreeSet<Pos>,
    /// Hostiles auto-explore has already stopped for.
    explore_noticed: BTreeSet<u32>,
    pub(crate) map_view: Option<MapView>,
    /// Tappable regions recorded by the last draw, and what each does.
    pub(crate) hits: Vec<(Rect, Input)>,

    pub(crate) profile: Profile,
    pub(crate) theme: Theme,
    dirty: bool,
    /// Seed the next ordinary run will use.
    pub(crate) next_seed: u64,
    pub(crate) today: u32,
    /// The current run is today's daily seed.
    pub(crate) daily: bool,
    /// The current run is the daily attempt that counts.
    pub(crate) daily_counts: bool,
    recorded: Vec<Action>,
    replay_out: Option<String>,
    pub(crate) viewer: Option<Viewer>,
    /// Classes the run that just ended unlocked.
    pub(crate) unlocked_now: Vec<Class>,

    pub(crate) menu: usize,
    pub(crate) class_cursor: usize,
    pub(crate) codex_tab: usize,
    pub(crate) codex_row: usize,
    pub(crate) settings_row: usize,
    pub(crate) pause_row: usize,
    /// Sounds not yet collected by the frontend.
    cues: Vec<Cue>,
    pub(crate) history_scroll: usize,

    screen_ms: u32,
    log_tick: u32,
    log_seq: u32,
    quit: bool,
}

/// Cells on the straight line between two cells, ends excluded.
fn line_between(a: Pos, b: Pos) -> Vec<Pos> {
    let steps = a.cheb(b);
    (1..steps)
        .map(|i| {
            // Rounded linear interpolation; exact for the eight directions.
            let lerp =
                |from: i32, to: i32| from + ((to - from) * 2 * i + steps).div_euclid(2 * steps);
            Pos::new(lerp(a.x, b.x), lerp(a.y, b.y))
        })
        .collect()
}

pub fn daily_seed(today: u32) -> u64 {
    rng::mix(u64::from(today) ^ DAILY_SALT)
}

impl App {
    pub fn new(config: AppConfig) -> Self {
        let profile = config
            .profile
            .as_deref()
            .map(Profile::from_json)
            .unwrap_or_default();
        App {
            game: Game::new(config.seed, profile.class),
            screen: Screen::Title,
            overlay: None,
            panel: Panel::Dmesg,
            mode: Mode::Normal,
            log: VecDeque::new(),
            effects: Vec::new(),
            floaters: Vec::new(),
            travel: Vec::new(),
            travel_ms: 0,
            exploring: false,
            explore_done: BTreeSet::new(),
            explore_noticed: BTreeSet::new(),
            map_view: None,
            hits: Vec::new(),
            theme: profile.theme.theme(),
            profile,
            dirty: false,
            next_seed: config.seed,
            today: config.today,
            daily: false,
            daily_counts: false,
            recorded: Vec::new(),
            replay_out: None,
            viewer: None,
            unlocked_now: Vec::new(),
            menu: 0,
            class_cursor: 0,
            codex_tab: 0,
            codex_row: 0,
            settings_row: 0,
            pause_row: 0,
            cues: Vec::new(),
            history_scroll: 0,
            screen_ms: 0,
            log_tick: 0,
            log_seq: 0,
            quit: false,
        }
    }

    // ---- what a frontend may ask ------------------------------------------

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn overlay(&self) -> Option<Overlay> {
        self.overlay
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn panel(&self) -> Panel {
        self.panel
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// True while something on screen is changing without input, so the
    /// frontend should keep redrawing at full frame rate.
    pub fn is_animating(&self) -> bool {
        let replaying = self.screen == Screen::Replay
            && self
                .viewer
                .as_ref()
                .is_some_and(|v| !v.paused && v.index < v.replay.actions.len());
        !self.effects.is_empty() || !self.floaters.is_empty() || self.is_travelling() || replaying
    }

    /// True while a tap-to-walk route is still being followed, or
    /// auto-explore is under way.
    pub fn is_travelling(&self) -> bool {
        !self.travel.is_empty() || self.exploring
    }

    pub fn is_exploring(&self) -> bool {
        self.exploring
    }

    // ---- sound -------------------------------------------------------------

    /// The sounds made since this was last called, oldest first.
    pub fn take_cues(&mut self) -> Vec<Cue> {
        std::mem::take(&mut self.cues)
    }

    /// How loud the player wants it: 0 is off, 3 the loudest.
    pub fn sound_level(&self) -> u8 {
        self.profile.sound
    }

    pub fn music_on(&self) -> bool {
        self.profile.music
    }

    /// What the soundtrack should be following right now.
    pub fn scene(&self) -> Scene {
        let g = &self.game;
        let mood = match self.screen {
            Screen::Play | Screen::Replay => Mood::Floor(g.region),
            Screen::End => Mood::Ended {
                won: g.state == RunState::Won,
            },
            _ => Mood::Menu,
        };
        let playing = matches!(mood, Mood::Floor(_));
        Scene {
            mood,
            pressure: if playing {
                g.pressure().clamp(0, 1000) as u16
            } else {
                0
            },
            hunted: playing && self.hunted(),
            boss: playing && g.boss().is_some_and(|b| b.awake),
            paused: self.overlay.is_some(),
        }
    }

    fn cue(&mut self, cue: Cue) {
        if self.cues.len() < CUES_MAX {
            self.cues.push(cue);
        }
    }

    /// What can be heard to have changed in the interface: which screen or
    /// overlay is up, where each menu's cursor is, and the settings.
    #[allow(clippy::type_complexity)]
    fn ui_state(&self) -> ((Screen, Option<Overlay>, bool), [usize; 6], [u32; 3]) {
        (
            (self.screen, self.overlay, self.mode == Mode::Normal),
            [
                self.menu,
                self.class_cursor,
                self.codex_tab,
                self.codex_row,
                self.settings_row,
                self.pause_row,
            ],
            [
                u32::from(self.profile.sound) | (u32::from(self.profile.music) << 8),
                self.profile.walk_ms | (u32::from(self.profile.tips_on) << 16),
                self.profile.theme as u32 | ((self.profile.class as u32) << 8),
            ],
        )
    }

    /// The profile as JSON, if it has changed since this was last called.
    /// The frontend should write it somewhere durable.
    pub fn take_save(&mut self) -> Option<String> {
        std::mem::take(&mut self.dirty).then(|| self.profile.to_json())
    }

    /// The recording of the run that just ended, once.
    pub fn take_replay(&mut self) -> Option<String> {
        self.replay_out.take()
    }

    /// Starts playing back a recording. Fails if it is not valid, was made
    /// by another version, or no longer plays back to its recorded ending.
    pub fn load_replay(&mut self, json: &str) -> Result<(), String> {
        // The parser quotes what it could not read, and a recording comes
        // from somebody else: keep control characters out of the message.
        let replay: Replay = serde_json::from_str(json).map_err(|e| {
            let why: String = e
                .to_string()
                .chars()
                .map(|c| if c.is_control() { '\u{fffd}' } else { c })
                .take(200)
                .collect();
            format!("not a recording: {why}")
        })?;
        replay.verify().map_err(|e| e.to_string())?;
        self.game = replay.start();
        self.viewer = Some(Viewer {
            replay,
            index: 0,
            paused: false,
            speed: 2,
            acc_ms: 0,
        });
        self.reset_run_view();
        self.set_screen(Screen::Replay);
        self.push_log(Tone::Kernel, "replaying a recorded run".to_string());
        Ok(())
    }

    // ---- small queries -----------------------------------------------------

    /// Whether the player could make this syscall right now, at some target.
    pub(crate) fn usable(&self, sys: Syscall) -> bool {
        if sys.targeted() {
            self.game
                .targets(sys)
                .iter()
                .any(|t| self.game.check(sys, Some(*t)).is_ok())
        } else {
            self.game.check(sys, None).is_ok()
        }
    }

    pub(crate) fn aim_targets(&self, aim: Aim) -> Vec<Pos> {
        match aim {
            Aim::Sys(sys) => self.game.targets(sys),
            Aim::Fd(slot) => self.game.fd_targets(slot),
        }
    }

    pub(crate) fn aim_range(&self, aim: Aim) -> i32 {
        match aim {
            Aim::Sys(sys) => sys.range(),
            Aim::Fd(slot) => self.game.fds[usize::from(slot)].map_or(0, |i| i.range()),
        }
    }

    pub(crate) fn aim_name(&self, aim: Aim) -> &'static str {
        match aim {
            Aim::Sys(sys) => sys.name(),
            Aim::Fd(slot) => self.game.fds[usize::from(slot)].map_or("fd", |i| i.name()),
        }
    }

    /// The map cell drawn at a screen position, if any.
    fn cell_at(&self, x: u16, y: u16) -> Option<Pos> {
        let view = self
            .map_view
            .filter(|v| v.area.contains(Position::new(x, y)))?;
        Some(Pos::new(
            view.origin.x + i32::from(x - view.area.x),
            view.origin.y + i32::from(y - view.area.y),
        ))
    }

    /// What a tap at a screen position activates, if anything.
    fn hit_at(&self, x: u16, y: u16) -> Option<Input> {
        let at = Position::new(x, y);
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(at))
            .map(|(_, i)| *i)
    }

    /// True when walking on autopilot would be reckless.
    fn in_danger(&self) -> bool {
        let hunted = self.game.oom_killer().is_some()
            && self.game.oom_target().is_some_and(|t| t.is_player());
        hunted || self.game.hostile_visible()
    }

    pub(crate) fn walk_ms(&self) -> u32 {
        self.profile.walk_ms
    }

    // ---- input -----------------------------------------------------------

    pub fn input(&mut self, input: Input) {
        let before = self.ui_state();
        self.handle(input);
        // The interface answers what was done to it: a tick when a cursor
        // moves, and a click or a step back when something opens, closes
        // or changes.
        let after = self.ui_state();
        if after == before {
            return;
        }
        let sound = if before.0 != after.0 {
            // Something opening is a click, whatever key opened it. Leaving
            // a screen or closing what was open is a step back.
            let opened = after.0.1.is_some() && before.0.1 != after.0.1;
            let closed = before.0.1.is_some() && after.0.1.is_none();
            let left = matches!(input, Input::Cancel | Input::Quit);
            if !opened && (closed || left) {
                Sound::MenuBack
            } else {
                Sound::MenuSelect
            }
        } else if before.2 != after.2 {
            Sound::MenuSelect
        } else {
            Sound::MenuMove
        };
        self.cue(Cue::centre(sound));
    }

    fn handle(&mut self, input: Input) {
        if input == Input::ForceQuit {
            self.quit = true;
            return;
        }
        // A tap on something drawn as tappable becomes whatever it does.
        let input = match input {
            Input::TapCell { x, y } => self.hit_at(x, y).unwrap_or(input),
            other => other,
        };
        // Running only means something on the map. Anywhere else, a move
        // key with Shift held is still a move key.
        let walking =
            self.screen == Screen::Play && self.overlay.is_none() && self.mode == Mode::Normal;
        let input = match input {
            Input::Run(dir) if !walking => Input::Move(dir),
            other => other,
        };
        if let Some(overlay) = self.overlay.take() {
            match overlay {
                Overlay::Pause => self.pause_input(input),
                Overlay::ConfirmQuit if matches!(input, Input::Confirm | Input::Quit) => {
                    self.viewer = None;
                    self.set_screen(Screen::Title);
                }
                Overlay::ConfirmExit if input == Input::Confirm => self.quit = true,
                // Any other input just dismisses the overlay.
                _ => {}
            }
            return;
        }
        match self.screen {
            Screen::Title => self.title_input(input),
            Screen::Classes => self.classes_input(input),
            Screen::Codex => self.codex_input(input),
            Screen::History => self.history_input(input),
            Screen::Settings => self.settings_input(input),
            Screen::Play => match self.mode {
                Mode::Normal => self.play_input(input),
                Mode::Target { aim, cursor } => self.target_input(aim, cursor, input),
            },
            Screen::End => match input {
                Input::Confirm | Input::Restart => self.start_run(false),
                Input::TapCell { .. } | Input::MapCell { .. }
                    if self.screen_ms >= END_SCREEN_GUARD_MS =>
                {
                    self.start_run(false)
                }
                Input::Quit | Input::Cancel => self.set_screen(Screen::Title),
                Input::Help => self.overlay = Some(Overlay::Help),
                _ => {}
            },
            Screen::Replay => self.replay_input(input),
        }
    }

    fn step_cursor(cursor: usize, len: usize, dir: Dir) -> usize {
        match dir {
            Dir::N | Dir::NE | Dir::NW => cursor.checked_sub(1).unwrap_or(len.saturating_sub(1)),
            Dir::S | Dir::SE | Dir::SW => (cursor + 1) % len.max(1),
            _ => cursor,
        }
    }

    fn title_input(&mut self, input: Input) {
        match input {
            Input::Move(dir) => self.menu = Self::step_cursor(self.menu, TITLE_ITEMS.len(), dir),
            Input::Pick(i) if usize::from(i) < TITLE_ITEMS.len() => {
                self.menu = usize::from(i);
                self.title_activate();
            }
            Input::Confirm => self.title_activate(),
            Input::Restart => self.start_run(false),
            Input::Quit | Input::Cancel => self.quit = true,
            Input::Help => self.overlay = Some(Overlay::Help),
            _ => {}
        }
    }

    fn title_activate(&mut self) {
        match TITLE_ITEMS[self.menu] {
            TitleItem::Run => self.start_run(false),
            TitleItem::Daily => self.start_run(true),
            TitleItem::Class => {
                self.class_cursor = Class::ALL
                    .iter()
                    .position(|c| *c == self.profile.class)
                    .unwrap_or(0);
                self.set_screen(Screen::Classes);
            }
            TitleItem::Codex => self.set_screen(Screen::Codex),
            TitleItem::History => {
                self.history_scroll = 0;
                self.set_screen(Screen::History);
            }
            TitleItem::Settings => self.set_screen(Screen::Settings),
            TitleItem::Quit => self.quit = true,
        }
    }

    fn classes_input(&mut self, input: Input) {
        match input {
            Input::Move(dir) => {
                self.class_cursor = Self::step_cursor(self.class_cursor, Class::ALL.len(), dir);
            }
            Input::Pick(i) if usize::from(i) < Class::ALL.len() => {
                self.class_cursor = usize::from(i);
                self.choose_class();
            }
            Input::Confirm => self.choose_class(),
            Input::Cancel | Input::Quit => self.set_screen(Screen::Title),
            _ => {}
        }
    }

    fn choose_class(&mut self) {
        let class = Class::ALL[self.class_cursor];
        if self.profile.unlocked.contains(&class) {
            self.profile.class = class;
            self.dirty = true;
            self.set_screen(Screen::Title);
        }
    }

    pub(crate) fn codex_len(&self) -> usize {
        match self.codex_tab {
            0 => Kind::CODEX.len(),
            1 => Syscall::ALL.len(),
            2 => notsyncing_core::FdItem::ALL.len(),
            3 => notsyncing_core::Perk::ALL.len(),
            _ => Region::ALL.len(),
        }
    }

    fn codex_input(&mut self, input: Input) {
        let tabs = CODEX_TABS.len();
        match input {
            Input::Move(Dir::E) | Input::NextPanel => {
                self.codex_tab = (self.codex_tab + 1) % tabs;
                self.codex_row = 0;
            }
            Input::Move(Dir::W) => {
                self.codex_tab = (self.codex_tab + tabs - 1) % tabs;
                self.codex_row = 0;
            }
            Input::Tab(i) if usize::from(i) < tabs => {
                self.codex_tab = usize::from(i);
                self.codex_row = 0;
            }
            Input::Move(dir) => {
                self.codex_row = Self::step_cursor(self.codex_row, self.codex_len(), dir);
            }
            Input::Pick(i) if usize::from(i) < self.codex_len() => self.codex_row = usize::from(i),
            Input::Cancel | Input::Quit | Input::Confirm => self.set_screen(Screen::Title),
            _ => {}
        }
    }

    fn history_input(&mut self, input: Input) {
        let len = self.profile.history.len();
        match input {
            Input::Move(Dir::S) => {
                self.history_scroll = (self.history_scroll + 1).min(len.saturating_sub(1))
            }
            Input::Move(Dir::N) => self.history_scroll = self.history_scroll.saturating_sub(1),
            Input::Cancel | Input::Quit | Input::Confirm => self.set_screen(Screen::Title),
            _ => {}
        }
    }

    fn settings_input(&mut self, input: Input) {
        match input {
            Input::Move(dir @ (Dir::N | Dir::S)) => {
                self.settings_row = Self::step_cursor(self.settings_row, SETTINGS_ITEMS.len(), dir);
            }
            Input::Pick(i) if usize::from(i) < SETTINGS_ITEMS.len() => {
                self.settings_row = usize::from(i);
                self.settings_change();
            }
            Input::Confirm | Input::Move(Dir::E | Dir::W) => self.settings_change(),
            Input::Cancel | Input::Quit => self.set_screen(Screen::Title),
            _ => {}
        }
    }

    /// The pause menu: the run waits underneath until it is closed.
    fn pause_input(&mut self, input: Input) {
        self.overlay = Some(Overlay::Pause);
        let item = PAUSE_ITEMS[self.pause_row];
        match input {
            Input::Move(dir @ (Dir::N | Dir::S)) => {
                self.pause_row = Self::step_cursor(self.pause_row, PAUSE_ITEMS.len(), dir);
            }
            Input::Pick(i) if usize::from(i) < PAUSE_ITEMS.len() => {
                self.pause_row = usize::from(i);
                self.pause_activate();
            }
            Input::Confirm => self.pause_activate(),
            // Left and right change a setting, and do nothing to the rest.
            Input::Move(Dir::E | Dir::W)
                if matches!(
                    item,
                    PauseItem::Sound
                        | PauseItem::Music
                        | PauseItem::Theme
                        | PauseItem::Walk
                        | PauseItem::Tips
                ) =>
            {
                self.pause_activate();
            }
            Input::Help => self.overlay = Some(Overlay::Help),
            Input::Quit => self.overlay = Some(Overlay::ConfirmQuit),
            // Escape, or a tap anywhere off the menu, goes back to the run.
            Input::Cancel | Input::TapCell { .. } | Input::MapCell { .. } => self.overlay = None,
            _ => {}
        }
    }

    fn pause_activate(&mut self) {
        match PAUSE_ITEMS[self.pause_row] {
            PauseItem::Resume => self.overlay = None,
            PauseItem::Help => self.overlay = Some(Overlay::Help),
            PauseItem::Status => self.overlay = Some(Overlay::Sheet),
            PauseItem::Sound => self.setting_change(SettingsItem::Sound),
            PauseItem::Music => self.setting_change(SettingsItem::Music),
            PauseItem::Theme => self.setting_change(SettingsItem::Theme),
            PauseItem::Walk => self.setting_change(SettingsItem::Walk),
            PauseItem::Tips => self.setting_change(SettingsItem::Tips),
            PauseItem::Abandon => self.overlay = Some(Overlay::ConfirmQuit),
            PauseItem::Exit => self.overlay = Some(Overlay::ConfirmExit),
        }
    }

    fn settings_change(&mut self) {
        self.setting_change(SETTINGS_ITEMS[self.settings_row]);
    }

    fn setting_change(&mut self, item: SettingsItem) {
        match item {
            SettingsItem::Sound => {
                self.profile.sound = (self.profile.sound + 1) % SOUND_LEVELS.len() as u8;
            }
            SettingsItem::Music => self.profile.music = !self.profile.music,
            SettingsItem::Theme => {
                self.profile.theme = self.profile.theme.next();
                self.theme = self.profile.theme.theme();
            }
            SettingsItem::Walk => {
                let i = WALK_SPEEDS
                    .iter()
                    .position(|(ms, _)| *ms == self.profile.walk_ms)
                    .unwrap_or(1);
                self.profile.walk_ms = WALK_SPEEDS[(i + 1) % WALK_SPEEDS.len()].0;
            }
            SettingsItem::Tips => self.profile.tips_on = !self.profile.tips_on,
            SettingsItem::ResetTips => {
                self.profile.tips.clear();
                self.profile.tips_on = true;
            }
            SettingsItem::Back => {
                self.set_screen(Screen::Title);
                return;
            }
        }
        self.dirty = true;
    }

    fn play_input(&mut self, input: Input) {
        match input {
            Input::Move(dir) => {
                self.stop_travel();
                self.act(Action::Move(dir));
            }
            Input::Wait => {
                self.stop_travel();
                self.act(Action::Wait);
            }
            Input::Run(dir) => self.run(dir),
            Input::Explore => self.explore(),
            Input::Descend => {
                self.stop_travel();
                self.act(Action::Descend);
            }
            Input::Confirm => {
                if self.game.on_exit() {
                    self.act(Action::Descend);
                }
            }
            Input::Sys(sys) => self.begin(Aim::Sys(sys)),
            Input::Fd(slot) => self.begin(Aim::Fd(slot)),
            Input::StopWalk => self.stop_travel(),
            // Escape stops a walk; with nothing to stop, it opens the menu.
            Input::Cancel if self.is_travelling() => self.stop_travel(),
            Input::Cancel => {
                self.pause_row = 0;
                self.overlay = Some(Overlay::Pause);
            }
            Input::Quit => self.overlay = Some(Overlay::ConfirmQuit),
            Input::Help => self.overlay = Some(Overlay::Help),
            Input::Sheet => self.overlay = Some(Overlay::Sheet),
            Input::NextPanel => self.next_panel(),
            Input::Tab(i) => {
                if let Some(panel) = Panel::ALL.get(usize::from(i)) {
                    self.panel = *panel;
                }
            }
            Input::TapCell { x, y } => {
                if let Some(cell) = self.cell_at(x, y) {
                    self.tap_cell(cell);
                }
            }
            Input::MapCell { x, y } => self.tap_cell(Pos::new(x, y)),
            Input::Restart | Input::ForceQuit | Input::Other | Input::Pick(_) => {}
        }
    }

    /// Makes a call or uses an item, opening the cursor first if it needs
    /// a target.
    fn begin(&mut self, aim: Aim) {
        self.stop_travel();
        let needs_target = self.aim_range(aim) > 0;
        if !needs_target {
            self.act(match aim {
                Aim::Sys(sys) => Action::Sys(sys, None),
                Aim::Fd(slot) => Action::UseFd(slot, None),
            });
            return;
        }
        // Report why not, rather than opening a cursor with nowhere to go.
        let refused = match aim {
            Aim::Sys(sys) if !self.game.knows(sys) => Some(Errno::Enosys),
            _ => None,
        };
        if let Some(errno) = refused {
            self.push_log(
                Tone::Warn,
                format!(
                    "{}: {} ({})",
                    self.aim_name(aim),
                    errno.text(),
                    errno.name()
                ),
            );
            return;
        }
        match self.aim_targets(aim).first() {
            Some(&cursor) => self.mode = Mode::Target { aim, cursor },
            None => self.push_log(
                Tone::Warn,
                format!("{}: nothing in range", self.aim_name(aim)),
            ),
        }
    }

    fn target_input(&mut self, aim: Aim, cursor: Pos, input: Input) {
        match input {
            Input::Move(dir) => {
                let next = cursor.step(dir);
                let in_reach = self.game.player_pos().cheb(next) <= self.aim_range(aim);
                if in_reach && self.game.map.in_bounds(next) {
                    self.mode = Mode::Target { aim, cursor: next };
                }
            }
            Input::NextPanel => {
                // Cycle through the sensible targets.
                let targets = self.aim_targets(aim);
                let at = targets.iter().position(|t| *t == cursor);
                let next = at.map_or(0, |i| (i + 1) % targets.len().max(1));
                if let Some(&cursor) = targets.get(next) {
                    self.mode = Mode::Target { aim, cursor };
                }
            }
            Input::Confirm => self.fire(aim, cursor),
            // Pressing the same key again fires at the suggested target.
            Input::Sys(sys) if aim == Aim::Sys(sys) => self.fire(aim, cursor),
            Input::Fd(slot) if aim == Aim::Fd(slot) => self.fire(aim, cursor),
            Input::Sys(sys) => {
                self.mode = Mode::Normal;
                self.begin(Aim::Sys(sys));
            }
            Input::Fd(slot) => {
                self.mode = Mode::Normal;
                self.begin(Aim::Fd(slot));
            }
            Input::TapCell { x, y } => match self.cell_at(x, y) {
                Some(cell) => {
                    self.mode = Mode::Target { aim, cursor: cell };
                    self.fire(aim, cell);
                }
                None => self.mode = Mode::Normal,
            },
            Input::MapCell { x, y } => {
                let cell = Pos::new(x, y);
                self.mode = Mode::Target { aim, cursor: cell };
                self.fire(aim, cell);
            }
            Input::Cancel | Input::Quit => self.mode = Mode::Normal,
            Input::Help => self.overlay = Some(Overlay::Help),
            _ => {}
        }
    }

    fn fire(&mut self, aim: Aim, cursor: Pos) {
        let action = match aim {
            Aim::Sys(sys) => Action::Sys(sys, Some(cursor)),
            Aim::Fd(slot) => Action::UseFd(slot, Some(cursor)),
        };
        // A refused call leaves the cursor up so the aim can be corrected.
        if self.act(action) {
            self.mode = Mode::Normal;
        }
    }

    fn next_panel(&mut self) {
        let at = Panel::ALL
            .iter()
            .position(|p| *p == self.panel)
            .unwrap_or(0);
        self.panel = Panel::ALL[(at + 1) % Panel::ALL.len()];
    }

    fn tap_cell(&mut self, target: Pos) {
        let me = self.game.player_pos();
        self.stop_travel();

        if target == me {
            // Tapping yourself: take the exit if you are on it, else wait.
            let action = if self.game.on_exit() {
                Action::Descend
            } else {
                Action::Wait
            };
            self.act(action);
            return;
        }
        if let Some(dir) = me.dir_to(target) {
            // Adjacent: step there, or attack whatever is standing there.
            self.act(Action::Move(dir));
            return;
        }
        let map = &self.game.map;
        if !map.is_seen(target) || !map.passable(target) {
            return;
        }
        // Walk only over ground that is known, and not through jump slots,
        // which would carry the route somewhere else entirely.
        let known = |p: Pos| {
            map.is_seen(p) && map.passable(p) && (map.tiles[p] != Tile::Plt || p == target)
        };
        let Some(mut route) = path::path(map.w(), map.h(), me, target, known) else {
            return;
        };
        if self.in_danger() {
            // With a threat about, move one deliberate step at a time.
            route.truncate(1);
        }
        route.reverse();
        self.travel = route;
        self.travel_ms = self.walk_ms();
    }

    fn replay_input(&mut self, input: Input) {
        let Some(v) = self.viewer.as_mut() else {
            self.set_screen(Screen::Title);
            return;
        };
        match input {
            Input::Wait | Input::Confirm => v.paused = !v.paused,
            Input::Move(Dir::N) => v.speed = (v.speed + 1).min(REPLAY_SPEEDS.len() - 1),
            Input::Move(Dir::S) => v.speed = v.speed.saturating_sub(1),
            Input::Move(Dir::E) => {
                v.paused = true;
                self.replay_step();
            }
            Input::NextPanel => self.next_panel(),
            Input::Tab(i) => {
                if let Some(panel) = Panel::ALL.get(usize::from(i)) {
                    self.panel = *panel;
                }
            }
            Input::Help => self.overlay = Some(Overlay::Help),
            Input::Sheet => self.overlay = Some(Overlay::Sheet),
            Input::Cancel | Input::Quit => {
                self.viewer = None;
                self.set_screen(Screen::Title);
            }
            _ => {}
        }
    }

    fn replay_step(&mut self) {
        let Some(v) = self.viewer.as_mut() else {
            return;
        };
        let Some(&action) = v.replay.actions.get(v.index) else {
            return;
        };
        v.index += 1;
        self.act(action);
    }

    // ---- time ------------------------------------------------------------

    /// Advances animations, tap-to-walk and replay playback by `dt_ms` of
    /// real time.
    pub fn tick(&mut self, dt_ms: u32) {
        self.screen_ms = self.screen_ms.saturating_add(dt_ms);
        for e in &mut self.effects {
            e.ttl_ms = e.ttl_ms.saturating_sub(dt_ms);
        }
        self.effects.retain(|e| e.ttl_ms > 0);
        for f in &mut self.floaters {
            f.ttl_ms = f.ttl_ms.saturating_sub(dt_ms);
        }
        self.floaters.retain(|f| f.ttl_ms > 0);

        if self.screen == Screen::Replay && self.overlay.is_none() {
            self.replay_tick(dt_ms);
            return;
        }
        if self.screen != Screen::Play || self.overlay.is_some() || !self.is_travelling() {
            self.travel_ms = 0;
            return;
        }
        let step = self.walk_ms();
        self.travel_ms = self.travel_ms.saturating_add(dt_ms);
        while self.travel_ms >= step {
            // Auto-explore picks its next stretch as each one ends.
            if self.travel.is_empty() && !(self.exploring && self.plan_explore()) {
                self.stop_travel();
                break;
            }
            self.travel_ms -= step;
            self.travel_step();
        }
    }

    fn replay_tick(&mut self, dt_ms: u32) {
        let Some(v) = self.viewer.as_mut() else {
            return;
        };
        if v.paused {
            v.acc_ms = 0;
            return;
        }
        let step = REPLAY_SPEEDS[v.speed];
        v.acc_ms = v.acc_ms.saturating_add(dt_ms);
        let mut due = v.acc_ms / step;
        v.acc_ms %= step;
        while due > 0 {
            due -= 1;
            let before = self.viewer.as_ref().map_or(0, |v| v.index);
            self.replay_step();
            if self.viewer.as_ref().is_none_or(|v| v.index == before) {
                break;
            }
        }
    }

    fn stop_travel(&mut self) {
        self.travel.clear();
        self.exploring = false;
    }

    fn travel_step(&mut self) {
        let Some(next) = self.travel.pop() else {
            return;
        };
        let me = self.game.player_pos();
        let Some(dir) = me.dir_to(next) else {
            self.stop_travel();
            return;
        };
        let rss = self.game.player().rss;
        let killer = self.game.oom_killer().is_some();
        self.act(Action::Move(dir));
        // Stop if the step did not land (the ground went, or something moved
        // into the way), if the run ended, or if a threat has appeared.
        let landed = self.game.player_pos() == next;
        let alarm = if self.exploring {
            let why = self.explore_alarm();
            if let Some(why) = &why
                && !self.game.hostile_awake_visible()
                && !self.hunted()
            {
                // Nothing else will have said why the walk stopped.
                self.push_log(Tone::Info, format!("explore: {why}, asleep"));
            }
            why.is_some()
                || self.game.player().rss < rss
                || (!killer && self.game.oom_killer().is_some())
        } else {
            self.in_danger()
        };
        if !landed || self.game.is_over() || alarm {
            self.stop_travel();
        }
    }

    /// Runs in a straight line: as far as the ground goes, up to the first
    /// thing worth stopping for.
    fn run(&mut self, dir: Dir) {
        self.stop_travel();
        let g = &self.game;
        let mut route = Vec::new();
        let mut at = g.player_pos();
        for _ in 0..g.map.w().max(g.map.h()) {
            let next = at.step(dir);
            let open = g.map.passable(next)
                && g.map.tiles[next] != Tile::Plt
                && g.entity_at(next).is_none_or(|e| !g.map.is_visible(e.pos));
            if !open {
                break;
            }
            route.push(next);
            at = next;
            if g.pickup_at(next).is_some() || next == g.map.exit {
                break;
            }
        }
        if route.is_empty() || self.in_danger() {
            // Nowhere to run, or no time to: this is an ordinary step.
            self.act(Action::Move(dir));
            return;
        }
        route.reverse();
        self.travel = route;
        self.travel_ms = self.walk_ms();
    }

    /// Starts auto-explore: walk to the nearest loot or edge of the known
    /// map, again and again, until there is something to decide.
    fn explore(&mut self) {
        self.stop_travel();
        if let Some(why) = self.explore_alarm() {
            // Pressing the key again with only sleepers in view goes on.
            if self.game.hostile_awake_visible() || self.hunted() {
                // Said once, however often the key is pressed.
                let text = format!("explore: not with {why}");
                if self.log.back().is_none_or(|l| l.text != text) {
                    self.push_log(Tone::Warn, text);
                }
                return;
            }
        }
        if self.plan_explore() {
            self.exploring = true;
            self.travel_ms = self.walk_ms();
        }
    }

    fn hunted(&self) -> bool {
        self.game.oom_killer().is_some() && self.game.oom_target().is_some_and(|t| t.is_player())
    }

    /// Why auto-explore should stop here, if it should: the OOM killer is
    /// after you, a hostile is awake in view, or one has just come into view.
    /// Sleepers are reported once each.
    fn explore_alarm(&mut self) -> Option<String> {
        if self.hunted() {
            return Some("the OOM killer after you".to_string());
        }
        let g = &self.game;
        // An awake one is the better reason to give than a new sleeper.
        let mut why: Option<(bool, String)> = None;
        for e in g
            .entities
            .iter()
            .filter(|e| e.is_hostile() && g.map.is_visible(e.pos))
        {
            let new = self.explore_noticed.insert(e.pid);
            if (e.awake || new) && why.as_ref().is_none_or(|(awake, _)| e.awake && !awake) {
                why = Some((
                    e.awake,
                    format!("{}[{}] in view", e.kind.proto().comm, e.pid),
                ));
            }
        }
        why.map(|(_, text)| text)
    }

    /// Chooses auto-explore's next stretch. False, with a line in the log,
    /// when there is nowhere left to go.
    fn plan_explore(&mut self) -> bool {
        let me = self.game.player_pos();
        // Standing on an edge of the known map and still not seeing past it
        // means there is nothing there to see.
        self.explore_done.insert(me);
        let g = &self.game;
        let map = &g.map;
        // Your own forks are not in the way: stepping into one swaps places.
        let taken: BTreeSet<Pos> = g
            .entities
            .iter()
            .filter(|e| !e.is_friend() && map.is_visible(e.pos))
            .map(|e| e.pos)
            .collect();
        // Only over ground that is known, around whatever else is standing
        // on it, and not through jump slots, which lead somewhere else
        // entirely.
        let walk = |p: Pos| {
            p == me
                || (map.is_seen(p)
                    && map.passable(p)
                    && map.tiles[p] != Tile::Plt
                    && !taken.contains(&p))
        };
        let slot_free = g.fds.iter().any(Option::is_none);
        let reach = path::flow_map(map.w(), map.h(), &[me], walk);
        let wanted = |p: Pos| {
            // Only what walking on to it would actually pick up: otherwise it
            // would stay a goal for ever.
            let loot = g.pickup_at(p).is_some_and(|k| match k.loot {
                Loot::Fd(_) => slot_free,
                Loot::Pages(_) => g.class.uses_pages(),
                Loot::ManPage(_) | Loot::Perk(_) => true,
            });
            let edge = !self.explore_done.contains(&p)
                && Dir::ALL[..4]
                    .iter()
                    .any(|d| map.tiles.get(p.step(*d)).is_some() && !map.is_seen(p.step(*d)));
            loot || edge
        };
        let target = map
            .tiles
            .positions()
            .filter(|p| *p != me && reach[*p] != path::UNREACHABLE && wanted(*p))
            .min_by_key(|p| (reach[*p], p.y, p.x));
        let (target, note) = match target {
            Some(p) => (p, None),
            None if me == map.exit => {
                self.push_log(
                    Tone::Info,
                    "explore: nothing left here. > takes the exit".to_string(),
                );
                return false;
            }
            None if map.is_seen(map.exit) && reach[map.exit] != path::UNREACHABLE => (
                map.exit,
                Some("explore: nothing left here, heading for the exit"),
            ),
            None => {
                // Would there be somewhere to go if nobody were standing in
                // the way? Then that, and not missing ground, is the reason.
                let open = |p: Pos| {
                    p == me || (map.is_seen(p) && map.passable(p) && map.tiles[p] != Tile::Plt)
                };
                let past = path::flow_map(map.w(), map.h(), &[me], open);
                let blocked = map.tiles.positions().any(|p| {
                    p != me
                        && reach[p] == path::UNREACHABLE
                        && past[p] != path::UNREACHABLE
                        && (wanted(p) || p == map.exit)
                });
                let text = if map.gate_shut() {
                    "explore: nothing left here. The gate opens when its guardian dies"
                } else if blocked {
                    "explore: something is standing in the only way on"
                } else {
                    "explore: nowhere left to go from here. Map a way across with m"
                };
                self.push_log(Tone::Info, text.to_string());
                return false;
            }
        };
        let Some(mut route) = path::path(map.w(), map.h(), me, target, walk) else {
            return false;
        };
        route.reverse();
        self.travel = route;
        if let Some(note) = note {
            self.push_log(Tone::Info, note.to_string());
        }
        true
    }

    // ---- running the game --------------------------------------------------

    fn start_run(&mut self, daily: bool) {
        let seed = if daily {
            daily_seed(self.today)
        } else {
            let seed = self.next_seed;
            self.next_seed = rng::mix(seed);
            seed
        };
        self.daily = daily;
        // Only the first attempt at a day's seed goes on the record as one.
        self.daily_counts = daily && self.profile.last_daily != Some(self.today);
        self.viewer = None;
        self.game = Game::new(seed, self.profile.class);
        self.reset_run_view();
        self.recorded.clear();
        self.unlocked_now.clear();
        self.set_screen(Screen::Play);

        let comm = self.game.class.comm();
        self.push_log(
            Tone::Kernel,
            format!("Linux version 6.8.0-notsyncing (seed {seed:#018x})"),
        );
        self.push_log(
            Tone::Kernel,
            "watchdog: BUG: soft lockup - CPU#0 stuck for 22s!".into(),
        );
        self.push_log(
            Tone::Info,
            format!("{comm}[{PLAYER_PID}]: {}", self.game.region.intro()),
        );
        if daily {
            let note = if self.daily_counts {
                "daily run: this one counts"
            } else {
                "daily run: practice, today's is already on record"
            };
            self.push_log(Tone::Kernel, note.to_string());
        }
        self.tip(Tip::Start);
        self.discover();
    }

    /// Adds what the run has shown to the codex, and introduces each kind of
    /// process the first time it is ever met.
    fn discover(&mut self) {
        let new = self.profile.discover_kinds(&self.game);
        if self.viewer.is_none() {
            for kind in new.iter().filter(|k| **k != Kind::Child) {
                let man = kind.proto().man;
                let first = man.split_inclusive(". ").next().unwrap_or(man).trim_end();
                self.push_log(Tone::Tip, format!("new: {}. {first}", kind.name()));
            }
        }
        if !new.is_empty() | self.profile.discover(&self.game) {
            self.dirty = true;
        }
    }

    fn reset_run_view(&mut self) {
        self.explore_done.clear();
        self.explore_noticed.clear();
        self.log.clear();
        self.effects.clear();
        self.floaters.clear();
        self.panel = Panel::Dmesg;
        self.log_tick = 0;
        self.log_seq = 0;
    }

    fn set_screen(&mut self, screen: Screen) {
        self.screen = screen;
        self.screen_ms = 0;
        self.overlay = None;
        self.mode = Mode::Normal;
        self.stop_travel();
    }

    /// Performs a player action. Returns whether it took any game time; a
    /// refused action (a wall, a failed syscall) does not.
    pub(crate) fn act(&mut self, action: Action) -> bool {
        if !matches!(self.screen, Screen::Play | Screen::Replay) || self.game.is_over() {
            return false;
        }
        let turns = self.game.stats.turns;
        let events = self.game.step(action);
        let took_time = self.game.stats.turns != turns || self.game.is_over();
        let live = self.viewer.is_none();
        if took_time && live {
            self.recorded.push(action);
        }
        let class = self.game.class;
        let (me, here) = (self.game.player, self.game.player_pos());
        for event in &events {
            self.animate(event);
            self.float_for(event);
            if let Some(cue) = sound::cue_for(event, me, here) {
                self.cue(cue);
            }
            if let Some((level, text)) = event.describe(class) {
                self.push_log(level.into(), text);
            }
            if let Event::Descended { region, .. } = event {
                // A route belongs to the floor it was planned on.
                self.stop_travel();
                self.explore_done.clear();
                self.explore_noticed.clear();
                self.push_log(Tone::Kernel, region.intro().to_string());
            }
            if live {
                self.tip_for(event);
            }
        }
        if live {
            self.tips_for_state();
            self.discover();
            if self.game.is_over() {
                self.finish_run();
            }
        }
        took_time
    }

    fn finish_run(&mut self) {
        let record = RunRecord::of(&self.game, self.today, self.daily_counts);
        self.unlocked_now = self.profile.record(record);
        if !self.unlocked_now.is_empty() {
            self.cue(Cue::centre(Sound::Unlock));
        }
        self.dirty = true;
        let replay = Replay::new(
            self.game.seed,
            self.game.class,
            std::mem::take(&mut self.recorded),
            self.game.state_hash(),
        );
        self.replay_out = serde_json::to_string(&replay).ok();
        self.set_screen(Screen::End);
    }

    fn animate(&mut self, event: &Event) {
        match event {
            Event::Hit { pos, .. } | Event::Died { pos, .. } | Event::Deleted { pos, .. } => {
                self.effect(*pos, EffectKind::Hit, HIT_MS);
            }
            Event::Shot { from, to, .. } | Event::Signalled { from, pos: to, .. } => {
                for cell in line_between(*from, *to) {
                    self.effect(cell, EffectKind::Beam, BEAM_MS);
                }
                self.effect(*to, EffectKind::Hit, HIT_MS);
            }
            Event::OomKill { pos, .. } => self.effect(*pos, EffectKind::Hit, DISSOLVE_MS),
            Event::Lockup { .. } | Event::Caught { .. } => {
                let me = self.game.player_pos();
                self.effect(me, EffectKind::Hit, HIT_MS);
            }
            Event::Teleported { to: pos, .. }
            | Event::Forked { pos, .. }
            | Event::Mapped { pos, .. }
            | Event::MappedAlso { pos }
            | Event::OomInvoked { pos, .. }
            | Event::Traced { pos, .. }
            | Event::Split { pos, .. }
            | Event::Zombified { pos, .. }
            | Event::Respawned { pos, .. }
            | Event::IrqRaised { pos, .. }
            | Event::GateOpened { pos } => self.effect(*pos, EffectKind::Spark, SPARK_MS),
            Event::Piped { from, to }
            | Event::Jumped { from, to }
            | Event::Swapped { a: from, b: to, .. } => {
                self.effect(*from, EffectKind::Spark, SPARK_MS);
                self.effect(*to, EffectKind::Spark, SPARK_MS);
            }
            Event::Locked { cells } => {
                for cell in cells {
                    self.effect(*cell, EffectKind::Spark, SPARK_MS);
                }
            }
            Event::Reclaimed { cells } => {
                for cell in cells {
                    self.effect(*cell, EffectKind::Dissolve, DISSOLVE_MS);
                }
            }
            _ => {}
        }
    }

    fn effect(&mut self, pos: Pos, kind: EffectKind, ttl_ms: u32) {
        self.effects.push(Effect {
            pos,
            ttl_ms,
            life_ms: ttl_ms,
            kind,
        });
    }

    fn floater(&mut self, pos: Pos, text: String, tone: Tone) {
        self.floaters.push(Floater {
            pos,
            text,
            tone,
            ttl_ms: FLOATER_MS,
            life_ms: FLOATER_MS,
        });
    }

    /// Numbers that rise from where memory was lost or gained.
    fn float_for(&mut self, event: &Event) {
        let me = self.game.player_pos();
        match *event {
            Event::Hit {
                target_kind,
                dmg,
                pos,
                ..
            } => {
                let tone = if target_kind == Kind::Player {
                    Tone::Bad
                } else {
                    Tone::Warn
                };
                self.floater(pos, format!("-{dmg}M"), tone);
            }
            Event::Shot {
                target_kind,
                dmg,
                to,
                ..
            } => {
                let tone = if target_kind == Kind::Player {
                    Tone::Bad
                } else {
                    Tone::Warn
                };
                self.floater(to, format!("-{dmg}M"), tone);
            }
            Event::Signalled { dmg, pos, .. } => self.floater(pos, format!("-{dmg}M"), Tone::Warn),
            Event::Lockup { dmg } => self.floater(me, format!("-{dmg}M"), Tone::Bad),
            Event::Caught { .. } => self.floater(me, "caught".to_string(), Tone::Good),
            Event::Picked { pos, pages, .. } => self.floater(pos, format!("+{pages}M"), Tone::Good),
            Event::Zeroed { gained, .. } => self.floater(me, format!("+{gained}M"), Tone::Good),
            Event::Waited { regained, .. } if regained > 0 => {
                self.floater(me, format!("+{regained}M"), Tone::Good);
            }
            Event::Madvised { dropped, .. } => self.floater(me, format!("-{dropped}M"), Tone::Info),
            Event::SwappedOut { amount, .. } => self.floater(me, format!("-{amount}M"), Tone::Info),
            Event::Learned { sys } => self.floater(me, sys.name().to_string(), Tone::Good),
            Event::OomKill { pos, .. } => self.floater(pos, "OOM".to_string(), Tone::Bad),
            _ => {}
        }
    }

    // ---- tips --------------------------------------------------------------

    fn tip(&mut self, tip: Tip) {
        if !self.profile.tips_on || self.viewer.is_some() {
            return;
        }
        if self.profile.tips.insert(tip) {
            self.push_log(Tone::Tip, format!("tip: {}", tip.text()));
            self.dirty = true;
        }
    }

    fn tip_for(&mut self, event: &Event) {
        let tip = match event {
            Event::Woke {
                kind: Kind::Leak, ..
            } => Tip::Leak,
            Event::Woke { .. } => Tip::Hostile,
            Event::Picked { .. } => Tip::Pages,
            Event::Pressure { stage: 1, .. } => Tip::Pressure,
            Event::Pressure { .. } => Tip::Critical,
            Event::Reclaimed { .. } => Tip::Reclaim,
            Event::OomInvoked {
                target_kind: Kind::Player,
                ..
            } => Tip::OomYou,
            Event::OomInvoked { .. } => Tip::OomOther,
            Event::Learned { .. } => Tip::ManPage,
            Event::GotFd { .. } => Tip::Fd,
            Event::GotPerk { .. } => Tip::Perk,
            Event::Denied {
                why: Denial::GateShut,
            } => Tip::Gate,
            Event::Denied {
                why: Denial::Deadlocked,
            } => Tip::Deadlock,
            Event::Denied {
                why: Denial::Atomic,
            } => Tip::NoWait,
            Event::Zombified { .. } => Tip::Zombie,
            Event::ChildDied { .. } => Tip::ChildDied,
            Event::Descended {
                region: Region::Libs,
                ..
            } => Tip::JumpSlot,
            Event::Descended {
                region: Region::Irq,
                ..
            } => Tip::NoWait,
            Event::Descended {
                region: Region::Ring,
                ..
            } => Tip::Watchdog,
            Event::Descended {
                region: Region::Gate,
                ..
            } => Tip::Gate,
            _ => return,
        };
        self.tip(tip);
    }

    fn tips_for_state(&mut self) {
        let p = self.game.player();
        if p.rss * 100 < p.rss_max * 60 && self.game.class.uses_pages() {
            self.tip(Tip::Hurt);
        }
        if self.game.spinning() {
            self.tip(Tip::Spinlock);
        }
        if self.game.cpu <= 1 && self.game.stats.syscalls > 0 {
            self.tip(Tip::Quantum);
        }
    }

    // ---- the log -----------------------------------------------------------

    pub(crate) fn push_log(&mut self, tone: Tone, text: String) {
        let tick = self.game.tick;
        if tick != self.log_tick {
            self.log_tick = tick;
            self.log_seq = 0;
        }
        // Lines within one tick get rising sub-second stamps, like dmesg.
        let frac = (self.log_seq * 37 + 4).min(999);
        self.log_seq += 1;
        self.log.push_back(LogLine {
            stamp: format!("[{tick:>5}.{frac:03}]"),
            text,
            tone,
        });
        while self.log.len() > LOG_CAPACITY {
            self.log.pop_front();
        }
    }

    /// A one-line summary of the run, for pasting somewhere.
    pub fn share_line(&self) -> String {
        let g = &self.game;
        let what = if self.daily {
            format!("daily {}", crate::profile::date_string(self.today))
        } else {
            format!("seed {:#x}", g.seed)
        };
        let ending = match g.state {
            RunState::Won => "escaped".to_string(),
            RunState::Dead { .. } if g.panicked() => "kernel panic".to_string(),
            RunState::Dead { by } => format!("killed by {}", by.name()),
            RunState::Playing => "still running".to_string(),
        };
        format!(
            "notsyncing {what} · {} · depth {}/{} · {} ticks · {ending}",
            g.class.comm(),
            g.depth,
            notsyncing_core::FINAL_DEPTH,
            g.tick
        )
    }

    /// The label of an fd slot as shown to the player.
    pub(crate) fn fd_number(slot: usize) -> usize {
        slot + FD_BASE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_run_between_their_ends() {
        assert!(line_between(Pos::new(0, 0), Pos::new(1, 1)).is_empty());
        assert_eq!(
            line_between(Pos::new(0, 0), Pos::new(4, 0)),
            [Pos::new(1, 0), Pos::new(2, 0), Pos::new(3, 0)]
        );
        assert_eq!(
            line_between(Pos::new(3, 3), Pos::new(0, 0)),
            [Pos::new(2, 2), Pos::new(1, 1)]
        );
        // Any line is a chain of adjacent cells from one end to the other.
        let (a, b) = (Pos::new(2, 9), Pos::new(11, 4));
        let mut prev = a;
        for cell in line_between(a, b).into_iter().chain([b]) {
            assert_eq!(prev.cheb(cell), 1, "{prev:?} -> {cell:?}");
            prev = cell;
        }
    }

    #[test]
    fn the_daily_seed_changes_every_day_and_only_then() {
        assert_eq!(daily_seed(20_000), daily_seed(20_000));
        assert_ne!(daily_seed(20_000), daily_seed(20_001));
    }
}
