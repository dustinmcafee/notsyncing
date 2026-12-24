//! Everything that is not the play screen: the title, the menus, the end of
//! a run and the overlays.

use crate::canvas::{Align, Area, Rgba};
use crate::icons::IconCtx;
use crate::{Renderer, noise};
use notsyncing_core::content::{FD_BASE, FD_SLOTS};
use notsyncing_core::{Class, Ending, FINAL_DEPTH, Kind, PLAYER_PID, RunState};
use notsyncing_ui::{App, Input, MenuRow, Overlay, ThemeId, date_string};
use tiny_skia::BlendMode;

/// Five-by-seven letters for the title, one string per row.
fn letter(ch: char) -> &'static [&'static str] {
    match ch {
        'N' => &[
            "10001", "11001", "10101", "10101", "10011", "10001", "10001",
        ],
        'O' => &[
            "01110", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'T' => &[
            "11111", "00100", "00100", "00100", "00100", "00100", "00100",
        ],
        'S' => &[
            "01111", "10000", "10000", "01110", "00001", "00001", "11110",
        ],
        'Y' => &[
            "10001", "10001", "01010", "00100", "00100", "00100", "00100",
        ],
        'C' => &[
            "01111", "10000", "10000", "10000", "10000", "10000", "01111",
        ],
        'I' => &["111", "010", "010", "010", "010", "010", "111"],
        'G' => &[
            "01111", "10000", "10000", "10111", "10001", "10001", "01111",
        ],
        _ => &["000", "000", "000", "000", "000", "000", "000"],
    }
}

const LOGO: &str = "NOT SYNCING";

fn logo_units() -> usize {
    LOGO.chars().map(|c| letter(c)[0].len() + 1).sum::<usize>() - 1
}

impl Renderer {
    // ---- shared pieces -----------------------------------------------------------

    /// A field of memory pages behind the menus, a few of them always in
    /// the middle of being reclaimed.
    fn backdrop(&mut self) {
        let pal = self.pal;
        let full = self.c.area();
        let cell = self.px(34.0).round();
        let cols = (full.w / cell).ceil() as i32 + 1;
        let rows = (full.h / cell).ceil() as i32 + 1;
        let beat = (self.time * 0.6) as i32;
        let phase = (self.time * 0.6).fract();
        for y in 0..rows {
            for x in 0..cols {
                let a = Area::new(x as f32 * cell, y as f32 * cell, cell, cell).inset(self.px(2.0));
                let base = 0.025 + 0.035 * noise(x, y, 1);
                self.c.round_rect(a, cell * 0.14, pal.fg.a(base));
                // Now and then a page goes, and comes back.
                let going = noise(x, y, beat) > 0.965;
                let was = noise(x, y, beat - 1) > 0.965;
                if going {
                    let s = a.w * (1.0 - phase);
                    self.c
                        .round_rect(a.centered(s, s), s * 0.14, pal.warn.a(0.30 * (1.0 - phase)));
                } else if was {
                    self.c
                        .round_rect(a, cell * 0.14, pal.accent.a(0.10 * (1.0 - phase)));
                }
            }
        }
        let r = (full.w.powi(2) + full.h.powi(2)).sqrt() * 0.6;
        self.c.radial(
            full.cx(),
            full.cy(),
            r,
            pal.bg.a(0.25),
            pal.bg.a(0.92),
            BlendMode::SourceOver,
        );
    }

    /// The title in glowing blocks. Returns its height.
    fn logo(&mut self, cx: f32, y: f32, unit: f32) -> f32 {
        let pal = self.pal;
        let total = logo_units() as f32 * unit;
        let mut x = cx - total / 2.0;
        self.c
            .glow(cx, y + unit * 3.5, total * 0.6, pal.accent.a(0.10));
        let frame = (self.time * 8.0) as i32;
        for (li, ch) in LOGO.chars().enumerate() {
            let rows = letter(ch);
            for (ry, row) in rows.iter().enumerate() {
                for (rx, bit) in row.chars().enumerate() {
                    if bit != '1' {
                        continue;
                    }
                    // A dying machine: the odd block flickers.
                    let flicker = noise(li as i32 * 31 + rx as i32, ry as i32, frame) > 0.985;
                    let colour = if flicker {
                        pal.warn.a(0.55)
                    } else {
                        pal.accent
                    };
                    let a = Area::new(x + rx as f32 * unit, y + ry as f32 * unit, unit, unit)
                        .inset(unit * 0.09);
                    self.c.round_rect(a, unit * 0.2, colour);
                    self.c.round_rect(
                        Area::new(a.x, a.y, a.w, a.h * 0.35),
                        unit * 0.2,
                        Rgba::WHITE.a(0.16),
                    );
                }
            }
            x += (rows[0].len() + 1) as f32 * unit;
        }
        unit * 7.0
    }

    /// A column of menu rows. Each is clickable.
    fn menu(&mut self, area: Area, rows: &[MenuRow], label_w: f32) {
        let pal = self.pal;
        let row_h = (area.h / rows.len().max(1) as f32).min(self.px(40.0));
        let size = self.font(16.0);
        let small = self.font(13.0);
        for (i, row) in rows.iter().enumerate() {
            let a = Area::new(
                area.x,
                area.y + i as f32 * row_h,
                area.w,
                row_h - self.px(6.0),
            );
            if row.selected {
                self.c.round_rect(a, self.px(8.0), pal.accent.a(0.14));
                self.c
                    .round_rect_stroke(a.inset(0.5), self.px(8.0), 1.0, pal.accent.a(0.8));
                self.c.round_rect(
                    Area::new(a.x, a.y + a.h * 0.2, self.px(4.0), a.h * 0.6),
                    self.px(2.0),
                    pal.accent,
                );
            }
            let ty = a.cy() - size * 0.62;
            let colour = if row.selected { pal.accent } else { pal.fg };
            self.c
                .text(row.label, a.x + self.px(18.0), ty, size, colour, true);
            let room = self.c.chars_in(a.w - label_w - self.px(28.0), small);
            let detail: String = row.detail.chars().take(room).collect();
            self.c.text(
                &detail,
                a.x + label_w,
                ty + self.px(2.0),
                small,
                pal.dim,
                false,
            );
            self.hit(a, Input::Pick(i as u16));
        }
    }

    /// A screen-wide frame for a menu: backdrop, heading and a way back.
    /// Returns the area for the menu's content.
    fn menu_frame(&mut self, title: &str, hint: &str) -> Area {
        let pal = self.pal;
        self.backdrop();
        let full = self.c.area();
        let margin = self.px(28.0).min(full.w * 0.04);
        let frame = full.inset(margin);
        let inner = self.panel(frame, None);
        let size = self.font(24.0);
        self.c.text(title, inner.x, inner.y, size, pal.accent, true);
        let back = Area::new(
            inner.right() - self.px(210.0),
            inner.y,
            self.px(210.0),
            size * 1.3,
        );
        self.c.text_at(
            hint,
            inner.right(),
            inner.y + self.px(8.0),
            self.font(12.0),
            pal.dim,
            false,
            Align::Right,
        );
        self.hit(back, Input::Cancel);
        let used = size * 1.3 + self.px(12.0);
        self.c.rect(
            Area::new(inner.x, inner.y + used - self.px(8.0), inner.w, 1.0),
            pal.faint.a(0.8),
        );
        Area::new(inner.x, inner.y + used, inner.w, (inner.h - used).max(0.0))
    }

    fn is_tall(&self) -> bool {
        self.c.w() < self.c.h() * 1.15
    }

    /// A box in the middle of a dimmed screen. Returns the area inside it.
    fn modal(&mut self, w: f32, h: f32, title: &str, colour: Rgba) -> Area {
        let pal = self.pal;
        let full = self.c.area();
        self.c.rect(full, pal.bg.a(0.72));
        let a = full.centered(w.min(full.w - self.px(16.0)), h.min(full.h - self.px(16.0)));
        let r = self.px(10.0);
        self.c.glow(a.cx(), a.cy(), a.w * 0.7, colour.a(0.08));
        self.c.round_rect(a, r, pal.panel);
        self.c
            .round_rect_stroke(a.inset(1.0), r, 2.0, colour.a(0.9));
        let pad = self.px(18.0);
        let size = self.font(18.0);
        self.c.text(
            title,
            a.x + pad,
            a.y + pad - self.px(4.0),
            size,
            colour,
            true,
        );
        let used = size * 1.5;
        Area::new(
            a.x + pad,
            a.y + pad + used,
            a.w - 2.0 * pad,
            (a.h - 2.0 * pad - used).max(0.0),
        )
    }

    /// A clickable button with the key that does the same. Returns its width.
    fn button(&mut self, x: f32, y: f32, key: &str, label: &str, input: Input) -> f32 {
        let pal = self.pal;
        let size = self.font(14.0);
        let h = self.px(32.0);
        let pad = self.px(12.0);
        let key_w = self.c.fonts.width(key, size) + pad;
        let w = key_w + self.c.fonts.width(label, size) + pad * 2.0;
        let a = Area::new(x, y, w, h);
        self.c.round_rect(a, self.px(8.0), pal.accent.a(0.13));
        self.c
            .round_rect_stroke(a.inset(0.5), self.px(8.0), 1.0, pal.accent.a(0.8));
        self.c
            .text(key, x + pad, a.cy() - size * 0.62, size, pal.accent, true);
        self.c.text(
            label,
            x + pad + key_w,
            a.cy() - size * 0.62,
            size,
            pal.fg,
            false,
        );
        self.hit(a, input);
        w
    }

    /// A row of `key value` pairs, one per line. Returns the height used.
    fn facts(&mut self, a: Area, facts: &[(&str, String)]) -> f32 {
        let pal = self.pal;
        let size = self.font(13.0);
        let line = (size * 1.6).round();
        let key_w = self.px(104.0);
        for (i, (key, value)) in facts.iter().enumerate() {
            let y = a.y + i as f32 * line;
            self.c.text(key, a.x, y, size, pal.dim, false);
            self.c.text(value, a.x + key_w, y, size, pal.fg, false);
        }
        facts.len() as f32 * line
    }

    // ---- title -------------------------------------------------------------------

    pub(crate) fn draw_title(&mut self, app: &App) {
        let pal = self.pal;
        self.backdrop();
        let full = self.c.area();
        let unit = (full.w * 0.78 / logo_units() as f32)
            .min(self.px(17.0))
            .max(3.0);
        let rows = app.title_rows();
        let menu_h = rows.len() as f32 * self.px(40.0);
        let block_h = unit * 7.0 + self.px(118.0) + menu_h;
        let top = ((full.h - block_h) / 2.0).max(self.px(12.0));

        self.c.text_at(
            "Kernel panic -",
            full.cx(),
            top,
            self.font(15.0),
            pal.dim,
            false,
            Align::Center,
        );
        let logo_y = top + self.px(30.0);
        let logo_h = self.logo(full.cx(), logo_y, unit);
        let mut y = logo_y + logo_h + self.px(20.0);
        let size = self.font(14.0);
        for line in [
            "You are PID 4242 on a machine going down.",
            "Get to the network card. Get off the box.",
        ] {
            let fits: String = line
                .chars()
                .take(self.c.chars_in(full.w - self.px(20.0), size))
                .collect();
            self.c.text_at(
                &fits,
                full.cx(),
                y,
                size,
                pal.fg.a(0.85),
                false,
                Align::Center,
            );
            y += size * 1.5;
        }
        y += self.px(18.0);
        let menu_w = self.px(540.0).min(full.w - self.px(24.0));
        self.menu(
            Area::new(full.cx() - menu_w / 2.0, y, menu_w, menu_h),
            &rows,
            self.px(130.0),
        );
        let foot = format!("next seed {:#018x}      ? help", app.next_seed());
        self.c.text_at(
            &foot,
            full.cx(),
            full.bottom() - self.px(26.0),
            self.font(11.0),
            pal.faint.lighten(0.2),
            false,
            Align::Center,
        );
        self.hit(
            Area::new(0.0, full.bottom() - self.px(36.0), full.w, self.px(36.0)),
            Input::Help,
        );
    }

    // ---- class select ------------------------------------------------------------

    pub(crate) fn draw_classes(&mut self, app: &App) {
        let pal = self.pal;
        let body = self.menu_frame("choose a class", "Enter choose   Esc back");
        let tall = self.is_tall();
        let rows = app.class_rows();
        let (list, detail) = if tall {
            let (l, d) = body.split_top(rows.len() as f32 * self.px(46.0));
            (
                l,
                Area::new(d.x, d.y + self.px(10.0), d.w, d.h - self.px(10.0)),
            )
        } else {
            let (d, l) = body.split_right(body.w * 0.56);
            (Area::new(l.x, l.y, l.w - self.px(20.0), l.h), d)
        };
        let row_h = (list.h / rows.len() as f32).min(self.px(64.0));
        for (i, row) in rows.iter().enumerate() {
            let spec = row.class.spec();
            let a = Area::new(
                list.x,
                list.y + i as f32 * row_h,
                list.w,
                row_h - self.px(8.0),
            );
            let colour = if row.unlocked { pal.fg } else { pal.dim.a(0.7) };
            self.c.round_rect(
                a,
                self.px(8.0),
                if row.selected {
                    pal.accent.a(0.14)
                } else {
                    pal.fg.a(0.03)
                },
            );
            if row.selected {
                self.c
                    .round_rect_stroke(a.inset(0.5), self.px(8.0), 1.0, pal.accent.a(0.85));
            }
            // An orb the size of the class's starting memory.
            let r = (a.h * 0.42).min(self.px(8.0) + (spec.rss as f32).sqrt() * self.px(1.7));
            let (ox, oy) = (a.x + self.px(34.0), a.cy());
            let orb = if row.unlocked { pal.accent } else { pal.faint };
            self.c.glow(ox, oy, r * 2.2, orb.a(0.25));
            self.c.circle(ox, oy, r, pal.bg.mix(orb, 0.3));
            self.c.ring(ox, oy, r, self.px(2.0), orb);
            self.kind_icon(
                Kind::Player,
                ox,
                oy,
                r,
                orb.lighten(0.6),
                IconCtx {
                    time: self.time,
                    ..IconCtx::default()
                },
            );
            let size = self.font(17.0);
            self.c.text(
                spec.comm,
                a.x + self.px(72.0),
                a.cy() - size * 0.62,
                size,
                if row.selected { pal.accent } else { colour },
                true,
            );
            let note = if !row.unlocked {
                "locked"
            } else if row.current {
                "current"
            } else {
                ""
            };
            if !note.is_empty() {
                let note_colour = if row.unlocked { pal.good } else { pal.dim };
                self.c.text_at(
                    note,
                    a.right() - self.px(14.0),
                    a.cy() - self.font(12.0) * 0.62,
                    self.font(12.0),
                    note_colour,
                    true,
                    Align::Right,
                );
            }
            self.hit(a, Input::Pick(i as u16));
        }

        let class = app.class_in_focus();
        let spec = class.spec();
        let unlocked = app.profile().unlocked.contains(&class);
        let inner = self.panel(detail, None);
        let mut y = inner.y;
        y += self
            .c
            .text(spec.comm, inner.x, y, self.font(26.0), pal.accent, true)
            * 0.0
            + self.font(26.0) * 1.5;
        y += self.wrapped(
            spec.blurb,
            Area::new(inner.x, y, inner.w, inner.h),
            self.font(14.0),
            pal.fg,
        ) + self.px(10.0);
        y += self.wrapped(
            spec.passive,
            Area::new(inner.x, y, inner.w, inner.bottom() - y),
            self.font(14.0),
            pal.teal,
        ) + self.px(16.0);
        let kit: Vec<&str> = spec.kit.iter().map(|s| s.name()).collect();
        y += self.facts(
            Area::new(inner.x, y, inner.w, inner.bottom() - y),
            &[
                ("memory", format!("{}M", spec.rss)),
                ("attack", format!("{}-{}", spec.atk.0, spec.atk.1)),
                ("nice", spec.nice.to_string()),
                ("knows", kit.join(" ")),
            ],
        ) + self.px(14.0);
        let (prefix, colour) = if unlocked {
            ("Unlocked. ", pal.dim)
        } else {
            ("To unlock: ", pal.warn)
        };
        self.wrapped(
            &format!("{prefix}{}", spec.unlock),
            Area::new(inner.x, y, inner.w, inner.bottom() - y),
            self.font(14.0),
            colour,
        );
    }

    // ---- codex -------------------------------------------------------------------

    pub(crate) fn draw_codex(&mut self, app: &App) {
        let pal = self.pal;
        let title = format!(
            "man  {} of {}",
            app.profile().codex_found(),
            notsyncing_ui::Profile::codex_total()
        );
        let body = self.menu_frame(&title, "h l section   j k entry   Esc back");
        let (active, tabs) = app.codex_tabs();
        let tab_h = self.px(34.0);
        let (tab_row, rest) = body.split_top(tab_h + self.px(10.0));
        let tab_w = (tab_row.w / tabs.len() as f32).min(self.px(150.0));
        for (i, name) in tabs.into_iter().enumerate() {
            let a = Area::new(
                tab_row.x + i as f32 * tab_w,
                tab_row.y,
                tab_w - self.px(8.0),
                tab_h,
            );
            let on = i == active;
            self.c.round_rect(
                a,
                self.px(8.0),
                if on {
                    pal.accent.a(0.9)
                } else {
                    pal.fg.a(0.05)
                },
            );
            self.c.text_mid(
                name,
                a.cx(),
                a.cy(),
                self.font(14.0),
                if on { pal.bg } else { pal.dim },
                true,
            );
            self.hit(a, Input::Tab(i as u8));
        }

        let entries = app.codex_entries();
        let row_h = self.px(30.0);
        let (list, detail) = if self.is_tall() {
            let h = (entries.len() as f32 * row_h).min(rest.h * 0.5);
            let (l, d) = rest.split_top(h);
            (
                l,
                Area::new(d.x, d.y + self.px(10.0), d.w, d.h - self.px(10.0)),
            )
        } else {
            let (d, l) = rest.split_right(rest.w * 0.62);
            (Area::new(l.x, l.y, l.w - self.px(18.0), l.h), d)
        };
        let visible = ((list.h / row_h).floor() as usize).max(1);
        let selected = entries.iter().position(|e| e.selected).unwrap_or(0);
        let first = selected.saturating_sub(visible - 1);
        let size = self.font(14.0);
        for (i, e) in entries.iter().enumerate().skip(first).take(visible) {
            let a = Area::new(
                list.x,
                list.y + (i - first) as f32 * row_h,
                list.w,
                row_h - self.px(4.0),
            );
            if e.selected {
                self.c.round_rect(a, self.px(6.0), pal.accent.a(0.16));
            }
            let known = e.text.is_some();
            if let Some(kind) = e.kind {
                // A process: its icon, in its own colour.
                let colour = Rgba::rgb(pal.raw.entity(kind, false));
                let r = (a.h - self.px(4.0)) / 2.0;
                let (ox, oy) = (a.x + self.px(4.0) + r, a.cy());
                self.c.circle(ox, oy, r, pal.bg.mix(colour, 0.3));
                self.c.ring(ox, oy, r, self.px(1.5), colour);
                self.kind_icon(
                    kind,
                    ox,
                    oy,
                    r,
                    colour.lighten(0.6),
                    IconCtx {
                        time: self.time,
                        ..IconCtx::default()
                    },
                );
            } else if let Some(glyph) = e.glyph {
                // A syscall: the key that makes it.
                self.keycap(
                    a.x + self.px(4.0),
                    a.y + self.px(2.0),
                    a.h - self.px(4.0),
                    &glyph.to_string(),
                    true,
                );
            }
            let colour = if e.selected {
                pal.accent
            } else if known {
                pal.fg
            } else {
                pal.faint.lighten(0.15)
            };
            let name: String = e
                .name
                .chars()
                .take(self.c.chars_in(a.w - self.px(48.0), size))
                .collect();
            self.c.text(
                &name,
                a.x + self.px(40.0),
                a.cy() - size * 0.62,
                size,
                colour,
                e.selected,
            );
            self.hit(a, Input::Pick(i as u16));
        }

        let inner = self.panel(detail, None);
        if let Some(e) = entries.get(selected) {
            let heading = self.font(22.0);
            self.c
                .text(&e.name, inner.x, inner.y, heading, pal.accent, true);
            let text_area = Area::new(
                inner.x,
                inner.y + heading * 1.7,
                inner.w,
                inner.h - heading * 1.7,
            );
            match e.text {
                Some(text) => self.wrapped(text, text_area, self.font(15.0), pal.fg),
                None => self.wrapped(
                    "Not met yet. It is out there somewhere.",
                    text_area,
                    self.font(15.0),
                    pal.dim,
                ),
            };
        }
    }

    // ---- history -----------------------------------------------------------------

    pub(crate) fn draw_history(&mut self, app: &App) {
        let pal = self.pal;
        let p = app.profile();
        let title = format!("history  {} runs, {} escaped", p.runs, p.wins);
        let body = self.menu_frame(&title, "j k scroll   Esc back");
        let size = self.font(14.0);
        let line = (size * 1.9).round();
        let tall = self.is_tall();
        let cols: [f32; 5] = if tall {
            [0.0, 0.30, 0.52, 0.62, 0.78]
        } else {
            [0.0, 0.16, 0.30, 0.38, 0.50]
        };
        let x = |i: usize| body.x + body.w * cols[i];
        for (i, head) in ["date", "class", "depth", "ticks", "ending"]
            .into_iter()
            .enumerate()
        {
            if tall && i == 4 {
                continue;
            }
            self.c
                .text(head, x(i), body.y, self.font(11.0), pal.dim, true);
        }
        if p.history.is_empty() {
            self.c.text(
                "Nothing yet. Every run that ends is listed here.",
                body.x,
                body.y + line,
                size,
                pal.dim,
                false,
            );
            return;
        }
        let mut y = body.y + line * 0.8;
        for run in app.history_rows() {
            if y + line > body.bottom() {
                break;
            }
            let (ending, colour) = match run.ending {
                Ending::Won => ("escaped".to_string(), pal.good),
                Ending::Killed(Kind::OomKiller) => ("out of memory".to_string(), pal.bad),
                Ending::Killed(kind) => (format!("killed by {}", kind.name()), pal.fg),
                Ending::Unfinished => ("abandoned".to_string(), pal.dim),
            };
            self.c
                .text(&date_string(run.day), x(0), y, size, pal.fg, false);
            self.c
                .text(run.class.comm(), x(1), y, size, pal.accent, true);
            self.c.text(
                &format!("{}/{FINAL_DEPTH}", run.depth),
                x(2),
                y,
                size,
                pal.fg,
                false,
            );
            self.c
                .text(&run.ticks.to_string(), x(3), y, size, pal.fg, false);
            if !tall {
                let note = if run.daily {
                    format!("{ending}  (daily)")
                } else {
                    ending
                };
                self.c.text(&note, x(4), y, size, colour, false);
            } else {
                // No room for a column: a mark of how it went.
                self.c.circle(
                    body.right() - self.px(10.0),
                    y + size * 0.6,
                    self.px(5.0),
                    colour,
                );
            }
            y += line;
        }
    }

    // ---- settings ----------------------------------------------------------------

    pub(crate) fn draw_settings(&mut self, app: &App) {
        let pal = self.pal;
        let body = self.menu_frame("settings", "Enter change   Esc back");
        let rows = app.settings_rows();
        let menu_w = body.w.min(self.px(620.0));
        let menu_h = rows.len() as f32 * self.px(44.0);
        self.menu(
            Area::new(body.x, body.y, menu_w, menu_h),
            &rows,
            self.px(230.0),
        );

        // Every theme as a strip of its colours, the current one framed.
        let mut y = body.y + menu_h + self.px(18.0);
        let sw = self.px(26.0);
        for id in ThemeId::ALL {
            if y + sw > body.bottom() {
                break;
            }
            let p = id.theme().palette();
            let on = id == app.theme_id();
            let strip = [
                p.bg, p.faint, p.dim, p.fg, p.accent, p.good, p.warn, p.bad, p.violet, p.teal,
            ];
            for (i, c) in strip.into_iter().enumerate() {
                let a = Area::new(body.x + i as f32 * (sw + self.px(3.0)), y, sw, sw);
                self.c.round_rect(a, self.px(5.0), Rgba::rgb(c));
                self.c
                    .round_rect_stroke(a.inset(0.5), self.px(5.0), 1.0, pal.fg.a(0.18));
            }
            let label_x = body.x + 10.0 * (sw + self.px(3.0)) + self.px(12.0);
            self.c.text(
                id.name(),
                label_x,
                y + sw / 2.0 - self.font(13.0) * 0.62,
                self.font(13.0),
                if on { pal.accent } else { pal.dim },
                on,
            );
            y += sw + self.px(10.0);
        }
    }

    // ---- the end of a run --------------------------------------------------------

    pub(crate) fn draw_end(&mut self, app: &App) {
        let pal = self.pal;
        let g = app.game();
        let comm = g.class.comm();
        let (title, colour, cause, detail) = match g.state {
            RunState::Dead { .. } if g.panicked() => (
                "Kernel panic - not syncing",
                pal.bad,
                "Out of memory and no killable processes".to_string(),
                "Nothing could be taken, so the whole machine went down.".to_string(),
            ),
            RunState::Dead {
                by: Kind::OomKiller,
            } => (
                "Kernel panic - not syncing",
                pal.bad,
                format!("Out of memory: Killed process {PLAYER_PID} ({comm})"),
                "You held the most memory on the floor.".to_string(),
            ),
            RunState::Dead { by } => (
                "Kernel panic - not syncing",
                pal.bad,
                format!("{comm}[{PLAYER_PID}]: segfault at 0, terminated"),
                format!("Killed by {} in the {}.", by.name(), g.region.title()),
            ),
            _ => (
                "sendto(): transmitted",
                pal.good,
                format!("Process {PLAYER_PID} ({comm}) left the machine."),
                "The box went down without you.".to_string(),
            ),
        };
        let unlocked: Vec<Class> = app.unlocked_now().to_vec();
        let h = self.px(392.0 + if unlocked.is_empty() { 0.0 } else { 34.0 });
        let inner = self.modal(self.px(600.0), h, title, colour);
        let size = self.font(14.0);
        let mut y = inner.y;
        self.c
            .text(&cause, inner.x, y, self.font(15.0), colour, true);
        y += self.font(15.0) * 1.6;
        self.c.text(&detail, inner.x, y, size, pal.dim, false);
        y += size * 2.2;
        y += self.facts(
            Area::new(inner.x, y, inner.w, inner.bottom() - y),
            &[
                ("uptime", format!("{} ticks", g.tick)),
                (
                    "depth",
                    format!("{} of {FINAL_DEPTH}, {}", g.depth, g.region.title()),
                ),
                (
                    "reaped",
                    format!("{} processes, {} bosses", g.stats.kills, g.stats.bosses),
                ),
                (
                    "oom kills",
                    format!("{} took your place", g.stats.oom_kills),
                ),
                ("reclaimed", format!("{} cells", g.stats.reclaimed)),
                ("peak rss", format!("{}M", g.stats.peak_rss)),
            ],
        ) + self.px(8.0);
        if !unlocked.is_empty() {
            let mut x = inner.x;
            for class in unlocked {
                x += self.chip(x, y, &format!("unlocked: {}", class.comm()), pal.good, true)
                    + self.px(8.0);
            }
            y += self.px(34.0);
        }
        y += self.wrapped(
            &app.share_line(),
            Area::new(inner.x, y, inner.w, self.px(44.0)),
            self.font(12.0),
            pal.dim,
        ) + self.px(4.0);
        self.c.text(
            &format!("---[ end trace {:016x} ]---", g.state_hash()),
            inner.x,
            y,
            self.font(12.0),
            pal.faint.lighten(0.2),
            false,
        );
        let by = inner.bottom() - self.px(32.0);
        let w = self.button(inner.x, by, "Enter", "respawn", Input::Confirm);
        self.button(inner.x + w + self.px(12.0), by, "q", "title", Input::Cancel);
    }

    // ---- overlays ----------------------------------------------------------------

    pub(crate) fn draw_overlay(&mut self, app: &App) {
        match app.overlay() {
            Some(Overlay::Help) => self.draw_help(),
            Some(Overlay::Sheet) => self.draw_sheet(app),
            Some(Overlay::Pause) => self.draw_pause(app),
            Some(overlay @ (Overlay::ConfirmQuit | Overlay::ConfirmExit)) => {
                let pal = self.pal;
                let inner = self.modal(self.px(420.0), self.px(150.0), "exit", pal.warn);
                self.c.text(
                    if overlay == Overlay::ConfirmExit {
                        "Abandon this run and quit?"
                    } else {
                        "Abandon this run?"
                    },
                    inner.x,
                    inner.y,
                    self.font(15.0),
                    pal.fg,
                    false,
                );
                let by = inner.bottom() - self.px(32.0);
                let w = self.button(inner.x, by, "Enter", "yes", Input::Confirm);
                self.button(
                    inner.x + w + self.px(12.0),
                    by,
                    "Esc",
                    "keep playing",
                    Input::Cancel,
                );
            }
            None => {}
        }
    }

    /// The menu Escape opens during a run.
    fn draw_pause(&mut self, app: &App) {
        let pal = self.pal;
        let rows = app.pause_rows();
        let row_h = self.px(40.0);
        let h = rows.len() as f32 * row_h + self.px(112.0);
        // Nothing under the menu can be clicked while it is up, and a click
        // anywhere off it goes back to the run.
        self.hits.clear();
        let full = self.c.area();
        self.hit(full, Input::Cancel);
        let inner = self.modal(self.px(440.0), h, "paused", pal.accent);
        self.menu(
            Area::new(inner.x, inner.y, inner.w, rows.len() as f32 * row_h),
            &rows,
            self.px(170.0),
        );
        self.c.text(
            "Enter choose   Esc resume",
            inner.x,
            inner.bottom() - self.font(12.0) * 1.3,
            self.font(12.0),
            pal.dim,
            false,
        );
    }

    fn draw_help(&mut self) {
        let pal = self.pal;
        let inner = self.modal(self.px(640.0), self.px(520.0), "man notsyncing", pal.accent);
        let size = self.font(14.0);
        let line = (size * 1.65).round();
        let keys = [
            ("move", "h j k l y u b n, arrows, Home End PgUp PgDn"),
            ("run", "shift with a move key runs that way"),
            (
                "explore",
                "s walks to what you have not seen, and stops for trouble",
            ),
            ("wait", ". or space"),
            ("exit", "> or Enter while standing on the exit"),
            ("click", "walk to a cell, hit what is next to you"),
            ("calls", "the letter on each key in the syscalls panel"),
            ("files", "3 4 5 use a file descriptor"),
            ("other", "Esc menu   c status   Tab panel or target"),
        ];
        let mut y = inner.y;
        for (k, v) in keys {
            self.c.text(k, inner.x, y, size, pal.accent, true);
            let fits: String = v
                .chars()
                .take(self.c.chars_in(inner.w - self.px(84.0), size))
                .collect();
            self.c
                .text(&fits, inner.x + self.px(84.0), y, size, pal.fg, false);
            y += line;
        }
        y += line * 0.5;
        let rules = [
            "Your memory is your health, how hard you hit, and your OOM score. When the machine runs out, the OOM killer K takes the biggest process on the floor. Be smaller than something else, or shed memory with d.",
            "Ground you have not seen lately is reclaimed, oldest first. Map it back with m. Ground you have never seen is never taken.",
            "Everything takes turns by priority. A lower nice value means more turns.",
        ];
        for rule in rules {
            y += self.wrapped(
                rule,
                Area::new(inner.x, y, inner.w, inner.bottom() - y),
                size,
                pal.fg.a(0.9),
            ) + line * 0.4;
        }
        self.c.text(
            "press any key",
            inner.x,
            inner.bottom() - size * 1.3,
            self.font(12.0),
            pal.dim,
            false,
        );
    }

    fn draw_sheet(&mut self, app: &App) {
        let pal = self.pal;
        let g = app.game();
        let p = g.player();
        let spec = g.class.spec();
        let title = format!("/proc/{PLAYER_PID}/status");
        let inner = self.modal(self.px(620.0), self.px(540.0), &title, pal.accent);
        let size = self.font(14.0);
        let oom = g.oom_score(p).map_or("-".to_string(), |s| s.to_string());
        let (lo, hi) = g.attack_of(p);
        let mut y = inner.y;
        y += self.facts(
            Area::new(inner.x, y, inner.w, inner.h),
            &[
                (
                    "Name:",
                    format!(
                        "{}    depth {}/{FINAL_DEPTH}, {}",
                        spec.comm,
                        g.depth,
                        g.region.title()
                    ),
                ),
                (
                    "VmRSS:",
                    format!("{}/{}M    oom_score {oom}", p.rss.max(0), p.rss_max),
                ),
                ("Nice:", format!("{}    attack {lo}-{hi}", p.nice)),
                (
                    "Threads:",
                    format!(
                        "{} of {} forks",
                        g.children().count() + g.dead_children.len(),
                        g.max_children()
                    ),
                ),
            ],
        ) + self.px(4.0);
        y += self.wrapped(
            spec.passive,
            Area::new(inner.x, y, inner.w, inner.bottom() - y),
            size,
            pal.teal,
        ) + self.px(10.0);
        let mut x = inner.x;
        for tag in app.status_tags() {
            x += self.chip(
                x,
                y,
                &tag.text,
                Rgba::rgb(pal.raw.tone(tag.tone)),
                tag.alarm,
            ) + self.px(6.0);
        }
        if x > inner.x {
            y += self.px(32.0);
        }

        self.c.text(
            "FILE DESCRIPTORS",
            inner.x,
            y,
            self.font(11.0),
            pal.dim,
            true,
        );
        y += self.px(20.0);
        let line = (size * 1.65).round();
        for slot in 0..FD_SLOTS {
            let n = slot + FD_BASE;
            match g.fds[slot] {
                Some(item) => {
                    self.c
                        .text(&format!("{n}"), inner.x, y, size, pal.warn, true);
                    self.c
                        .text(item.name(), inner.x + self.px(24.0), y, size, pal.fg, true);
                    self.c.text(
                        item.brief(),
                        inner.x + self.px(160.0),
                        y,
                        size,
                        pal.dim,
                        false,
                    );
                }
                None => {
                    self.c.text(
                        &format!("{n}  -"),
                        inner.x,
                        y,
                        size,
                        pal.faint.lighten(0.2),
                        false,
                    );
                }
            }
            y += line;
        }
        y += self.px(8.0);
        self.c
            .text("LD_PRELOAD", inner.x, y, self.font(11.0), pal.dim, true);
        y += self.px(20.0);
        if g.perks.is_empty() {
            self.c.text(
                "nothing loaded",
                inner.x,
                y,
                size,
                pal.faint.lighten(0.2),
                false,
            );
            y += line;
        }
        for perk in &g.perks {
            if y + line > inner.bottom() - line {
                break;
            }
            self.c.text(perk.name(), inner.x, y, size, pal.violet, true);
            self.c.text(
                perk.brief(),
                inner.x + self.px(160.0),
                y,
                size,
                pal.dim,
                false,
            );
            y += line;
        }
        let stats = format!(
            "this run: {} reaped, {} turns, {} syscalls",
            g.stats.kills, g.stats.turns, g.stats.syscalls
        );
        self.c.text(
            &stats,
            inner.x,
            inner.bottom() - size * 2.9,
            size,
            pal.fg.a(0.8),
            false,
        );
        self.c.text(
            "press any key",
            inner.x,
            inner.bottom() - size * 1.3,
            self.font(12.0),
            pal.dim,
            false,
        );
    }
}
