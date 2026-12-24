//! Everything that is not the play screen: title, class select, codex,
//! history, settings, the end of a run, and the overlays.

use super::{POPUP_W, button, centered, is_wide, kv, paragraph};
use crate::app::{App, CODEX_TABS, SETTINGS_ITEMS, SettingsItem, TITLE_ITEMS, TitleItem};
use crate::input::Input;
use crate::profile::{Profile, WALK_SPEEDS, date_string};
use notsyncing_core::content::FD_SLOTS;
use notsyncing_core::{
    Class, Ending, FINAL_DEPTH, FdItem, Kind, PLAYER_PID, Perk, Region, RunState, Syscall,
};
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget};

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

/// One entry of the codex: its name, and its text if it has been met.
struct Entry {
    name: String,
    glyph: Option<char>,
    text: Option<&'static str>,
}

impl App {
    // ---- title -------------------------------------------------------------

    pub(super) fn render_title(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let [row1, row2] = logo();
        let header = vec![
            Line::styled("Kernel panic -", t.dim()),
            Line::styled(row1, t.title()),
            Line::styled(row2, t.title()),
            Line::raw(""),
            Line::raw("You are PID 4242 on a machine going down."),
            Line::raw("Get to the network card. Get off the box."),
        ];
        let p = &self.profile;
        let describe = |item: TitleItem| -> String {
            match item {
                TitleItem::Run => format!("start a run as {}", p.class.comm()),
                TitleItem::Daily => {
                    if p.last_daily == Some(self.today) {
                        format!("{} (done, practice only)", date_string(self.today))
                    } else {
                        format!("{}: one seed, one try", date_string(self.today))
                    }
                }
                TitleItem::Class => format!(
                    "{}  ({} of {} unlocked)",
                    p.class.comm(),
                    p.unlocked.len(),
                    Class::ALL.len()
                ),
                TitleItem::Codex => {
                    format!("{} of {} entries", p.codex_found(), Profile::codex_total())
                }
                TitleItem::History => {
                    if p.runs == 0 {
                        "no runs yet".to_string()
                    } else {
                        format!(
                            "{} runs, {} escaped, best depth {}",
                            p.runs, p.wins, p.best_depth
                        )
                    }
                }
                TitleItem::Settings => format!("theme: {}", p.theme.name()),
                TitleItem::Quit => String::new(),
            }
        };
        let label = |item: TitleItem| match item {
            TitleItem::Run => "exec",
            TitleItem::Daily => "daily",
            TitleItem::Class => "class",
            TitleItem::Codex => "man",
            TitleItem::History => "history",
            TitleItem::Settings => "settings",
            TitleItem::Quit => "exit",
        };

        let menu_w = area.width.min(58);
        let total_h = header.len() as u16 + 1 + TITLE_ITEMS.len() as u16 + 2;
        let block = centered(area, area.width, total_h);
        Paragraph::new(header.clone())
            .style(t.base())
            .alignment(Alignment::Center)
            .render(
                Rect::new(block.x, block.y, block.width, header.len() as u16),
                buf,
            );

        let menu_x = area.x + (area.width - menu_w) / 2;
        let menu_y = block.y + header.len() as u16 + 1;
        let rows: Vec<(&str, String)> = TITLE_ITEMS
            .into_iter()
            .map(|i| (label(i), describe(i)))
            .collect();
        for (i, (name, about)) in rows.into_iter().enumerate() {
            let y = menu_y + i as u16;
            if y >= area.bottom() {
                break;
            }
            let row = Rect::new(menu_x, y, menu_w, 1);
            let selected = i == self.menu;
            let text: String = about
                .chars()
                .take(usize::from(menu_w).saturating_sub(13))
                .collect();
            let line = Line::from(vec![
                Span::styled(if selected { " > " } else { "   " }, t.key()),
                Span::styled(
                    format!("{name:<9}"),
                    if selected { t.selected() } else { t.base() },
                ),
                Span::styled(format!(" {text}"), t.dim()),
            ]);
            Paragraph::new(line).style(t.base()).render(row, buf);
            self.hit(row, Input::Pick(i as u16));
        }
        let foot = menu_y + TITLE_ITEMS.len() as u16 + 1;
        if foot < area.bottom() {
            Paragraph::new(Line::styled(
                format!("next seed {:#018x}    ? help", self.next_seed),
                t.faint(),
            ))
            .alignment(Alignment::Center)
            .render(Rect::new(area.x, foot, area.width, 1), buf);
        }
    }

    // ---- shared frame for the full-screen menus --------------------------------

    /// Draws a titled frame with a hint line, and returns the area inside.
    fn menu_frame(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        title: &str,
        hint: &'static str,
    ) -> Rect {
        let t = self.theme;
        let block = Block::bordered()
            .border_style(t.border())
            .title(Span::styled(format!(" {title} "), t.title()))
            .title_bottom(Line::styled(format!(" {hint} "), t.dim()).right_aligned());
        let inner = block.inner(area);
        block.render(area, buf);
        // Tapping the hint goes back.
        self.hit(
            Rect::new(area.x, area.bottom() - 1, area.width, 1),
            Input::Cancel,
        );
        inner
    }

    // ---- class select ------------------------------------------------------

    pub(super) fn render_classes(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let inner = self.menu_frame(area, buf, "choose a class", "Enter choose  Esc back");
        let list_h = Class::ALL.len() as u16;
        for (i, class) in Class::ALL.into_iter().enumerate() {
            let y = inner.y + i as u16;
            if y >= inner.bottom() {
                break;
            }
            let row = Rect::new(inner.x, y, inner.width, 1);
            let spec = class.spec();
            let unlocked = self.profile.unlocked.contains(&class);
            let selected = i == self.class_cursor;
            let current = class == self.profile.class;
            let name_style = match (selected, unlocked) {
                (true, _) => t.selected(),
                (false, true) => t.base(),
                (false, false) => t.faint(),
            };
            let note = if !unlocked {
                "locked".to_string()
            } else if current {
                "current".to_string()
            } else {
                format!("{}M  atk {}-{}", spec.rss, spec.atk.0, spec.atk.1)
            };
            let line = Line::from(vec![
                Span::styled(if selected { " > " } else { "   " }, t.key()),
                Span::styled(format!("{:<9}", spec.comm), name_style),
                Span::styled(
                    format!(" {note}"),
                    if unlocked { t.dim() } else { t.faint() },
                ),
            ]);
            Paragraph::new(line).style(t.base()).render(row, buf);
            self.hit(row, Input::Pick(i as u16));
        }

        let class = Class::ALL[self.class_cursor];
        let spec = class.spec();
        let unlocked = self.profile.unlocked.contains(&class);
        let w = usize::from(inner.width);
        let mut lines = vec![Line::raw("")];
        lines.extend(paragraph(spec.blurb, w, t.base()));
        lines.push(Line::raw(""));
        lines.extend(paragraph(spec.passive, w, t.fg(t.teal)));
        lines.push(Line::raw(""));
        lines.push(kv(&t, "memory", format!("{}M", spec.rss)));
        lines.push(kv(&t, "attack", format!("{}-{}", spec.atk.0, spec.atk.1)));
        lines.push(kv(&t, "nice", spec.nice.to_string()));
        let kit: Vec<&str> = spec.kit.iter().map(|s| s.name()).collect();
        lines.push(kv(&t, "knows", kit.join(" ")));
        lines.push(Line::raw(""));
        let unlock_style = if unlocked { t.dim() } else { t.fg(t.warn) };
        let prefix = if unlocked {
            "Unlocked. "
        } else {
            "To unlock: "
        };
        lines.extend(paragraph(
            &format!("{prefix}{}", spec.unlock),
            w,
            unlock_style,
        ));
        let detail = Rect::new(
            inner.x,
            inner.y + list_h,
            inner.width,
            inner.height.saturating_sub(list_h),
        );
        Paragraph::new(lines).style(t.base()).render(detail, buf);
    }

    // ---- codex -------------------------------------------------------------

    fn codex_entries(&self) -> Vec<Entry> {
        let p = &self.profile;
        let entry = |name: &str, glyph: Option<char>, text: &'static str, found: bool| Entry {
            name: if found {
                name.to_string()
            } else {
                "???".to_string()
            },
            glyph: glyph.filter(|_| found),
            text: found.then_some(text),
        };
        match self.codex_tab {
            0 => Kind::CODEX
                .into_iter()
                .map(|k| {
                    entry(
                        k.name(),
                        Some(k.glyph()),
                        k.proto().man,
                        p.kinds.contains(&k),
                    )
                })
                .collect(),
            1 => Syscall::ALL
                .into_iter()
                .map(|s| entry(s.name(), Some(s.key()), s.man(), p.syscalls.contains(&s)))
                .collect(),
            2 => FdItem::ALL
                .into_iter()
                .map(|f| entry(f.name(), None, f.man(), p.items.contains(&f)))
                .collect(),
            3 => Perk::ALL
                .into_iter()
                .map(|k| entry(k.name(), None, k.man(), p.perks.contains(&k)))
                .collect(),
            _ => Region::ALL
                .into_iter()
                .map(|r| entry(r.title(), None, r.man(), p.regions.contains(&r)))
                .collect(),
        }
    }

    pub(super) fn render_codex(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let title = format!(
            "man: {} of {}",
            self.profile.codex_found(),
            Profile::codex_total()
        );
        let inner = self.menu_frame(area, buf, &title, "h l section  j k entry  Esc back");

        // Section tabs.
        let mut x = inner.x;
        let mut spans = Vec::new();
        for (i, name) in CODEX_TABS.into_iter().enumerate() {
            let label = format!(" {name} ");
            let w = (label.len() as u16).min(inner.right().saturating_sub(x));
            spans.push(Span::styled(
                label,
                if i == self.codex_tab {
                    t.selected()
                } else {
                    t.dim()
                },
            ));
            self.hit(Rect::new(x, inner.y, w, 1), Input::Tab(i as u8));
            x += w;
        }
        Paragraph::new(Line::from(spans))
            .style(t.base())
            .render(Rect::new(inner.x, inner.y, inner.width, 1), buf);

        let body = Rect::new(
            inner.x,
            inner.y + 2,
            inner.width,
            inner.height.saturating_sub(2),
        );
        let entries = self.codex_entries();
        let (list, detail) = if is_wide(area) {
            let [l, d] =
                Layout::horizontal([Constraint::Length(24), Constraint::Min(20)]).areas(body);
            (l, d)
        } else {
            let list_h = (entries.len() as u16).min(body.height / 2).max(3);
            let [l, d] =
                Layout::vertical([Constraint::Length(list_h), Constraint::Min(3)]).areas(body);
            (l, d)
        };

        // Keep the selected row in view.
        let visible = usize::from(list.height).max(1);
        let first = self.codex_row.saturating_sub(visible - 1);
        for (i, e) in entries.iter().enumerate().skip(first).take(visible) {
            let row = Rect::new(list.x, list.y + (i - first) as u16, list.width, 1);
            let selected = i == self.codex_row;
            let style = match (selected, e.text.is_some()) {
                (true, _) => t.selected(),
                (false, true) => t.base(),
                (false, false) => t.faint(),
            };
            let glyph = e.glyph.map_or(' ', |g| g);
            let name: String = e
                .name
                .chars()
                .take(usize::from(list.width).saturating_sub(5))
                .collect();
            let line = Line::from(vec![
                Span::styled(format!(" {glyph} "), t.key()),
                Span::styled(format!("{name} "), style),
            ]);
            Paragraph::new(line).style(t.base()).render(row, buf);
            self.hit(row, Input::Pick(i as u16));
        }

        let w = usize::from(detail.width);
        let mut lines = Vec::new();
        if let Some(e) = entries.get(self.codex_row) {
            lines.push(Line::styled(
                format!(" {}", e.name.to_uppercase()),
                t.title(),
            ));
            lines.push(Line::raw(""));
            match e.text {
                Some(text) => lines.extend(paragraph(text, w, t.base())),
                None => lines.extend(paragraph(
                    "Not met yet. It is out there somewhere.",
                    w,
                    t.faint(),
                )),
            }
        }
        Paragraph::new(lines).style(t.base()).render(detail, buf);
    }

    // ---- history -----------------------------------------------------------

    pub(super) fn render_history(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let p = &self.profile;
        let title = format!("history: {} runs, {} escaped", p.runs, p.wins);
        let inner = self.menu_frame(area, buf, &title, "j k scroll  Esc back");
        let p = &self.profile;
        let w = usize::from(inner.width);
        let header = format!(
            " {:<10} {:<8}{:>4}{:>7}  {}",
            "date", "class", "d", "ticks", "ending"
        );
        let mut lines = vec![Line::styled(format!("{header:<w$}"), t.header())];
        if p.history.is_empty() {
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                " Nothing yet. Every run that ends is listed here.",
                t.dim(),
            ));
        }
        let rows = usize::from(inner.height.saturating_sub(1));
        for run in p.history.iter().rev().skip(self.history_scroll).take(rows) {
            let (ending, style) = match run.ending {
                Ending::Won => ("escaped".to_string(), t.fg(t.good)),
                Ending::Killed(Kind::OomKiller) => ("out of memory".to_string(), t.fg(t.bad)),
                Ending::Killed(kind) => (format!("killed by {}", kind.name()), t.base()),
                Ending::Unfinished => ("abandoned".to_string(), t.dim()),
            };
            let row = format!(
                " {:<10} {:<8}{:>4}{:>7}  {}{}",
                date_string(run.day),
                run.class.comm(),
                run.depth,
                run.ticks,
                ending,
                if run.daily { " (daily)" } else { "" }
            );
            lines.push(Line::styled(row.chars().take(w).collect::<String>(), style));
        }
        Paragraph::new(lines).style(t.base()).render(inner, buf);
    }

    // ---- settings ----------------------------------------------------------

    pub(super) fn render_settings(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let inner = self.menu_frame(area, buf, "settings", "Enter change  Esc back");
        let p = &self.profile;
        let value = |item: SettingsItem| -> (&'static str, String) {
            match item {
                SettingsItem::Theme => ("theme", p.theme.name().to_string()),
                SettingsItem::Walk => {
                    let name = WALK_SPEEDS
                        .iter()
                        .find(|(ms, _)| *ms == p.walk_ms)
                        .map_or("normal", |(_, n)| n);
                    ("walk speed", name.to_string())
                }
                SettingsItem::Tips => ("tips", if p.tips_on { "on" } else { "off" }.to_string()),
                SettingsItem::ResetTips => ("show tips again", format!("{} seen", p.tips.len())),
                SettingsItem::Back => ("back", String::new()),
            }
        };
        let rows: Vec<(&str, String)> = SETTINGS_ITEMS.into_iter().map(value).collect();
        for (i, (label, v)) in rows.into_iter().enumerate() {
            let y = inner.y + 1 + i as u16;
            if y >= inner.bottom() {
                break;
            }
            let row = Rect::new(inner.x, y, inner.width, 1);
            let selected = i == self.settings_row;
            let line = Line::from(vec![
                Span::styled(if selected { " > " } else { "   " }, t.key()),
                Span::styled(
                    format!("{label:<16}"),
                    if selected { t.selected() } else { t.base() },
                ),
                Span::styled(format!(" {v}"), t.fg(t.teal)),
            ]);
            Paragraph::new(line).style(t.base()).render(row, buf);
            self.hit(row, Input::Pick(i as u16));
        }
        // A sample of the theme, so that changing it shows at once.
        let y = inner.y + SETTINGS_ITEMS.len() as u16 + 3;
        if y + 1 < inner.bottom() {
            let sample = Line::from(vec![
                Span::styled("  @", t.entity(Kind::Player, false)),
                Span::styled(" o", t.entity(Kind::Orphan, false)),
                Span::styled(" L", t.entity(Kind::Leak, false)),
                Span::styled(" *", t.entity(Kind::WildPointer, false)),
                Span::styled(" D", t.entity(Kind::Daemon, false)),
                Span::styled(" K ", t.entity(Kind::OomKiller, false)),
                Span::styled(" ####", t.wall(true)),
                Span::styled(" \u{b7}\u{b7}\u{b7}\u{b7}", t.floor(true)),
                Span::styled(" \u{2591}\u{2591}\u{2591}", t.void(true)),
                Span::styled("  good", t.fg(t.good)),
                Span::styled(" warn", t.fg(t.warn)),
                Span::styled(" bad", t.fg(t.bad)),
            ]);
            Paragraph::new(sample)
                .style(t.base())
                .render(Rect::new(inner.x, y, inner.width, 1), buf);
        }
    }

    // ---- end of run --------------------------------------------------------

    pub(super) fn render_end(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let g = &self.game;
        let comm = g.class.comm();
        let (title, colour, mut lines) = match g.state {
            RunState::Dead {
                by: Kind::OomKiller,
            } => (
                " Kernel panic - not syncing ",
                t.bad,
                vec![
                    Line::styled(
                        format!(" Out of memory: Killed process {PLAYER_PID} ({comm})"),
                        t.fg(t.bad),
                    ),
                    Line::styled(" you held the most memory on the floor", t.dim()),
                ],
            ),
            RunState::Dead { by } => (
                " Kernel panic - not syncing ",
                t.bad,
                vec![
                    Line::styled(
                        format!(" {comm}[{PLAYER_PID}]: segfault at 0, terminated"),
                        t.fg(t.bad),
                    ),
                    Line::styled(
                        format!(" killed by {} in the {}", by.name(), g.region.title()),
                        t.dim(),
                    ),
                ],
            ),
            _ => (
                " sendto(): transmitted ",
                t.good,
                vec![
                    Line::styled(
                        format!(" Process {PLAYER_PID} ({comm}) left the machine."),
                        t.fg(t.good),
                    ),
                    Line::styled(" The box went down without you.", t.dim()),
                ],
            ),
        };
        lines.extend([
            Line::raw(""),
            kv(&t, "uptime", format!("{} ticks", g.tick)),
            kv(
                &t,
                "depth",
                format!("{} of {FINAL_DEPTH} ({})", g.depth, g.region.name()),
            ),
            kv(
                &t,
                "reaped",
                format!("{} processes, {} bosses", g.stats.kills, g.stats.bosses),
            ),
            kv(
                &t,
                "oom kills",
                format!("{} took your place", g.stats.oom_kills),
            ),
            kv(&t, "reclaimed", format!("{} cells", g.stats.reclaimed)),
            kv(&t, "peak rss", format!("{}M", g.stats.peak_rss)),
        ]);
        for class in &self.unlocked_now {
            lines.push(Line::styled(
                format!(" unlocked: {} ", class.comm()),
                t.fg(t.good).add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::raw(""));
        lines.extend(paragraph(
            &self.share_line(),
            usize::from(POPUP_W) - 2,
            t.dim(),
        ));
        lines.push(Line::styled(
            format!(" ---[ end trace {:016x} ]---", g.state_hash()),
            t.faint(),
        ));
        lines.push(Line::raw(""));
        let buttons_at = lines.len() as u16;
        let mut buttons = Vec::new();
        buttons.extend(button(&t, "Enter", "respawn"));
        buttons.extend(button(&t, "q", "title"));
        lines.push(Line::from(buttons));
        let inner = self.popup(area, buf, title, colour, lines, POPUP_W);
        let y = inner.y + buttons_at;
        if y < inner.bottom() {
            self.hit(Rect::new(inner.x, y, 17, 1), Input::Confirm);
            self.hit(
                Rect::new(inner.x + 17, y, inner.width.saturating_sub(17), 1),
                Input::Cancel,
            );
        }
    }

    // ---- overlays ----------------------------------------------------------

    pub(super) fn render_help(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let row = |k: &'static str, v: &'static str| {
            Line::from(vec![
                Span::styled(format!(" {k:<6}"), t.accent()),
                Span::styled(v, t.base()),
            ])
        };
        let lines = vec![
            row("MOVE", "h j k l y u b n, arrows, Home End PgUp"),
            row("WAIT", ". or space"),
            row("EXIT", "> or Enter while standing on >"),
            row("TAP", "walk to a cell, or hit what is next"),
            row("CALLS", "the letter beside each call in sys"),
            row("FILES", "3 4 5 use a file descriptor"),
            row("OTHER", "c status, Tab panel, q quit"),
            Line::raw(""),
            Line::raw(" RES is your health and your OOM score."),
            Line::raw(" When memory runs out, the OOM killer K"),
            Line::raw(" takes the biggest process on the floor."),
            Line::raw(" Be smaller than something, or shed (d)."),
            Line::raw(""),
            Line::raw(" Ground you have not seen lately gets"),
            Line::raw(" reclaimed. Map it back with m."),
            Line::raw(""),
            Line::styled(" press any key", t.dim()),
        ];
        self.popup(area, buf, " man notsyncing ", t.accent, lines, POPUP_W);
    }

    pub(super) fn render_sheet(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let g = &self.game;
        let p = g.player();
        let spec = g.class.spec();
        let w = usize::from(POPUP_W) - 2;
        let oom = g.oom_score(p).map_or("-".to_string(), |s| s.to_string());
        let mut lines = vec![
            kv(
                &t,
                "Name:",
                format!(
                    "{}   depth {}/{FINAL_DEPTH} {}",
                    spec.comm,
                    g.depth,
                    g.region.name()
                ),
            ),
            kv(
                &t,
                "VmRSS:",
                format!("{}/{}M   oom_score {oom}", p.rss.max(0), p.rss_max),
            ),
            kv(
                &t,
                "Nice:",
                format!(
                    "{}   attack {}-{}",
                    p.nice,
                    g.attack_of(p).0,
                    g.attack_of(p).1
                ),
            ),
            kv(
                &t,
                "Threads:",
                format!(
                    "{} of {} forks",
                    g.children().count() + g.dead_children.len(),
                    g.max_children()
                ),
            ),
        ];
        lines.extend(paragraph(spec.passive, w, t.fg(t.teal)));
        let tags = self.status_tags();
        if !tags.is_empty() {
            let mut spans = vec![Span::styled(" now:", t.dim())];
            for (text, style) in tags {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(text, style));
            }
            lines.push(Line::from(spans));
        }
        lines.push(Line::raw(""));
        for slot in 0..FD_SLOTS {
            let n = App::fd_number(slot);
            lines.push(match g.fds[slot] {
                Some(item) => Line::from(vec![
                    Span::styled(format!(" fd {n} "), t.key()),
                    Span::styled(format!("{:<13}", item.name()), t.fg(t.warn)),
                    Span::styled(item.brief(), t.dim()),
                ]),
                None => Line::styled(format!(" fd {n} -"), t.faint()),
            });
        }
        lines.push(Line::raw(""));
        if g.perks.is_empty() {
            lines.push(Line::styled(" LD_PRELOAD=", t.faint()));
        }
        for perk in &g.perks {
            lines.push(Line::from(vec![
                Span::styled(format!(" {:<15}", perk.name()), t.fg(t.violet)),
                Span::styled(perk.brief(), t.dim()),
            ]));
        }
        lines.push(Line::raw(""));
        lines.push(kv(
            &t,
            "this run",
            format!(
                "{} reaped, {} turns, {} syscalls",
                g.stats.kills, g.stats.turns, g.stats.syscalls
            ),
        ));
        lines.push(Line::styled(" press any key", t.dim()));
        self.popup(
            area,
            buf,
            &format!(" /proc/{PLAYER_PID}/status "),
            t.accent,
            lines,
            POPUP_W,
        );
    }

    pub(super) fn render_confirm_quit(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let mut buttons = Vec::new();
        buttons.extend(button(&t, "Enter", "yes"));
        buttons.extend(button(&t, "Esc", "keep playing"));
        let lines = vec![
            Line::raw(" Abandon this run?"),
            Line::raw(""),
            Line::from(buttons),
        ];
        let inner = self.popup(area, buf, " exit ", t.warn, lines, 36);
        let y = inner.y + 2;
        if y < inner.bottom() {
            self.hit(Rect::new(inner.x, y, 13, 1), Input::Confirm);
            self.hit(
                Rect::new(inner.x + 13, y, inner.width.saturating_sub(13), 1),
                Input::Cancel,
            );
        }
    }
}
