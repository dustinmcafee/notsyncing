//! Application state: which screen is up, the current run, and how input
//! and elapsed time change them. Drawing lives in `render.rs`.

use crate::input::Input;
use notsyncing_core::{Action, Event, Game, Level, PLAYER_PID, Pos, RunState, Syscall, path, rng};
use ratatui::layout::{Position, Rect};
use std::collections::VecDeque;

const LOG_CAPACITY: usize = 200;
/// Delay between steps when walking to a tapped cell.
const TRAVEL_STEP_MS: u32 = 45;
const HIT_MS: u32 = 160;
const DISSOLVE_MS: u32 = 420;
const SPARK_MS: u32 = 220;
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

/// What movement keys and taps currently mean.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Normal,
    /// Choosing the cell a syscall applies to.
    Target {
        sys: Syscall,
        cursor: Pos,
    },
}

pub(crate) struct LogLine {
    pub stamp: String,
    pub text: String,
    pub level: Level,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectKind {
    /// Something was hit here.
    Hit,
    /// This cell is being reclaimed.
    Dissolve,
    /// Something appeared here.
    Spark,
}

pub(crate) struct Effect {
    pub pos: Pos,
    pub ttl_ms: u32,
    pub kind: EffectKind,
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
    pub(crate) mode: Mode,
    pub(crate) log: VecDeque<LogLine>,
    pub(crate) effects: Vec<Effect>,
    /// Remaining cells of a tap-to-walk route, next step last.
    travel: Vec<Pos>,
    travel_ms: u32,
    pub(crate) map_view: Option<MapView>,
    /// Tappable regions recorded by the last draw of the compact layout.
    pub(crate) tab_areas: Vec<(Rect, Panel)>,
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
            mode: Mode::Normal,
            log: VecDeque::new(),
            effects: Vec::new(),
            travel: Vec::new(),
            travel_ms: 0,
            map_view: None,
            tab_areas: Vec::new(),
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

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn panel(&self) -> Panel {
        self.panel
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    /// True while something on screen is changing without input, so the
    /// frontend should keep redrawing at full frame rate.
    pub fn is_animating(&self) -> bool {
        !self.effects.is_empty() || !self.travel.is_empty()
    }

    /// True while a tap-to-walk route is still being followed.
    pub fn is_travelling(&self) -> bool {
        !self.travel.is_empty()
    }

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

    /// True when walking on autopilot would be reckless.
    fn in_danger(&self) -> bool {
        let hunted = self.game.oom_killer().is_some()
            && self.game.oom_target().is_some_and(|t| t.is_player());
        hunted || self.game.hostile_visible()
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
            Screen::Play => match self.mode {
                Mode::Normal => self.play_input(input),
                Mode::Target { sys, cursor } => self.target_input(sys, cursor, input),
            },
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
            Input::Descend => {
                self.act(Action::Descend);
            }
            Input::Confirm => {
                if self.game.on_exit() {
                    self.act(Action::Descend);
                }
            }
            Input::Ability(index) => self.ability(index),
            Input::Cancel => self.travel.clear(),
            Input::Quit => self.overlay = Some(Overlay::ConfirmQuit),
            Input::Help => self.overlay = Some(Overlay::Help),
            Input::NextPanel => self.next_panel(),
            Input::TapCell { x, y } => self.tap(x, y),
            Input::Restart | Input::ForceQuit | Input::Other => {}
        }
    }

    fn ability(&mut self, index: u8) {
        let Some(&sys) = Syscall::ALL.get(usize::from(index)) else {
            return;
        };
        self.travel.clear();
        if !sys.targeted() {
            self.act(match sys {
                Syscall::Fork => Action::Fork,
                _ => Action::Madvise,
            });
            return;
        }
        match self.game.targets(sys).first() {
            Some(&cursor) => self.mode = Mode::Target { sys, cursor },
            None => self.push_log(Level::Warn, format!("{}: nothing in range", sys.name())),
        }
    }

    fn target_input(&mut self, sys: Syscall, cursor: Pos, input: Input) {
        match input {
            Input::Move(dir) => {
                let next = cursor.step(dir);
                let in_reach = self.game.player_pos().cheb(next) <= sys.range();
                if in_reach && self.game.map.in_bounds(next) {
                    self.mode = Mode::Target { sys, cursor: next };
                }
            }
            Input::NextPanel => {
                // Cycle through the sensible targets.
                let targets = self.game.targets(sys);
                let at = targets.iter().position(|t| *t == cursor);
                let next = at.map_or(0, |i| (i + 1) % targets.len().max(1));
                if let Some(&cursor) = targets.get(next) {
                    self.mode = Mode::Target { sys, cursor };
                }
            }
            Input::Confirm => self.fire(sys, cursor),
            // Pressing the same key again fires at the suggested target.
            Input::Ability(i) if Syscall::ALL.get(usize::from(i)) == Some(&sys) => {
                self.fire(sys, cursor);
            }
            Input::Ability(i) => {
                self.mode = Mode::Normal;
                self.ability(i);
            }
            Input::TapCell { x, y } => match self.cell_at(x, y) {
                Some(cell) => {
                    self.mode = Mode::Target { sys, cursor: cell };
                    self.fire(sys, cell);
                }
                None => self.mode = Mode::Normal,
            },
            Input::Cancel | Input::Quit => self.mode = Mode::Normal,
            Input::Help => self.overlay = Some(Overlay::Help),
            _ => {}
        }
    }

    fn fire(&mut self, sys: Syscall, cursor: Pos) {
        let action = match sys {
            Syscall::Kill => Action::Kill(cursor),
            Syscall::Mmap => Action::Mmap(cursor),
            Syscall::Fork => Action::Fork,
            Syscall::Madvise => Action::Madvise,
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

    fn tap(&mut self, x: u16, y: u16) {
        let at = Position::new(x, y);
        if let Some(&(_, panel)) = self.tab_areas.iter().find(|(r, _)| r.contains(at)) {
            self.panel = panel;
            return;
        }
        if let Some(area) = self.panel_area.filter(|r| r.contains(at)) {
            if self.panel == Panel::Sys {
                // Each row of the sys panel is one syscall.
                let row = usize::from(y - area.y);
                if row < Syscall::ALL.len() {
                    self.ability(row as u8);
                }
            } else {
                self.next_panel();
            }
            return;
        }
        let Some(target) = self.cell_at(x, y) else {
            return;
        };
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
        if self.in_danger() {
            // With a threat about, move one deliberate step at a time.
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
        for e in &mut self.effects {
            e.ttl_ms = e.ttl_ms.saturating_sub(dt_ms);
        }
        self.effects.retain(|e| e.ttl_ms > 0);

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
        // Stop if the step did not land (the ground went, or something moved
        // into the way), if the run ended, or if a threat has appeared.
        if self.game.player_pos() != next || self.game.is_over() || self.in_danger() {
            self.travel.clear();
        }
    }

    // ---- running the game --------------------------------------------------

    fn start_run(&mut self) {
        let seed = self.next_seed;
        self.next_seed = rng::mix(seed);
        self.game = Game::new(seed);
        self.log.clear();
        self.effects.clear();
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
        self.mode = Mode::Normal;
        self.travel.clear();
    }

    /// Performs a player action. Returns whether it took any game time; a
    /// refused action (a wall, a failed syscall) does not.
    fn act(&mut self, action: Action) -> bool {
        if self.screen != Screen::Play {
            return false;
        }
        let turns = self.game.stats.turns;
        let events = self.game.step(action);
        for event in &events {
            match event {
                Event::Hit { pos, .. } | Event::Signalled { pos, .. } | Event::Died { pos, .. } => {
                    self.effect(*pos, EffectKind::Hit, HIT_MS);
                }
                Event::OomKill { pos, .. } => self.effect(*pos, EffectKind::Hit, DISSOLVE_MS),
                Event::Teleported { to: pos, .. }
                | Event::Forked { pos, .. }
                | Event::Mapped { pos, .. }
                | Event::OomInvoked { pos, .. } => self.effect(*pos, EffectKind::Spark, SPARK_MS),
                Event::Reclaimed { cells } => {
                    for cell in cells {
                        self.effect(*cell, EffectKind::Dissolve, DISSOLVE_MS);
                    }
                }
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
        self.game.stats.turns != turns
    }

    fn effect(&mut self, pos: Pos, kind: EffectKind, ttl_ms: u32) {
        self.effects.push(Effect { pos, ttl_ms, kind });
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
