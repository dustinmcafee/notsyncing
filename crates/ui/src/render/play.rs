//! The play screen: map, `top`, `dmesg` and the syscall panel.

use super::{gauge, is_wide, put};
use crate::app::{Aim, App, EffectKind, MapView, Mode, Panel, REPLAY_SPEEDS, Screen};
use crate::input::Input;
use crate::theme;
use notsyncing_core::content::{CPU_MAX, FD_SLOTS, KSWAPD_ON};
use notsyncing_core::{Entity, FINAL_DEPTH, Pos, Tile};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget};

const SIDEBAR_W: u16 = 31;
const COMPACT_PANEL_H: u16 = 6;
/// Width of one entry in the syscall grid: key, name, cost.
const SYS_ENTRY_W: u16 = 14;

/// Camera origin along one axis: centred on the player, clamped to the map,
/// or centring the whole map when it is smaller than the view.
fn camera(player: i32, view: i32, size: i32) -> i32 {
    if size <= view {
        -(view - size) / 2
    } else {
        (player - view / 2).clamp(0, size - view)
    }
}

impl App {
    pub(super) fn render_play(&mut self, area: Rect, buf: &mut Buffer) {
        if is_wide(area) {
            self.render_play_wide(area, buf);
        } else {
            self.render_play_compact(area, buf);
        }
    }

    /// Rows the syscall grid needs: two calls to a row, plus one for fds.
    fn sys_rows(&self) -> u16 {
        self.game.learned.len().div_ceil(2) as u16 + 1
    }

    /// The line under the map: what is being aimed, the replay controls, or
    /// whatever is currently affecting the player.
    fn footer(&self) -> Line<'static> {
        let t = &self.theme;
        if let Mode::Target { aim, .. } = self.mode {
            return Line::styled(
                format!(" {}: aim, Enter fire, Tab next, Esc ", self.aim_name(aim)),
                t.key(),
            );
        }
        if let (Screen::Replay, Some(v)) = (self.screen, self.viewer.as_ref()) {
            let state = if v.index >= v.replay.actions.len() {
                "END"
            } else if v.paused {
                "PAUSED"
            } else {
                "REPLAY"
            };
            return Line::from(vec![
                Span::styled(format!(" {state} "), t.selected()),
                Span::styled(
                    format!(
                        " {}/{}  {}ms  space pause, l step, k j speed, q exit ",
                        v.index,
                        v.replay.actions.len(),
                        REPLAY_SPEEDS[v.speed]
                    ),
                    t.dim(),
                ),
            ]);
        }
        let tags = self.status_tags();
        if tags.is_empty() {
            return Line::styled(" c status  ? help ", t.dim());
        }
        let mut spans = vec![Span::styled(" ", t.border())];
        for (text, style) in tags {
            spans.push(Span::styled(text, style));
            spans.push(Span::styled(" ", t.border()));
        }
        Line::from(spans)
    }

    /// Short labels for everything currently affecting the player.
    pub(super) fn status_tags(&self) -> Vec<(String, Style)> {
        let t = &self.theme;
        let g = &self.game;
        let mut tags = Vec::new();
        if g.deadlocked() {
            tags.push(("DEADLOCK".to_string(), t.alarm()));
        }
        if g.spinning() {
            tags.push((
                "SPINNING".to_string(),
                t.fg(t.bad).add_modifier(Modifier::BOLD),
            ));
        }
        if g.slow > 0 {
            tags.push((format!("reniced {}t", g.slow), t.fg(t.bad)));
        }
        if g.boost > 0 {
            tags.push((format!("nice {}t", g.boost), t.fg(t.good)));
        }
        if g.handlers > 0 {
            tags.push((format!("handlers {}", g.handlers), t.fg(t.good)));
        }
        if g.sigkill > 0 {
            tags.push((format!("kill -9 x{}", g.sigkill), t.fg(t.warn)));
        }
        if g.swapped > 0 {
            tags.push((format!("swap {}M", g.swapped), t.fg(t.teal)));
        }
        if !g.dead_children.is_empty() {
            tags.push((format!("defunct {}", g.dead_children.len()), t.fg(t.warn)));
        }
        if g.still > 0
            && g.boss()
                .is_some_and(|b| b.awake && b.kind == notsyncing_core::Kind::Watchdog)
        {
            tags.push((format!("still {}", g.still), t.fg(t.bad)));
        }
        tags
    }

    fn render_play_wide(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let bottom_h = (self.sys_rows() + 2).clamp(7, 10);
        let [main, bottom] =
            Layout::vertical([Constraint::Min(8), Constraint::Length(bottom_h)]).areas(area);
        let [map_area, top_area] =
            Layout::horizontal([Constraint::Min(20), Constraint::Length(SIDEBAR_W)]).areas(main);
        let [log_area, sys_area] =
            Layout::horizontal([Constraint::Min(20), Constraint::Length(SIDEBAR_W)]).areas(bottom);

        let here = self.game.addr(self.game.player_pos());
        let map_block = Block::bordered()
            .border_style(t.border())
            .title(Span::styled(
                format!(" {} {here:#010x} ", self.game.region.name()),
                t.title(),
            ))
            .title_bottom(self.footer());
        let map_inner = map_block.inner(map_area);
        map_block.render(map_area, buf);
        self.draw_map(map_inner, buf);

        let top_block = Block::bordered()
            .border_style(t.border())
            .title(Span::styled(" top ", t.title()));
        let top_inner = top_block.inner(top_area);
        top_block.render(top_area, buf);
        Paragraph::new(self.top_lines(top_inner.width, top_inner.height))
            .style(t.base())
            .render(top_inner, buf);
        self.hit(
            Rect::new(top_inner.x, top_inner.y, top_inner.width, 4),
            Input::Sheet,
        );

        let log_block = Block::bordered()
            .border_style(t.border())
            .title(Span::styled(" dmesg ", t.title()));
        let log_inner = log_block.inner(log_area);
        log_block.render(log_area, buf);
        let stamps = log_inner.width >= 60;
        Paragraph::new(self.dmesg_lines(log_inner.width, log_inner.height, stamps))
            .style(t.base())
            .render(log_inner, buf);
        self.hit(
            Rect::new(map_area.x, map_area.bottom() - 1, map_area.width, 1),
            Input::Help,
        );

        let sys_block = Block::bordered()
            .border_style(t.border())
            .title(Span::styled(" sys ", t.title()));
        let sys_inner = sys_block.inner(sys_area);
        sys_block.render(sys_area, buf);
        self.draw_sys(sys_inner, buf);
    }

    fn render_play_compact(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let panel_h = match self.panel {
            Panel::Sys => self.sys_rows().max(COMPACT_PANEL_H).min(area.height / 2),
            _ => COMPACT_PANEL_H,
        };
        let [status, map_area, tabs, panel] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(1),
            Constraint::Length(panel_h),
        ])
        .areas(area);

        let g = &self.game;
        let p = g.player();
        let permille = g.pressure();
        let mut spans = vec![
            Span::styled(format!(" {} ", g.class.comm()), t.title()),
            Span::styled(
                format!("{}/{}M", p.rss.max(0), p.rss_max),
                t.fg(t.gauge(p.rss, p.rss_max)).add_modifier(Modifier::BOLD),
            ),
        ];
        if g.rules.pressure {
            spans.push(Span::styled(
                format!(" P{}%", permille / 10),
                t.fg(t.pressure(permille)).add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::styled(format!(" C{}", g.cpu), t.accent()));
        if let Some(note) = self.oom_note() {
            spans.push(Span::raw(" "));
            spans.push(note);
        } else {
            let tags = self.status_tags();
            if tags.is_empty() {
                spans.push(Span::styled(
                    format!(
                        " {} {}/{FINAL_DEPTH} {}",
                        g.region.name(),
                        g.depth,
                        self.uptime()
                    ),
                    t.dim(),
                ));
            }
            for (text, style) in tags {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(text, style));
            }
        }
        Paragraph::new(Line::from(spans))
            .style(t.base())
            .render(status, buf);
        self.hit(status, Input::Sheet);

        self.draw_map(map_area, buf);

        if matches!(self.mode, Mode::Target { .. }) || self.screen == Screen::Replay {
            Paragraph::new(self.footer())
                .style(t.base())
                .render(tabs, buf);
        } else {
            let mut x = tabs.x;
            let mut spans = Vec::new();
            for (i, tab) in Panel::ALL.into_iter().enumerate() {
                let label = tab.label();
                let style = if tab == self.panel {
                    t.selected()
                } else {
                    t.dim()
                };
                spans.push(Span::styled(label, style));
                let w = (label.len() as u16).min(tabs.right().saturating_sub(x));
                self.hit(Rect::new(x, tabs.y, w, 1), Input::Tab(i as u8));
                x += w;
            }
            Paragraph::new(Line::from(spans))
                .style(t.base())
                .render(tabs, buf);
            let help_w = 7.min(tabs.right().saturating_sub(x));
            let help = Rect::new(tabs.right() - help_w, tabs.y, help_w, 1);
            Paragraph::new(Line::styled("? help ", t.dim()).right_aligned()).render(help, buf);
            self.hit(help, Input::Help);
        }

        match self.panel {
            Panel::Dmesg => {
                Paragraph::new(self.dmesg_lines(panel.width, panel.height, false))
                    .style(t.base())
                    .render(panel, buf);
                self.hit(panel, Input::NextPanel);
            }
            Panel::Top => {
                Paragraph::new(self.top_table(panel.width, panel.height))
                    .style(t.base())
                    .render(panel, buf);
                self.hit(panel, Input::NextPanel);
            }
            Panel::Sys => self.draw_sys(panel, buf),
        }
    }

    /// The syscalls the player knows, two to a row, then the fd table. Every
    /// entry is tappable.
    fn draw_sys(&mut self, area: Rect, buf: &mut Buffer) {
        let t = self.theme;
        let col_w = (area.width / 2).max(SYS_ENTRY_W).min(area.width);
        let learned = self.game.learned.clone();
        for (i, sys) in learned.into_iter().enumerate() {
            let (col, row) = ((i % 2) as u16, (i / 2) as u16);
            if row >= area.height.saturating_sub(1) {
                break;
            }
            let rect = Rect::new(
                area.x + col * col_w,
                area.y + row,
                col_w.min(area.width - col * col_w),
                1,
            );
            let usable = self.usable(sys);
            let aiming = self.mode
                == (Mode::Target {
                    aim: Aim::Sys(sys),
                    cursor: self.cursor(),
                });
            let (key_style, text_style) = if aiming {
                (t.selected(), t.selected())
            } else if usable {
                (t.key(), t.base())
            } else {
                (t.faint(), t.faint())
            };
            let cost = self.game.cost_of(sys, None);
            let line = Line::from(vec![
                Span::styled(format!(" {}", sys.key()), key_style),
                Span::styled(format!(" {:<9}{:>2}", sys.name(), cost), text_style),
            ]);
            Paragraph::new(line).render(rect, buf);
            self.hit(rect, Input::Sys(sys));
        }

        // The fd table on the last row.
        let y = area.bottom().saturating_sub(1);
        let slot_w = (area.width / FD_SLOTS as u16).max(1);
        for slot in 0..FD_SLOTS {
            let rect = Rect::new(area.x + slot as u16 * slot_w, y, slot_w, 1);
            let n = App::fd_number(slot);
            let line = match self.game.fds[slot] {
                Some(item) => {
                    let usable = !item.passive();
                    Line::from(vec![
                        Span::styled(format!(" {n}"), if usable { t.key() } else { t.dim() }),
                        Span::styled(format!(" {}", item.short()), t.fg(t.warn)),
                    ])
                }
                None => Line::styled(format!(" {n} -"), t.faint()),
            };
            Paragraph::new(line).render(rect, buf);
            self.hit(rect, Input::Fd(slot as u8));
        }
    }

    fn cursor(&self) -> Pos {
        match self.mode {
            Mode::Target { cursor, .. } => cursor,
            Mode::Normal => self.game.player_pos(),
        }
    }

    fn draw_map(&mut self, area: Rect, buf: &mut Buffer) {
        let map = &self.game.map;
        let me = self.game.player_pos();
        let origin = Pos::new(
            camera(me.x, i32::from(area.width), map.w()),
            camera(me.y, i32::from(area.height), map.h()),
        );
        let targets = match self.mode {
            Mode::Target { aim, .. } => self.aim_targets(aim),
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
        let t = &self.theme;
        let g = &self.game;
        let map = &g.map;
        let lit = map.is_visible(cell);
        let seen = map.is_seen(cell);
        let (mut ch, mut style) = if !seen {
            (' ', t.base())
        } else {
            match map.tiles[cell] {
                Tile::Wall => (theme::WALL, t.wall(lit)),
                Tile::Floor if map.is_locked(cell) => (theme::LOCKED_FLOOR, t.locked(lit)),
                Tile::Floor => (theme::FLOOR, t.floor(lit)),
                Tile::Void => (theme::VOID, t.void(lit)),
                Tile::Exit => (theme::EXIT, t.exit(lit)),
                Tile::Gate => (theme::GATE, t.gate(lit)),
                Tile::Plt => (theme::PLT, t.plt(lit)),
            }
        };
        if lit && let Some(pickup) = g.pickup_at(cell) {
            (ch, style) = (theme::loot_glyph(pickup.loot), t.loot(pickup.loot));
        }
        // The OOM killer is drawn wherever it is, seen or not.
        if let Some(e) = g.entity_at(cell).filter(|e| lit || e.is_kernel()) {
            (ch, style) = (e.glyph(), t.entity(e.kind, e.puppet > 0));
        }
        for effect in self.effects.iter().filter(|e| e.pos == cell) {
            match effect.kind {
                EffectKind::Hit if lit => style = t.flash(style),
                EffectKind::Spark => style = t.spark(style),
                EffectKind::Beam if lit && g.entity_at(cell).is_none() => {
                    (ch, style) = (theme::BEAM, t.beam());
                }
                EffectKind::Dissolve if seen && g.entity_at(cell).is_none() => {
                    (ch, style) = (theme::DISSOLVE, t.dissolve());
                }
                _ => {}
            }
        }
        if let Mode::Target { cursor, .. } = self.mode {
            if cell == cursor {
                if ch == ' ' {
                    ch = 'X';
                }
                style = t.cursor(style);
            } else if targets.contains(&cell) {
                style = t.target(style);
            }
        }
        (ch, style)
    }

    pub(super) fn uptime(&self) -> String {
        let t = self.game.tick;
        format!("{:02}:{:02}", t / 60, t % 60)
    }

    fn who(&self, e: &Entity) -> String {
        if e.is_player() {
            "you".to_string()
        } else {
            format!("{}[{}]", self.game.comm(e), e.pid)
        }
    }

    /// Who the OOM killer is after, or would be. `None` while memory is
    /// plentiful and there is nothing worth saying.
    fn oom_note(&self) -> Option<Span<'static>> {
        let t = &self.theme;
        let g = &self.game;
        if !g.rules.pressure {
            return None;
        }
        let target = g.oom_target()?;
        let hunting = g.oom_killer().is_some();
        if !hunting && g.pressure() < KSWAPD_ON {
            return None;
        }
        let text = if hunting {
            format!("K hunting {}", self.who(target))
        } else {
            format!("oom> {}", self.who(target))
        };
        let style = match (hunting, target.is_player()) {
            (true, true) => t.alarm(),
            (true, false) => t.fg(t.warn).add_modifier(Modifier::BOLD),
            (false, true) => t.fg(t.bad),
            (false, false) => t.dim(),
        };
        Some(Span::styled(text, style))
    }

    /// Processes in view. The OOM killer first, then highest OOM score.
    fn top_rows(&self) -> Vec<&Entity> {
        let g = &self.game;
        let mut rows: Vec<&Entity> = g.visible_entities().collect();
        rows.sort_by_key(|e| (!e.is_kernel(), std::cmp::Reverse(g.oom_score(e)), e.pid));
        rows
    }

    /// The summary header plus the process table, as `top` lays it out.
    fn top_lines(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let t = &self.theme;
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
                Span::styled(format!("up {}", self.uptime()), t.base()),
                Span::styled(format!("  load {awake}.00"), t.dim()),
                Span::styled(format!("  d{}/{FINAL_DEPTH}", g.depth), t.dim()),
            ]),
            gauge(
                t,
                "Mem",
                p.rss,
                p.rss_max,
                format!("{}/{}M", p.rss.max(0), p.rss_max),
                t.gauge(p.rss, p.rss_max),
                w,
            ),
        ];
        if g.rules.pressure {
            let permille = g.pressure();
            lines.push(gauge(
                t,
                "Prs",
                permille,
                1000,
                format!("{}%", permille / 10),
                t.pressure(permille),
                w,
            ));
        }
        lines.push(gauge(
            t,
            "CPU",
            g.cpu,
            CPU_MAX,
            format!("{}/{CPU_MAX}", g.cpu),
            t.accent,
            w,
        ));
        if let Some(boss) = g.boss().filter(|b| b.awake) {
            lines.push(gauge(
                t,
                "Boss",
                boss.rss,
                boss.rss_max,
                format!("{} {}M", boss.kind.comm(), boss.rss.max(0)),
                t.bad,
                w,
            ));
        }
        lines.push(match self.oom_note() {
            Some(note) => Line::from(note),
            None => Line::styled(format!("Tasks: {} in view", self.top_rows().len()), t.dim()),
        });
        let used = lines.len() as u16;
        lines.extend(self.top_table(width, height.saturating_sub(used)));
        lines
    }

    fn top_table(&self, width: u16, height: u16) -> Vec<Line<'static>> {
        let t = &self.theme;
        let g = &self.game;
        let w = usize::from(width);
        let header = format!(
            " {:>4} {:<8}{:>4} {:>3} {:>4}",
            "PID", "COMM", "RES", "NI", "OOM"
        );
        let mut lines = vec![Line::styled(format!("{header:<w$}"), t.header())];
        let target = g.oom_target().map(|e| e.pid);
        for e in self
            .top_rows()
            .into_iter()
            .take(usize::from(height.saturating_sub(1)))
        {
            let marked = g.rules.pressure && target == Some(e.pid);
            let (res, oom) = match g.oom_score(e) {
                Some(score) => (format!("{}M", e.rss.max(0)), score.to_string()),
                None if e.is_kernel() => ("-".to_string(), "-".to_string()),
                None => (format!("{}M", e.rss.max(0)), "-".to_string()),
            };
            let row = format!(
                "{}{:>4} {:<8}{:>4} {:>3} {:>4}",
                if marked { theme::MARK } else { ' ' },
                e.pid,
                g.comm(e),
                res,
                e.nice,
                oom
            );
            lines.push(Line::styled(
                row,
                t.entity(e.kind, e.puppet > 0)
                    .remove_modifier(Modifier::UNDERLINED),
            ));
        }
        lines
    }

    /// The newest log lines that fit, oldest first. Long lines wrap onto
    /// indented continuation rows. `stamps` adds the dmesg-style timestamp.
    fn dmesg_lines(&self, width: u16, height: u16, stamps: bool) -> Vec<Line<'static>> {
        let t = &self.theme;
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
            let chunks = super::wrap(&l.text, width.saturating_sub(indent).max(8));
            for (i, chunk) in chunks.into_iter().enumerate().rev() {
                let lead = if i == 0 {
                    Span::styled(format!("{prefix:<indent$}"), t.dim())
                } else {
                    Span::raw(" ".repeat(indent))
                };
                rows.push(Line::from(vec![lead, Span::styled(chunk, t.tone(l.tone))]));
            }
        }
        rows.truncate(height);
        rows.reverse();
        rows
    }

    /// Whether a syscall is the one currently being aimed. Used by tests.
    #[cfg(test)]
    pub(crate) fn aiming(&self, sys: notsyncing_core::Syscall) -> bool {
        matches!(self.mode, Mode::Target { aim: Aim::Sys(s), .. } if s == sys)
    }
}
