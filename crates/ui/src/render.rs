//! Drawing. Everything here writes into a ratatui `Buffer`, so the same code
//! serves the terminal, the browser and the Android canvas.

use crate::app::{App, EffectKind, MapView, Mode, Overlay, Panel, Screen};
use crate::input::ABILITY_KEYS;
use crate::theme;
use notsyncing_core::content::CPU_MAX;
use notsyncing_core::{Entity, FINAL_DEPTH, Kind, PLAYER_PID, Pos, RunState, Syscall, Tile};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Widget};

/// Below this the game cannot be drawn usefully.
const MIN_W: u16 = 32;
const MIN_H: u16 = 14;
/// Below either of these the compact (phone) layout is used.
const WIDE_MIN_W: u16 = 72;
const WIDE_MIN_H: u16 = 22;

const SIDEBAR_W: u16 = 31;
const LOG_H: u16 = 7;
const COMPACT_PANEL_H: u16 = 6;
const POPUP_W: u16 = 43;

// Two-row block letters for the title.
const LETTER_N: [&str; 2] = ["█▄ █", "█ ▀█"];
const LETTER_O: [&str; 2] = ["█▀█", "█▄█"];
const LETTER_T: [&str; 2] = ["▀█▀", " █ "];
const LETTER_S: [&str; 2] = ["█▀", "▄█"];
const LETTER_Y: [&str; 2] = ["█▄█", " █ "];
const LETTER_C: [&str; 2] = ["█▀▀", "█▄▄"];
const LETTER_I: [&str; 2] = ["█", "█"];
const LETTER_G: [&str; 2] = ["█▀▀", "█▄█"];
const GAP: [&str; 2] = ["  ", "  "];

fn logo() -> [String; 2] {
    let word = [
        LETTER_N, LETTER_O, LETTER_T, GAP, LETTER_S, LETTER_Y, LETTER_N, LETTER_C, LETTER_I,
        LETTER_N, LETTER_G,
    ];
    [0, 1].map(|row| word.iter().map(|l| l[row]).collect::<Vec<_>>().join(" "))
}

fn put(buf: &mut Buffer, x: u16, y: u16, ch: char, style: Style) {
    if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
        cell.set_char(ch).set_style(style);
    }
}

/// A `width` x `height` rectangle centred in `area`, shrunk to fit.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// Camera origin along one axis: centred on the player, clamped to the map,
/// or centring the whole map when it is smaller than the view.
fn camera(player: i32, view: i32, size: i32) -> i32 {
    if size <= view {
        -(view - size) / 2
    } else {
        (player - view / 2).clamp(0, size - view)
    }
}

/// Greedy word wrap to `width` columns. Words longer than a row are split.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    let mut len = 0;
    for word in text.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        loop {
            let need = if len == 0 {
                word.len()
            } else {
                len + 1 + word.len()
            };
            if need <= width {
                if len > 0 {
                    row.push(' ');
                }
                row.extend(word.iter());
                len = need;
                break;
            }
            if len > 0 {
                rows.push(std::mem::take(&mut row));
                len = 0;
            } else {
                // A single word wider than the row: hard split it.
                let rest = word.split_off(width);
                rows.push(word.iter().collect());
                word = rest;
            }
        }
    }
    rows.push(row);
    rows
}

fn fg(colour: Color) -> Style {
    Style::new().fg(colour).bg(theme::BG)
}

fn kv(key: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" {key:<10}"), theme::dim()),
        Span::styled(value, theme::base()),
    ])
}

/// `Lbl[|||||     ] text`, exactly `width` columns wide.
fn gauge(
    label: &'static str,
    num: i32,
    den: i32,
    text: String,
    colour: Color,
    width: usize,
) -> Line<'static> {
    let bar_w = width.saturating_sub(label.len() + 3 + text.len()).max(1);
    let filled = if den > 0 {
        (num.clamp(0, den) as usize * bar_w)
            .div_ceil(den as usize)
            .min(bar_w)
    } else {
        0
    };
    Line::from(vec![
        Span::styled(label, fg(theme::ACCENT)),
        Span::styled("[", theme::dim()),
        Span::styled("|".repeat(filled), fg(colour)),
        Span::styled(" ".repeat(bar_w - filled), theme::base()),
        Span::styled("] ", theme::dim()),
        Span::styled(text, fg(colour).add_modifier(Modifier::BOLD)),
    ])
}

fn who(e: &Entity) -> String {
    if e.is_player() {
        "you".to_string()
    } else {
        format!("{}[{}]", e.comm(), e.pid)
    }
}

impl App {
    /// Draws the whole UI into a terminal frame.
    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.render(area, frame.buffer_mut());
    }

    /// Draws the whole UI into `area` of `buf`.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer) {
        Clear.render(area, buf);
        buf.set_style(area, theme::base());
        self.map_view = None;
        self.tab_areas.clear();
        self.panel_area = None;

        if area.width < MIN_W || area.height < MIN_H {
            let msg = format!("needs {MIN_W}x{MIN_H}");
            Paragraph::new(msg)
                .style(theme::dim())
                .alignment(Alignment::Center)
                .render(centered(area, area.width, 1), buf);
            return;
        }

        match self.screen {
            Screen::Title => self.render_title(area, buf),
            Screen::Play => self.render_play(area, buf),
            Screen::Dead | Screen::Won => {
                self.render_play(area, buf);
                self.render_end(area, buf);
            }
        }
        match self.overlay {
            Some(Overlay::Help) => self.render_help(area, buf),
            Some(Overlay::ConfirmQuit) => self.render_confirm_quit(area, buf),
            None => {}
        }
    }

    // ---- title -------------------------------------------------------------

    fn render_title(&self, area: Rect, buf: &mut Buffer) {
        let [row1, row2] = logo();
        let key = |k: &'static str| Span::styled(k, fg(theme::ACCENT));
        let lines = vec![
            Line::styled("Kernel panic -", theme::dim()),
            Line::styled(row1, theme::title()),
            Line::styled(row2, theme::title()),
            Line::raw(""),
            Line::raw("You are PID 4242 on a machine going down."),
            Line::raw("Get to the network card. Get off the box."),
            Line::raw(""),
            Line::from(vec![
                key("[Enter]"),
                Span::raw(" exec   "),
                key("[?]"),
                Span::raw(" man   "),
                key("[q]"),
                Span::raw(" exit"),
            ]),
            Line::raw(""),
            Line::styled(format!("seed {:#018x}", self.next_seed), theme::dim()),
        ];
        let h = lines.len() as u16;
        Paragraph::new(lines)
            .style(theme::base())
            .alignment(Alignment::Center)
            .render(centered(area, area.width, h), buf);
    }

    // ---- play --------------------------------------------------------------

    fn render_play(&mut self, area: Rect, buf: &mut Buffer) {
        if area.width >= WIDE_MIN_W && area.height >= WIDE_MIN_H {
            self.render_play_wide(area, buf);
        } else {
            self.render_play_compact(area, buf);
        }
    }

    /// The hint shown while aiming a syscall.
    fn target_hint(&self) -> Option<String> {
        match self.mode {
            Mode::Target { sys, .. } => {
                Some(format!(" {}: aim, Enter fire, Tab next, Esc ", sys.name()))
            }
            Mode::Normal => None,
        }
    }

    /// `f fork 6  x kill 4 ...`, dimmed where a call cannot be made now.
    fn ability_bar(&self) -> Line<'static> {
        let mut spans = vec![Span::styled(" ", theme::border())];
        for (sys, key) in Syscall::ALL.into_iter().zip(ABILITY_KEYS) {
            let usable = self.usable(sys);
            let (key_style, text_style) = if usable {
                (
                    fg(theme::ACCENT).add_modifier(Modifier::BOLD),
                    theme::base(),
                )
            } else {
                (fg(theme::FAINT), fg(theme::FAINT))
            };
            spans.push(Span::styled(key.to_string(), key_style));
            let cost = sys.cost();
            let label = if cost > 0 {
                format!(" {} {cost}  ", sys.name())
            } else {
                format!(" {}  ", sys.name())
            };
            spans.push(Span::styled(label, text_style));
        }
        // Drop the padding after the last entry.
        if let Some(last) = spans.last_mut() {
            last.content = format!("{} ", last.content.trim_end()).into();
        }
        Line::from(spans)
    }

    fn render_play_wide(&mut self, area: Rect, buf: &mut Buffer) {
        let [main, log_area] =
            Layout::vertical([Constraint::Min(8), Constraint::Length(LOG_H)]).areas(area);
        let [map_area, top_area] =
            Layout::horizontal([Constraint::Min(20), Constraint::Length(SIDEBAR_W)]).areas(main);

        let here = self.game.addr(self.game.player_pos());
        let footer = match self.target_hint() {
            Some(hint) => Line::styled(hint, fg(theme::ACCENT).add_modifier(Modifier::BOLD)),
            None => self.ability_bar(),
        };
        let map_block = Block::bordered()
            .border_style(theme::border())
            .title(Span::styled(
                format!(" {} {here:#010x} ", self.game.region.name()),
                theme::title(),
            ))
            .title_bottom(footer);
        let map_inner = map_block.inner(map_area);
        map_block.render(map_area, buf);
        self.draw_map(map_inner, buf);

        let top_block = Block::bordered()
            .border_style(theme::border())
            .title(Span::styled(" top ", theme::title()));
        let top_inner = top_block.inner(top_area);
        top_block.render(top_area, buf);
        Paragraph::new(self.top_lines(top_inner.width, top_inner.height))
            .style(theme::base())
            .render(top_inner, buf);

        let log_block = Block::bordered()
            .border_style(theme::border())
            .title(Span::styled(" dmesg ", theme::title()))
            .title_bottom(Line::styled(" ? help ", theme::dim()).right_aligned());
        let log_inner = log_block.inner(log_area);
        log_block.render(log_area, buf);
        Paragraph::new(self.dmesg_lines(log_inner.width, log_inner.height, true))
            .style(theme::base())
            .render(log_inner, buf);
    }

    fn render_play_compact(&mut self, area: Rect, buf: &mut Buffer) {
        let [status, map_area, tabs, panel] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(6),
            Constraint::Length(1),
            Constraint::Length(COMPACT_PANEL_H),
        ])
        .areas(area);

        let g = &self.game;
        let p = g.player();
        let permille = g.pressure();
        let mut status_spans = vec![
            Span::styled(" sh ", theme::title()),
            Span::styled(
                format!("{}/{}M", p.rss.max(0), p.rss_max),
                fg(theme::gauge(p.rss, p.rss_max)).add_modifier(Modifier::BOLD),
            ),
        ];
        if g.rules.pressure {
            status_spans.push(Span::styled(
                format!(" P{}%", permille / 10),
                fg(theme::pressure(permille)).add_modifier(Modifier::BOLD),
            ));
        }
        status_spans.push(Span::styled(format!(" C{}", g.cpu), fg(theme::ACCENT)));
        if let Some(text) = self.oom_note() {
            status_spans.push(Span::raw(" "));
            status_spans.push(text);
        } else {
            status_spans.push(Span::styled(
                format!(
                    " {} {}/{FINAL_DEPTH} {}",
                    g.region.name(),
                    g.depth,
                    self.uptime()
                ),
                theme::dim(),
            ));
        }
        Paragraph::new(Line::from(status_spans))
            .style(theme::base())
            .render(status, buf);

        self.draw_map(map_area, buf);

        if let Some(hint) = self.target_hint() {
            Paragraph::new(Line::styled(
                hint,
                fg(theme::ACCENT).add_modifier(Modifier::BOLD),
            ))
            .style(theme::base())
            .render(tabs, buf);
        } else {
            let mut x = tabs.x;
            let mut spans = Vec::new();
            for tab in Panel::ALL {
                let label = tab.label();
                let style = if tab == self.panel {
                    Style::new()
                        .fg(theme::BG)
                        .bg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD)
                } else {
                    theme::dim()
                };
                spans.push(Span::styled(label, style));
                let w = (label.len() as u16).min(tabs.right().saturating_sub(x));
                self.tab_areas.push((Rect::new(x, tabs.y, w, 1), tab));
                x += w;
            }
            Paragraph::new(Line::from(spans))
                .style(theme::base())
                .render(tabs, buf);
            let help_w = 7.min(tabs.right().saturating_sub(x));
            Paragraph::new(Line::styled("? help ", theme::dim()).right_aligned())
                .render(Rect::new(tabs.right() - help_w, tabs.y, help_w, 1), buf);
        }

        let lines = match self.panel {
            Panel::Dmesg => self.dmesg_lines(panel.width, panel.height, false),
            Panel::Top => self.top_table(panel.width, panel.height),
            Panel::Sys => self.sys_lines(panel.width),
        };
        Paragraph::new(lines)
            .style(theme::base())
            .render(panel, buf);
        self.panel_area = Some(panel);
    }

    fn draw_map(&mut self, area: Rect, buf: &mut Buffer) {
        let map = &self.game.map;
        let me = self.game.player_pos();
        let origin = Pos::new(
            camera(me.x, i32::from(area.width), map.w()),
            camera(me.y, i32::from(area.height), map.h()),
        );
        let targets = match self.mode {
            Mode::Target { sys, .. } => self.game.targets(sys),
            Mode::Normal => Vec::new(),
        };
        for sy in 0..area.height {
            for sx in 0..area.width {
                let cell = Pos::new(origin.x + i32::from(sx), origin.y + i32::from(sy));
                let (ch, style) = self.map_cell(cell, &targets);
                put(buf, area.x + sx, area.y + sy, ch, style);
            }
        }
        self.map_view = Some(MapView { area, origin });
    }

    fn map_cell(&self, cell: Pos, targets: &[Pos]) -> (char, Style) {
        let g = &self.game;
        let map = &g.map;
        let lit = map.is_visible(cell);
        let (mut ch, mut style) = if !map.is_seen(cell) {
            (' ', theme::base())
        } else {
            match map.tiles[cell] {
                Tile::Wall => (theme::WALL, theme::wall(lit)),
                Tile::Floor => (theme::FLOOR, theme::floor(lit)),
                Tile::Void => (theme::VOID, theme::void(lit)),
                Tile::Exit => (theme::EXIT, theme::exit(lit)),
            }
        };
        if lit && g.pickup_at(cell).is_some() {
            (ch, style) = (theme::PAGES, theme::pages());
        }
        // The OOM killer is drawn wherever it is, seen or not.
        if let Some(e) = g.entity_at(cell).filter(|e| lit || e.is_kernel()) {
            (ch, style) = (e.glyph(), theme::entity(e.kind));
        }
        for effect in self.effects.iter().filter(|e| e.pos == cell) {
            match effect.kind {
                EffectKind::Hit if lit => style = theme::flash(style),
                EffectKind::Spark => style = theme::spark(style),
                EffectKind::Dissolve if map.is_seen(cell) && g.entity_at(cell).is_none() => {
                    (ch, style) = (theme::DISSOLVE, theme::dissolve());
                }
                _ => {}
            }
        }
        if let Mode::Target { cursor, .. } = self.mode {
            if cell == cursor {
                if ch == ' ' {
                    ch = 'X';
                }
                style = theme::cursor(style);
            } else if targets.contains(&cell) {
                style = theme::target(style);
            }
        }
        (ch, style)
    }

    fn uptime(&self) -> String {
        let t = self.game.tick;
        format!("{:02}:{:02}", t / 60, t % 60)
    }

    /// Who the OOM killer is after, or would be. `None` while memory is
    /// plentiful and there is nothing worth saying.
    fn oom_note(&self) -> Option<Span<'static>> {
        let g = &self.game;
        if !g.rules.pressure {
            return None;
        }
        let target = g.oom_target()?;
        let hunting = g.oom_killer().is_some();
        if !hunting && g.pressure() < notsyncing_core::content::KSWAPD_ON {
            return None;
        }
        let text = if hunting {
            format!("K hunting {}", who(target))
        } else {
            format!("oom> {}", who(target))
        };
        let style = match (hunting, target.is_player()) {
            (true, true) => Style::new()
                .fg(Color::Rgb(255, 255, 255))
                .bg(Color::Rgb(190, 30, 60))
                .add_modifier(Modifier::BOLD),
            (true, false) => fg(theme::WARN).add_modifier(Modifier::BOLD),
            (false, true) => fg(theme::BAD),
            (false, false) => theme::dim(),
        };
        Some(Span::styled(text, style))
    }

    /// Processes in view. The OOM killer first, then highest OOM score.
    fn top_rows(&self) -> Vec<&Entity> {
        let mut rows: Vec<&Entity> = self.game.visible_entities().collect();
        rows.sort_by_key(|e| (!e.is_kernel(), std::cmp::Reverse(e.oom_score()), e.pid));
        rows
    }

    /// The summary header plus the process table, as `top` lays it out.
    fn top_lines(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let w = usize::from(width);
        let g = &self.game;
        let p = g.player();
        let awake = g
            .entities
            .iter()
            .filter(|e| e.is_hostile() && e.awake)
            .count();

        let mut lines = vec![
            Line::from(vec![
                Span::styled(format!("up {}", self.uptime()), theme::base()),
                Span::styled(format!("  load {awake}.00"), theme::dim()),
                Span::styled(format!("  d{}/{FINAL_DEPTH}", g.depth), theme::dim()),
            ]),
            gauge(
                "Mem",
                p.rss,
                p.rss_max,
                format!("{}/{}M", p.rss.max(0), p.rss_max),
                theme::gauge(p.rss, p.rss_max),
                w,
            ),
        ];
        if g.rules.pressure {
            let permille = g.pressure();
            lines.push(gauge(
                "Prs",
                permille,
                1000,
                format!("{}%", permille / 10),
                theme::pressure(permille),
                w,
            ));
        }
        lines.push(gauge(
            "CPU",
            g.cpu,
            CPU_MAX,
            format!("{}/{CPU_MAX}", g.cpu),
            theme::ACCENT,
            w,
        ));
        lines.push(match self.oom_note() {
            Some(note) => Line::from(note),
            None => Line::styled(
                format!("Tasks: {} in view", self.top_rows().len()),
                theme::dim(),
            ),
        });
        let used = lines.len() as u16;
        lines.extend(self.top_table(width, height.saturating_sub(used)));
        lines
    }

    fn top_table(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let w = usize::from(width);
        let header = format!(
            " {:>4} {:<8}{:>4} {:>3} {:>4}",
            "PID", "COMM", "RES", "NI", "OOM"
        );
        let mut lines = vec![Line::styled(
            format!("{header:<w$}"),
            Style::new()
                .fg(theme::BG)
                .bg(theme::DIM)
                .add_modifier(Modifier::BOLD),
        )];
        let target = self.game.oom_target().map(|e| e.pid);
        for e in self
            .top_rows()
            .into_iter()
            .take(usize::from(height.saturating_sub(1)))
        {
            let marked = self.game.rules.pressure && target == Some(e.pid);
            let (res, oom) = match e.oom_score() {
                Some(score) => (format!("{}M", e.rss.max(0)), score.to_string()),
                None => ("-".to_string(), "-".to_string()),
            };
            let row = format!(
                "{}{:>4} {:<8}{:>4} {:>3} {:>4}",
                if marked { '\u{25ba}' } else { ' ' },
                e.pid,
                e.comm(),
                res,
                e.nice,
                oom
            );
            let style = if e.kind == Kind::OomKiller {
                fg(theme::BAD).add_modifier(Modifier::BOLD)
            } else {
                theme::entity(e.kind)
            };
            lines.push(Line::styled(row, style));
        }
        lines
    }

    /// One row per syscall, for the compact layout's `sys` panel.
    fn sys_lines(&self, width: u16) -> Vec<Line<'static>> {
        let room = usize::from(width).saturating_sub(16);
        Syscall::ALL
            .into_iter()
            .zip(ABILITY_KEYS)
            .map(|(sys, key)| {
                let usable = self.usable(sys);
                let (key_style, text_style) = if usable {
                    (
                        fg(theme::ACCENT).add_modifier(Modifier::BOLD),
                        theme::base(),
                    )
                } else {
                    (fg(theme::FAINT), fg(theme::FAINT))
                };
                let man: String = sys.brief().chars().take(room).collect();
                Line::from(vec![
                    Span::styled(format!(" {key} "), key_style),
                    Span::styled(format!("{:<8}{:>2}  ", sys.name(), sys.cost()), text_style),
                    Span::styled(
                        man,
                        if usable {
                            theme::dim()
                        } else {
                            fg(theme::FAINT)
                        },
                    ),
                ])
            })
            .collect()
    }

    /// The newest log lines that fit, oldest first. Long lines wrap onto
    /// indented continuation rows. `stamps` adds the dmesg-style timestamp.
    fn dmesg_lines(&self, width: u16, height: u16, stamps: bool) -> Vec<Line<'static>> {
        let width = usize::from(width);
        let height = usize::from(height);
        let mut rows: Vec<Line<'static>> = Vec::new();
        // Walk backwards so that only as many lines as fit are wrapped.
        for l in self.log.iter().rev() {
            if rows.len() >= height {
                break;
            }
            let prefix = if stamps {
                format!("{} ", l.stamp)
            } else {
                String::new()
            };
            let indent = prefix.chars().count().max(1);
            let chunks = wrap(&l.text, width.saturating_sub(indent).max(8));
            for (i, chunk) in chunks.into_iter().enumerate().rev() {
                let lead = if i == 0 {
                    Span::styled(format!("{prefix:<indent$}"), theme::dim())
                } else {
                    Span::raw(" ".repeat(indent))
                };
                rows.push(Line::from(vec![
                    lead,
                    Span::styled(chunk, theme::level(l.level)),
                ]));
            }
        }
        rows.truncate(height);
        rows.reverse();
        rows
    }

    // ---- end of run --------------------------------------------------------

    fn render_end(&self, area: Rect, buf: &mut Buffer) {
        let g = &self.game;
        let (title, colour, mut lines) = match g.state {
            RunState::Dead {
                by: Kind::OomKiller,
            } => (
                " Kernel panic - not syncing ",
                theme::BAD,
                vec![
                    Line::styled(
                        format!(" Out of memory: Killed process {PLAYER_PID} (sh)"),
                        fg(theme::BAD),
                    ),
                    Line::styled(" you held the most memory on the floor", theme::dim()),
                ],
            ),
            RunState::Dead { by } => (
                " Kernel panic - not syncing ",
                theme::BAD,
                vec![
                    Line::styled(
                        format!(" sh[{PLAYER_PID}]: segfault at 0, terminated"),
                        fg(theme::BAD),
                    ),
                    Line::styled(
                        format!(" killed by {} in {}", by.comm(), g.region.name()),
                        theme::dim(),
                    ),
                ],
            ),
            _ => (
                " sendto(): transmitted ",
                theme::GOOD,
                vec![
                    Line::styled(
                        format!(" Process {PLAYER_PID} (sh) left the machine."),
                        fg(theme::GOOD),
                    ),
                    Line::styled(" The box went down without you.", theme::dim()),
                ],
            ),
        };
        lines.extend([
            Line::raw(""),
            kv("uptime", format!("{} ticks", g.tick)),
            kv(
                "depth",
                format!("{} of {FINAL_DEPTH} ({})", g.depth, g.region.name()),
            ),
            kv("reaped", format!("{} processes", g.stats.kills)),
            kv(
                "oom kills",
                format!("{} took your place", g.stats.oom_kills),
            ),
            kv("reclaimed", format!("{} cells", g.stats.reclaimed)),
            kv("peak rss", format!("{}M", g.stats.peak_rss)),
            kv("seed", format!("{:#018x}", g.seed)),
            Line::raw(""),
            Line::styled(
                format!(" ---[ end trace {:016x} ]---", g.state_hash()),
                theme::dim(),
            ),
            Line::raw(""),
            Line::from(vec![
                Span::styled(" [Enter]", fg(theme::ACCENT)),
                Span::raw(" respawn   "),
                Span::styled("[q]", fg(theme::ACCENT)),
                Span::raw(" title"),
            ]),
        ]);
        self.popup(area, buf, title, colour, lines, POPUP_W);
    }

    // ---- overlays ----------------------------------------------------------

    fn render_help(&self, area: Rect, buf: &mut Buffer) {
        let row = |k: &'static str, v: &'static str| {
            Line::from(vec![
                Span::styled(format!(" {k:<6}"), fg(theme::ACCENT)),
                Span::styled(v, theme::base()),
            ])
        };
        let lines = vec![
            row("MOVE", "h j k l y u b n, arrows, numpad"),
            row("WAIT", ". or space"),
            row("EXIT", "> or Enter while standing on >"),
            row("TAP", "walk to a cell, or hit a foe"),
            row("CALLS", "f fork  x kill  m mmap  d madvise"),
            row("OTHER", "Tab panel, q quit"),
            Line::raw(""),
            Line::raw(" RES is your health and your OOM score."),
            Line::raw(" When memory runs out, the OOM killer K"),
            Line::raw(" takes the biggest process on the floor."),
            Line::raw(" Be smaller than something, or shed (d)."),
            Line::raw(""),
            Line::raw(" Ground you have not seen lately gets"),
            Line::raw(" reclaimed. Map it back with m."),
            Line::raw(""),
            Line::styled(" press any key", theme::dim()),
        ];
        self.popup(area, buf, " man notsyncing ", theme::ACCENT, lines, POPUP_W);
    }

    fn render_confirm_quit(&self, area: Rect, buf: &mut Buffer) {
        let lines = vec![
            Line::raw(" Abandon this run?"),
            Line::raw(""),
            Line::from(vec![
                Span::styled(" [Enter]", fg(theme::ACCENT)),
                Span::raw(" yes   "),
                Span::styled("[Esc]", fg(theme::ACCENT)),
                Span::raw(" keep playing"),
            ]),
        ];
        self.popup(area, buf, " exit ", theme::WARN, lines, 36);
    }

    fn popup(
        &self,
        area: Rect,
        buf: &mut Buffer,
        title: &'static str,
        colour: Color,
        lines: Vec<Line<'static>>,
        width: u16,
    ) {
        let rect = centered(area, width, lines.len() as u16 + 2);
        Clear.render(rect, buf);
        let block = Block::bordered()
            .border_style(fg(colour))
            .style(theme::base())
            .title(Span::styled(title, fg(colour).add_modifier(Modifier::BOLD)));
        let inner = block.inner(rect);
        block.render(rect, buf);
        Paragraph::new(lines)
            .style(theme::base())
            .render(inner, buf);
    }
}

/// The buffer's characters as plain text, one line per row, with trailing
/// spaces removed. For tests and the terminal frontend's `--dump` mode.
pub fn buffer_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.top()..area.bottom() {
        let mut line = String::new();
        for x in area.left()..area.right() {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn wrap_breaks_on_spaces_and_splits_long_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("one two three", 100), ["one two three"]);
        assert_eq!(wrap("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert_eq!(wrap("", 5), [""]);
        for width in 1..20 {
            let rows = wrap("you clobber leak[4251] (-6M) and then some", width);
            assert!(
                rows.iter().all(|r| r.chars().count() <= width),
                "{width}: {rows:?}"
            );
            let joined: String = rows.concat().split_whitespace().collect();
            assert_eq!(joined, "youclobberleak[4251](-6M)andthensome");
        }
    }
}
