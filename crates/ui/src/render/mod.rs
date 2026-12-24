//! Drawing. Everything here writes into a ratatui `Buffer`, so the same code
//! serves the terminal, the browser and the Android canvas.

mod menus;
mod play;

use crate::app::{App, Overlay, Screen};
use crate::input::Input;
use crate::theme::Theme;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Widget};

/// Below this the game cannot be drawn usefully.
pub(crate) const MIN_W: u16 = 32;
pub(crate) const MIN_H: u16 = 14;
/// Below either of these the compact (phone) layout is used.
pub(crate) const WIDE_MIN_W: u16 = 72;
pub(crate) const WIDE_MIN_H: u16 = 22;
pub(crate) const POPUP_W: u16 = 45;

pub(crate) fn is_wide(area: Rect) -> bool {
    area.width >= WIDE_MIN_W && area.height >= WIDE_MIN_H
}

pub(crate) fn put(buf: &mut Buffer, x: u16, y: u16, ch: char, style: Style) {
    if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
        cell.set_char(ch).set_style(style);
    }
}

/// A `width` x `height` rectangle centred in `area`, shrunk to fit.
pub(crate) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// Greedy word wrap to `width` columns. Words longer than a row are split.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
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

/// Wrapped text as styled lines, each with a one-space margin.
pub(crate) fn paragraph(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    wrap(text, width.saturating_sub(2))
        .into_iter()
        .map(|row| Line::styled(format!(" {row}"), style))
        .collect()
}

pub(crate) fn kv(t: &Theme, key: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" {key:<10}"), t.dim()),
        Span::styled(value, t.base()),
    ])
}

/// `Lbl[|||||     ] text`, exactly `width` columns wide.
pub(crate) fn gauge(
    t: &Theme,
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
        Span::styled(label, t.accent()),
        Span::styled("[", t.dim()),
        Span::styled("|".repeat(filled), t.fg(colour)),
        Span::styled(" ".repeat(bar_w - filled), t.base()),
        Span::styled("] ", t.dim()),
        Span::styled(text, t.fg(colour).add_modifier(Modifier::BOLD)),
    ])
}

/// `[key] label` spans for a row of buttons.
pub(crate) fn button(t: &Theme, key: &'static str, label: &'static str) -> [Span<'static>; 2] {
    [
        Span::styled(format!(" [{key}]"), t.key()),
        Span::styled(format!(" {label} "), t.base()),
    ]
}

impl App {
    /// Draws the whole UI into a terminal frame.
    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.render(area, frame.buffer_mut());
    }

    /// Draws the whole UI into `area` of `buf`.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        Clear.render(area, buf);
        buf.set_style(area, t.base());
        self.map_view = None;
        self.hits.clear();

        if area.width < MIN_W || area.height < MIN_H {
            let msg = format!("needs {MIN_W}x{MIN_H}");
            Paragraph::new(msg)
                .style(t.dim())
                .alignment(Alignment::Center)
                .render(centered(area, area.width, 1), buf);
            return;
        }

        match self.screen {
            Screen::Title => self.render_title(area, buf),
            Screen::Classes => self.render_classes(area, buf),
            Screen::Codex => self.render_codex(area, buf),
            Screen::History => self.render_history(area, buf),
            Screen::Settings => self.render_settings(area, buf),
            Screen::Play | Screen::Replay => self.render_play(area, buf),
            Screen::End => {
                self.render_play(area, buf);
                self.render_end(area, buf);
            }
        }
        match self.overlay {
            Some(Overlay::Help) => self.render_help(area, buf),
            Some(Overlay::Sheet) => self.render_sheet(area, buf),
            Some(Overlay::ConfirmQuit) => self.render_confirm(area, buf, "Abandon this run?"),
            Some(Overlay::ConfirmExit) => {
                self.render_confirm(area, buf, "Abandon this run and quit?");
            }
            Some(Overlay::Pause) => self.render_pause(area, buf),
            None => {}
        }
    }

    /// Records that a tap inside `rect` should act as `input`.
    pub(crate) fn hit(&mut self, rect: Rect, input: Input) {
        if rect.width > 0 && rect.height > 0 {
            self.hits.push((rect, input));
        }
    }

    /// A bordered box of lines in the middle of the screen. Returns the area
    /// inside the border.
    pub(crate) fn popup(
        &self,
        area: Rect,
        buf: &mut Buffer,
        title: &str,
        colour: Color,
        lines: Vec<Line<'static>>,
        width: u16,
    ) -> Rect {
        let t = &self.theme;
        let rect = centered(area, width, lines.len() as u16 + 2);
        Clear.render(rect, buf);
        let block = Block::bordered()
            .border_style(t.fg(colour))
            .style(t.base())
            .title(Span::styled(
                title.to_string(),
                t.fg(colour).add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(rect);
        block.render(rect, buf);
        Paragraph::new(lines).style(t.base()).render(inner, buf);
        inner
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
