//! Application state: which screen is up, the current run, and how input
//! and elapsed time change them. Drawing lives in `render.rs`.

use crate::input::Input;
use notsyncing_core::{Action, Event, Game, Level, PLAYER_PID, Pos, RunState, path, rng};
use ratatui::layout::{Position, Rect};
use std::collections::VecDeque;

const LOG_CAPACITY: usize = 200;
/// Delay between steps when walking to a tapped cell.
const TRAVEL_STEP_MS: u32 = 45;
const FLASH_MS: u32 = 160;
/// Taps are ignored this long after a run ends, so a tap meant for the game
/// does not immediately dismiss the summary.
const END_SCREEN_GUARD_MS: u32 = 600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Play,
    Dead,
    Won,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overlay {
    Help,
    ConfirmQuit,
}

/// The bottom panel shown in the compact layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Dmesg,
    Top,
}

pub(crate) struct LogLine {
    pub stamp: String,
    pub text: String,
    pub level: Level,
}

pub(crate) struct Flash {
    pub pos: Pos,
    pub ttl_ms: u32,
}

/// Where the map was last drawn, for turning a tap into a map cell.
#[derive(Clone, Copy)]
pub(crate) struct MapView {
    pub area: Rect,
    pub origin: Pos,
}

pub struct App {
    pub(crate) game: Game,
    pub(crate) screen: Screen,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) panel: Panel,
    pub(crate) log: VecDeque<LogLine>,
    pub(crate) flashes: Vec<Flash>,
    /// Remaining cells of a tap-to-walk route, next step last.
    travel: Vec<Pos>,
    travel_ms: u32,
    pub(crate) map_view: Option<MapView>,
    pub(crate) tabs_area: Option<Rect>,
    pub(crate) panel_area: Option<Rect>,
    /// Seed the next run will use.
    pub(crate) next_seed: u64,
    screen_ms: u32,
    log_tick: u32,
    log_seq: u32,
    quit: bool,
}

impl App {
    /// `seed` is used for the first run; later runs derive theirs from it.
    pub fn new(seed: u64) -> Self {
        App {
            game: Game::new(seed),
            screen: Screen::Title,
            overlay: None,
            panel: Panel::Dmesg,
            log: VecDeque::new(),
            flashes: Vec::new(),
            travel: Vec::new(),
            travel_ms: 0,
            map_view: None,
            tabs_area: None,
            panel_area: None,
            next_seed: seed,
            screen_ms: 0,
            log_tick: 0,
            log_seq: 0,
            quit: false,
        }
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn overlay(&self) -> Option<Overlay> {
        self.overlay
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    /// True while something on screen is changing without input, so the
    /// frontend should keep redrawing at full frame rate.
    pub fn is_animating(&self) -> bool {
        !self.flashes.is_empty() || !self.travel.is_empty()
    }

    /// True while a tap-to-walk route is still being followed.
    pub fn is_travelling(&self) -> bool {
        !self.travel.is_empty()
    }

    // ---- input -----------------------------------------------------------

    pub fn input(&mut self, input: Input) {
        if input == Input::ForceQuit {
            self.quit = true;
            return;
        }
        if let Some(overlay) = self.overlay.take() {
            if overlay == Overlay::ConfirmQuit && matches!(input, Input::Confirm | Input::Quit) {
                self.set_screen(Screen::Title);
            }
            // Any other input just dismisses the overlay.
            return;
        }
        match self.screen {
            Screen::Title => match input {
                Input::Confirm | Input::Restart | Input::TapCell { .. } => self.start_run(),
                Input::Quit | Input::Cancel => self.quit = true,
                Input::Help => self.overlay = Some(Overlay::Help),
                _ => {}
            },
            Screen::Play => self.play_input(input),
            Screen::Dead | Screen::Won => match input {
                Input::Confirm | Input::Restart => self.start_run(),
                Input::TapCell { .. } if self.screen_ms >= END_SCREEN_GUARD_MS => self.start_run(),
                Input::Quit | Input::Cancel => self.set_screen(Screen::Title),
                _ => {}
            },
        }
    }

    fn play_input(&mut self, input: Input) {
        match input {
            Input::Move(dir) => {
                self.travel.clear();
                self.act(Action::Move(dir));
            }
            Input::Wait => {
                self.travel.clear();
                self.act(Action::Wait);
            }
            Input::Descend => self.act(Action::Descend),
            Input::Confirm => {
                if self.game.on_exit() {
                    self.act(Action::Descend);
                }
            }
            Input::Cancel => self.travel.clear(),
            Input::Quit => self.overlay = Some(Overlay::ConfirmQuit),
            Input::Help => self.overlay = Some(Overlay::Help),
            Input::NextPanel => self.toggle_panel(),
            Input::TapCell { x, y } => self.tap(x, y),
            Input::Restart | Input::ForceQuit | Input::Other => {}
        }
    }

    fn toggle_panel(&mut self) {
        self.panel = match self.panel {
            Panel::Dmesg => Panel::Top,
            Panel::Top => Panel::Dmesg,
        };
    }

    fn tap(&mut self, x: u16, y: u16) {
        let at = Position::new(x, y);
        let on_panel = self.tabs_area.is_some_and(|r| r.contains(at))
            || self.panel_area.is_some_and(|r| r.contains(at));
        if on_panel {
            self.toggle_panel();
            return;
        }
        let Some(view) = self.map_view.filter(|v| v.area.contains(at)) else {
            return;
        };
        let target = Pos::new(
            view.origin.x + i32::from(x - view.area.x),
            view.origin.y + i32::from(y - view.area.y),
        );
        let me = self.game.player_pos();
        self.travel.clear();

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
        let known = |p: Pos| map.is_seen(p) && map.passable(p);
        let Some(mut route) = path::path(map.w(), map.h(), me, target, known) else {
            return;
        };
        if self.game.hostile_visible() {
            // With something hostile in view, move one deliberate step at a time.
            route.truncate(1);
        }
        route.reverse();
        self.travel = route;
        self.travel_ms = TRAVEL_STEP_MS;
    }

    // ---- time ------------------------------------------------------------

    /// Advances animations and tap-to-walk by `dt_ms` of real time.
    pub fn tick(&mut self, dt_ms: u32) {
        self.screen_ms = self.screen_ms.saturating_add(dt_ms);
        for f in &mut self.flashes {
            f.ttl_ms = f.ttl_ms.saturating_sub(dt_ms);
        }
        self.flashes.retain(|f| f.ttl_ms > 0);

        if self.screen != Screen::Play || self.overlay.is_some() || self.travel.is_empty() {
            self.travel_ms = 0;
            return;
        }
        self.travel_ms = self.travel_ms.saturating_add(dt_ms);
        while self.travel_ms >= TRAVEL_STEP_MS && !self.travel.is_empty() {
            self.travel_ms -= TRAVEL_STEP_MS;
            self.travel_step();
        }
    }

    fn travel_step(&mut self) {
        let Some(next) = self.travel.pop() else {
            return;
        };
        let me = self.game.player_pos();
        let Some(dir) = me.dir_to(next) else {
            self.travel.clear();
            return;
        };
        self.act(Action::Move(dir));
        // Stop if the step did not land (something moved into the way), if
        // the run ended, or if anything hostile has come into view.
        if self.game.player_pos() != next || self.game.is_over() || self.game.hostile_visible() {
            self.travel.clear();
        }
    }

    // ---- running the game --------------------------------------------------

    fn start_run(&mut self) {
        let seed = self.next_seed;
        self.next_seed = rng::mix(seed);
        self.game = Game::new(seed);
        self.log.clear();
        self.flashes.clear();
        self.travel.clear();
        self.panel = Panel::Dmesg;
        self.log_tick = 0;
        self.log_seq = 0;
        self.set_screen(Screen::Play);

        self.push_log(
            Level::Kernel,
            format!("Linux version 6.8.0-notsyncing (seed {seed:#018x})"),
        );
        self.push_log(
            Level::Kernel,
            "watchdog: BUG: soft lockup - CPU#0 stuck for 22s!".into(),
        );
        self.push_log(
            Level::Info,
            format!(
                "sh[{PLAYER_PID}]: started in {}; find the exit >",
                self.game.region.name()
            ),
        );
    }

    fn set_screen(&mut self, screen: Screen) {
        self.screen = screen;
        self.screen_ms = 0;
        self.overlay = None;
        self.travel.clear();
    }

    fn act(&mut self, action: Action) {
        if self.screen != Screen::Play {
            return;
        }
        let events = self.game.step(action);
        for event in &events {
            match *event {
                Event::Hit { pos, .. } | Event::Died { pos, .. } => self.flash(pos),
                Event::Teleported { to, .. } => self.flash(to),
                _ => {}
            }
            if let Some((level, text)) = event.describe() {
                self.push_log(level, text);
            }
        }
        match self.game.state {
            RunState::Playing => {}
            RunState::Dead { .. } => self.set_screen(Screen::Dead),
            RunState::Won => self.set_screen(Screen::Won),
        }
    }

    fn flash(&mut self, pos: Pos) {
        self.flashes.push(Flash {
            pos,
            ttl_ms: FLASH_MS,
        });
    }

    fn push_log(&mut self, level: Level, text: String) {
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
            level,
        });
        while self.log.len() > LOG_CAPACITY {
            self.log.pop_front();
        }
    }
}
