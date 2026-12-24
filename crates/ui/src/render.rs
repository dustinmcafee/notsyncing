//! Drawing. Everything here writes into a ratatui `Buffer`, so the same code
//! serves the terminal, the browser and the Android canvas.

use crate::app::{App, MapView, Overlay, Panel, Screen};
use crate::theme;
use notsyncing_core::{Entity, FINAL_DEPTH, PLAYER_PID, Pos, RunState, Tile};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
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

fn kv(key: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" {key:<10}"), theme::dim()),
        Span::styled(value, theme::base()),
    ])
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
        self.tabs_area = None;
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
        let key = |k: &'static str| Span::styled(k, Style::new().fg(theme::ACCENT).bg(theme::BG));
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

    fn render_play_wide(&mut self, area: Rect, buf: &mut Buffer) {
        let [main, log_area] =
            Layout::vertical([Constraint::Min(8), Constraint::Length(LOG_H)]).areas(area);
        let [map_area, top_area] =
            Layout::horizontal([Constraint::Min(20), Constraint::Length(SIDEBAR_W)]).areas(main);

        let here = self.game.addr(self.game.player_pos());
        let map_block = Block::bordered()
            .border_style(theme::border())
            .title(Span::styled(
                format!(" {} {here:#010x} ", self.game.region.name()),
                theme::title(),
            ))
            .title_bottom(
                Line::styled(
                    format!(" depth {}/{FINAL_DEPTH} ", self.game.depth),
                    theme::dim(),
                )
                .right_aligned(),
            );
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

        let p = self.game.player();
        let status_line = Line::from(vec![
            Span::styled(" sh ", theme::title()),
            Span::styled(
                format!("{}/{}M", p.rss.max(0), p.rss_max),
                Style::new()
                    .fg(theme::gauge(p.rss, p.rss_max))
                    .bg(theme::BG)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "  {} {}/{FINAL_DEPTH}  up {}",
                    self.game.region.name(),
                    self.game.depth,
                    self.uptime()
                ),
                theme::dim(),
            ),
        ]);
        Paragraph::new(status_line)
            .style(theme::base())
            .render(status, buf);

        self.draw_map(map_area, buf);

        let tab = |label: &'static str, active: bool| {
            let style = if active {
                Style::new()
                    .fg(theme::BG)
                    .bg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                theme::dim()
            };
            Span::styled(label, style)
        };
        let tab_line = Line::from(vec![
            tab(" dmesg ", self.panel == Panel::Dmesg),
            tab(" top ", self.panel == Panel::Top),
        ]);
        Paragraph::new(tab_line)
            .style(theme::base())
            .render(tabs, buf);
        Paragraph::new(Line::styled("? help ", theme::dim()).right_aligned()).render(
            Rect::new(
                tabs.x + tabs.width.saturating_sub(8),
                tabs.y,
                tabs.width.min(8),
                1,
            ),
            buf,
        );

        let lines = match self.panel {
            Panel::Dmesg => self.dmesg_lines(panel.width, panel.height, false),
            Panel::Top => self.top_table(panel.width, panel.height),
        };
        Paragraph::new(lines)
            .style(theme::base())
            .render(panel, buf);
        self.tabs_area = Some(tabs);
        self.panel_area = Some(panel);
    }

    fn draw_map(&mut self, area: Rect, buf: &mut Buffer) {
        let map = &self.game.map;
        let me = self.game.player_pos();
        let origin = Pos::new(
            camera(me.x, i32::from(area.width), map.w()),
            camera(me.y, i32::from(area.height), map.h()),
        );
        for sy in 0..area.height {
            for sx in 0..area.width {
                let cell = Pos::new(origin.x + i32::from(sx), origin.y + i32::from(sy));
                let (ch, style) = self.map_cell(cell);
                put(buf, area.x + sx, area.y + sy, ch, style);
            }
        }
        self.map_view = Some(MapView { area, origin });
    }

    fn map_cell(&self, cell: Pos) -> (char, Style) {
        let map = &self.game.map;
        if !map.is_seen(cell) {
            return (' ', theme::base());
        }
        let lit = map.is_visible(cell);
        let (mut ch, mut style) = match map.tiles[cell] {
            Tile::Wall => (theme::WALL, theme::wall(lit)),
            Tile::Floor => (theme::FLOOR, theme::floor(lit)),
            Tile::Void => (theme::VOID, theme::base()),
            Tile::Exit => (theme::EXIT, theme::exit(lit)),
        };
        if lit {
            if self.game.pickup_at(cell).is_some() {
                (ch, style) = (theme::PAGES, theme::pages());
            }
            if let Some(e) = self.game.entity_at(cell) {
                (ch, style) = (e.glyph(), theme::entity(e.kind));
            }
            if self.flashes.iter().any(|f| f.pos == cell) {
                style = theme::flash(style);
            }
        }
        (ch, style)
    }

    fn uptime(&self) -> String {
        let t = self.game.tick;
        format!("{:02}:{:02}", t / 60, t % 60)
    }

    /// Visible processes, highest OOM score first.
    fn top_rows(&self) -> Vec<&Entity> {
        let mut rows: Vec<&Entity> = self.game.visible_entities().collect();
        rows.sort_by_key(|e| (std::cmp::Reverse(e.oom_score()), e.pid));
        rows
    }

    /// The summary header plus the process table, as `top` lays it out.
    fn top_lines(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let w = usize::from(width);
        let p = self.game.player();
        let awake = self
            .game
            .entities
            .iter()
            .filter(|e| !e.is_player() && e.awake)
            .count();

        let mem = format!(" {}/{}M", p.rss.max(0), p.rss_max);
        let bar_w = w.saturating_sub(5 + mem.len()).max(1);
        let filled = if p.rss_max > 0 {
            (p.rss.max(0) as usize * bar_w)
                .div_ceil(p.rss_max as usize)
                .min(bar_w)
        } else {
            0
        };
        let gauge = Style::new()
            .fg(theme::gauge(p.rss, p.rss_max))
            .bg(theme::BG);

        let mut lines = vec![
            Line::from(vec![
                Span::styled(format!("up {}", self.uptime()), theme::base()),
                Span::styled(format!("  load {awake}.00"), theme::dim()),
            ]),
            Line::from(vec![
                Span::styled("Mem", Style::new().fg(theme::ACCENT).bg(theme::BG)),
                Span::styled("[", theme::dim()),
                Span::styled("|".repeat(filled), gauge),
                Span::styled(" ".repeat(bar_w - filled), theme::base()),
                Span::styled("]", theme::dim()),
                Span::styled(mem, gauge.add_modifier(Modifier::BOLD)),
            ]),
            Line::styled(
                format!("Tasks: {} in view", self.top_rows().len()),
                theme::dim(),
            ),
        ];
        lines.extend(self.top_table(width, height.saturating_sub(3)));
        lines
    }

    fn top_table(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let w = usize::from(width);
        let header = format!(
            "{:>5} {:<8}{:>4} {:>3} {:>4}",
            "PID", "COMM", "RES", "NI", "OOM"
        );
        let mut lines = vec![Line::styled(
            format!("{header:<w$}"),
            Style::new()
                .fg(theme::BG)
                .bg(theme::DIM)
                .add_modifier(Modifier::BOLD),
        )];
        for e in self
            .top_rows()
            .into_iter()
            .take(usize::from(height.saturating_sub(1)))
        {
            let row = format!(
                "{:>5} {:<8}{:>4} {:>3} {:>4}",
                e.pid,
                e.comm(),
                format!("{}M", e.rss.max(0)),
                e.nice,
                e.oom_score()
            );
            lines.push(Line::styled(row, theme::entity(e.kind)));
        }
        lines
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
            RunState::Dead { by } => (
                " Kernel panic - not syncing ",
                theme::BAD,
                vec![
                    Line::styled(
                        format!(" Out of memory: Killed process {PLAYER_PID} (sh)"),
                        Style::new().fg(theme::BAD).bg(theme::BG),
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
                        Style::new().fg(theme::GOOD).bg(theme::BG),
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
            kv("peak rss", format!("{}M", g.stats.peak_rss)),
            kv("seed", format!("{:#018x}", g.seed)),
            Line::raw(""),
            Line::styled(
                format!(" ---[ end trace {:016x} ]---", g.state_hash()),
                theme::dim(),
            ),
            Line::raw(""),
            Line::from(vec![
                Span::styled(" [Enter]", Style::new().fg(theme::ACCENT).bg(theme::BG)),
                Span::raw(" respawn   "),
                Span::styled("[q]", Style::new().fg(theme::ACCENT).bg(theme::BG)),
                Span::raw(" title"),
            ]),
        ]);
        self.popup(area, buf, title, colour, lines, 43);
    }

    // ---- overlays ----------------------------------------------------------

    fn render_help(&self, area: Rect, buf: &mut Buffer) {
        let row = |k: &'static str, v: &'static str| {
            Line::from(vec![
                Span::styled(
                    format!(" {k:<7}"),
                    Style::new().fg(theme::ACCENT).bg(theme::BG),
                ),
                Span::styled(v, theme::base()),
            ])
        };
        let lines = vec![
            row("MOVE", "h j k l y u b n, arrows, numpad"),
            row("WAIT", ". or space"),
            row("EXIT", "> or Enter while standing on >"),
            row("TAP", "walk to a cell, or hit a foe"),
            row("PANEL", "Tab (small screens)"),
            row("QUIT", "q"),
            Line::raw(""),
            Line::raw(" Your memory (RES) is your health."),
            Line::raw(" Walk over + to map free pages."),
            Line::raw(" Reach > on every floor."),
            Line::raw(""),
            Line::styled(" press any key", theme::dim()),
        ];
        self.popup(area, buf, " man notsyncing ", theme::ACCENT, lines, 43);
    }

    fn render_confirm_quit(&self, area: Rect, buf: &mut Buffer) {
        let lines = vec![
            Line::raw(" Abandon this run?"),
            Line::raw(""),
            Line::from(vec![
                Span::styled(" [Enter]", Style::new().fg(theme::ACCENT).bg(theme::BG)),
                Span::raw(" yes   "),
                Span::styled("[Esc]", Style::new().fg(theme::ACCENT).bg(theme::BG)),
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
        colour: ratatui::style::Color,
        lines: Vec<Line<'static>>,
        width: u16,
    ) {
        let rect = centered(area, width, lines.len() as u16 + 2);
        Clear.render(rect, buf);
        let block = Block::bordered()
            .border_style(Style::new().fg(colour).bg(theme::BG))
            .style(theme::base())
            .title(Span::styled(
                title,
                Style::new()
                    .fg(colour)
                    .bg(theme::BG)
                    .add_modifier(Modifier::BOLD),
            ));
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
