//! The graphical view of Not Syncing.
//!
//! A [`Renderer`] turns the state of an [`App`] into an image. It keeps the
//! little state of its own that smooth drawing needs: where each process is
//! on its way to, where the camera is, and what the last frame made
//! clickable. It knows nothing about windows; a shell gives it a size, and
//! takes the pixels and passes back clicks.

pub mod canvas;
mod icons;
mod menus;
mod play;

#[cfg(test)]
mod tests;

use canvas::{Area, Canvas, Rgba};
use notsyncing_core::{Pid, Pos};
use notsyncing_ui::{App, Input, Palette, Screen};
use std::collections::HashMap;

/// The theme's colours, ready to draw with.
#[derive(Clone, Copy)]
pub(crate) struct Pal {
    pub bg: Rgba,
    pub fg: Rgba,
    pub dim: Rgba,
    pub faint: Rgba,
    pub accent: Rgba,
    pub good: Rgba,
    pub warn: Rgba,
    pub bad: Rgba,
    pub violet: Rgba,
    pub teal: Rgba,
    /// The fill of a panel: a little lighter than the background.
    pub panel: Rgba,
    pub raw: Palette,
}

impl Pal {
    fn of(p: Palette) -> Pal {
        let bg = Rgba::rgb(p.bg);
        let fg = Rgba::rgb(p.fg);
        Pal {
            bg,
            fg,
            dim: Rgba::rgb(p.dim),
            faint: Rgba::rgb(p.faint),
            accent: Rgba::rgb(p.accent),
            good: Rgba::rgb(p.good),
            warn: Rgba::rgb(p.warn),
            bad: Rgba::rgb(p.bad),
            violet: Rgba::rgb(p.violet),
            teal: Rgba::rgb(p.teal),
            panel: bg.mix(fg, 0.045),
            raw: p,
        }
    }
}

/// Where the map was drawn, for turning a click into a map cell.
#[derive(Clone, Copy)]
pub(crate) struct MapGeom {
    pub area: Area,
    pub cell: f32,
    /// The map coordinate at the centre of `area`.
    pub cam: (f32, f32),
}

impl MapGeom {
    /// The pixel at the centre of a (possibly fractional) map position.
    pub fn centre(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.area.cx() + (x + 0.5 - self.cam.0) * self.cell,
            self.area.cy() + (y + 0.5 - self.cam.1) * self.cell,
        )
    }

    pub fn cell_at(&self, px: f32, py: f32) -> Option<Pos> {
        if !self.area.contains(px, py) {
            return None;
        }
        let x = ((px - self.area.cx()) / self.cell + self.cam.0).floor() as i32;
        let y = ((py - self.area.cy()) / self.cell + self.cam.1).floor() as i32;
        Some(Pos::new(x, y))
    }
}

pub struct Renderer {
    pub(crate) c: Canvas,
    pub(crate) pal: Pal,
    /// Seconds since the renderer was made, for everything that pulses.
    pub(crate) time: f32,
    /// How much bigger than the 1280x800 reference everything is drawn.
    pub(crate) scale: f32,
    pub(crate) hits: Vec<(Area, Input)>,
    /// Where each process is drawn right now, in map cells. It trails the
    /// process's real position so that movement is smooth.
    pub(crate) actors: HashMap<Pid, (f32, f32)>,
    pub(crate) cam: Option<(f32, f32)>,
    pub(crate) map: Option<MapGeom>,
    /// The floor the smoothed positions belong to.
    floor: Option<(u64, u32)>,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Renderer {
            c: Canvas::new(1280, 800),
            pal: Pal::of(notsyncing_ui::ThemeId::default().theme().palette()),
            time: 0.0,
            scale: 1.0,
            hits: Vec::new(),
            actors: HashMap::new(),
            cam: None,
            map: None,
            floor: None,
        }
    }

    /// Advances smooth motion by `dt_ms` of real time.
    pub fn update(&mut self, app: &App, dt_ms: u32) {
        let dt = dt_ms as f32 / 1000.0;
        self.time += dt;
        let g = app.game();

        // A new floor: nothing glides in from where it was on the last one.
        let floor = (g.seed, g.depth);
        if self.floor != Some(floor) {
            self.floor = Some(floor);
            self.actors.clear();
            self.cam = None;
        }

        let ease = 1.0 - (-dt * 20.0).exp();
        self.actors.retain(|pid, _| g.entity(*pid).is_some());
        for e in &g.entities {
            let target = (e.pos.x as f32, e.pos.y as f32);
            let at = self.actors.entry(e.pid).or_insert(target);
            let far = (target.0 - at.0).abs().max((target.1 - at.1).abs()) > 2.5;
            if far {
                // A teleport: appear there, do not streak across the map.
                *at = target;
            } else {
                at.0 += (target.0 - at.0) * ease;
                at.1 += (target.1 - at.1) * ease;
            }
        }

        let me = self.actor_pos(app, g.player);
        let focus = (me.0 + 0.5, me.1 + 0.5);
        let cam_ease = 1.0 - (-dt * 9.0).exp();
        self.cam = Some(match self.cam {
            Some(cam) => (
                cam.0 + (focus.0 - cam.0) * cam_ease,
                cam.1 + (focus.1 - cam.1) * cam_ease,
            ),
            None => focus,
        });
    }

    /// Where a process is drawn, in map cells.
    pub(crate) fn actor_pos(&self, app: &App, pid: Pid) -> (f32, f32) {
        self.actors.get(&pid).copied().unwrap_or_else(|| {
            let p = app.game().entity(pid).map_or(Pos::new(0, 0), |e| e.pos);
            (p.x as f32, p.y as f32)
        })
    }

    /// True while anything is still gliding towards where it belongs.
    pub fn is_settling(&self, app: &App) -> bool {
        app.game().entities.iter().any(|e| {
            self.actors.get(&e.pid).is_some_and(|at| {
                (at.0 - e.pos.x as f32).abs() > 0.01 || (at.1 - e.pos.y as f32).abs() > 0.01
            })
        })
    }

    /// Draws one frame of `w` by `h` pixels.
    pub fn draw(&mut self, app: &App, w: u32, h: u32) {
        self.c.resize(w, h);
        self.pal = Pal::of(app.theme_id().theme().palette());
        // Wide windows are measured against a 1280x800 desktop; tall ones
        // against a phone 440 points wide, so that text stays readable.
        let (wf, hf) = (w as f32, h as f32);
        self.scale = if wf >= hf * 1.15 {
            (wf / 1280.0).min(hf / 800.0).clamp(0.5, 3.0)
        } else {
            (wf / 440.0).min(hf / 700.0).clamp(0.6, 3.5)
        };
        self.hits.clear();
        self.map = None;
        self.c.clear(self.pal.bg);

        if w < 320 || h < 240 {
            let (cx, cy) = (self.c.w() / 2.0, self.c.h() / 2.0);
            self.c
                .text_mid("too small", cx, cy, 14.0, self.pal.dim, false);
            return;
        }
        match app.screen() {
            Screen::Title => self.draw_title(app),
            Screen::Classes => self.draw_classes(app),
            Screen::Codex => self.draw_codex(app),
            Screen::History => self.draw_history(app),
            Screen::Settings => self.draw_settings(app),
            Screen::Play | Screen::Replay => self.draw_play(app),
            Screen::End => {
                self.draw_play(app);
                self.draw_end(app);
            }
        }
        self.draw_overlay(app);
    }

    pub fn canvas(&self) -> &Canvas {
        &self.c
    }

    /// The frame as premultiplied RGBA bytes, row by row.
    pub fn rgba(&self) -> &[u8] {
        self.c.pm.data()
    }

    pub fn size(&self) -> (u32, u32) {
        (self.c.pm.width(), self.c.pm.height())
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        self.c.pm.save_png(path).map_err(|e| e.to_string())
    }

    /// What a click or tap at this pixel of the last frame means.
    pub fn input_at(&self, x: f32, y: f32) -> Option<Input> {
        if let Some((_, input)) = self.hits.iter().rev().find(|(a, _)| a.contains(x, y)) {
            return Some(*input);
        }
        let cell = self.map?.cell_at(x, y)?;
        Some(Input::MapCell {
            x: cell.x,
            y: cell.y,
        })
    }

    // ---- shared drawing helpers ----------------------------------------------

    /// A length in reference pixels, scaled to this frame.
    pub(crate) fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// A font size in reference pixels, scaled and kept readable.
    pub(crate) fn font(&self, v: f32) -> f32 {
        (v * self.scale).round().max(9.0)
    }

    pub(crate) fn hit(&mut self, area: Area, input: Input) {
        self.hits.push((area, input));
    }

    /// A panel with an optional caption. Returns the area inside it.
    pub(crate) fn panel(&mut self, area: Area, title: Option<&str>) -> Area {
        let r = self.px(8.0);
        self.c.round_rect(area, r, self.pal.panel);
        self.c
            .round_rect_stroke(area.inset(0.5), r, 1.0, self.pal.faint.a(0.7));
        let pad = self.px(12.0);
        let mut inner = area.inset(pad);
        if let Some(title) = title {
            let size = self.font(11.0);
            self.c.text(
                &title.to_uppercase(),
                inner.x,
                inner.y - self.px(2.0),
                size,
                self.pal.dim,
                true,
            );
            let used = size + self.px(6.0);
            inner = Area::new(inner.x, inner.y + used, inner.w, (inner.h - used).max(0.0));
        }
        inner
    }

    /// A horizontal bar filled to `frac`, with tick marks at the given
    /// fractions.
    pub(crate) fn bar(&mut self, a: Area, frac: f32, colour: Rgba, ticks: &[f32]) {
        let r = a.h / 2.0;
        self.c.round_rect(a, r, self.pal.fg.a(0.08));
        let w = (a.w * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { a.h } else { 0.0 });
        if w > 0.0 {
            self.c
                .round_rect(Area::new(a.x, a.y, w.min(a.w), a.h), r, colour);
        }
        for t in ticks {
            let x = a.x + a.w * t;
            self.c.rect(
                Area::new(x - 0.5, a.y - 2.0, 1.5, a.h + 4.0),
                self.pal.fg.a(0.5),
            );
        }
    }

    /// A small rounded label. Returns its width.
    pub(crate) fn chip(&mut self, x: f32, y: f32, text: &str, colour: Rgba, solid: bool) -> f32 {
        let size = self.font(12.0);
        let pad = self.px(7.0);
        let w = self.c.fonts.width(text, size) + pad * 2.0;
        let h = size + self.px(8.0);
        let a = Area::new(x, y, w, h);
        if solid {
            self.c.round_rect(a, h / 2.0, colour);
            self.c
                .text(text, x + pad, y + self.px(3.0), size, self.pal.bg, true);
        } else {
            self.c.round_rect(a, h / 2.0, colour.a(0.16));
            self.c
                .text(text, x + pad, y + self.px(3.0), size, colour, true);
        }
        w
    }

    /// A key cap: the letter that makes something happen.
    pub(crate) fn keycap(&mut self, x: f32, y: f32, size: f32, key: &str, lit: bool) -> f32 {
        let font = (size * 0.62).round();
        let w = size.max(self.c.fonts.width(key, font) + size * 0.5);
        let a = Area::new(x, y, w, size);
        let colour = if lit { self.pal.accent } else { self.pal.faint };
        self.c
            .round_rect(a, size * 0.22, colour.a(if lit { 0.16 } else { 0.25 }));
        self.c.round_rect_stroke(
            a.inset(0.5),
            size * 0.22,
            1.0,
            colour.a(if lit { 0.9 } else { 0.6 }),
        );
        let text = if lit { self.pal.accent } else { self.pal.dim };
        self.c.text_mid(key, a.cx(), a.cy(), font, text, true);
        w
    }

    /// Wrapped text. Returns the height used.
    pub(crate) fn wrapped(&mut self, text: &str, a: Area, size: f32, colour: Rgba) -> f32 {
        let line_h = (size * 1.45).round();
        let cols = self.c.chars_in(a.w, size).max(4);
        let mut y = a.y;
        for row in wrap(text, cols) {
            if y + line_h > a.bottom() + 1.0 {
                break;
            }
            self.c.text(&row, a.x, y, size, colour, false);
            y += line_h;
        }
        y - a.y
    }
}

/// Greedy word wrap to `width` characters. Words longer than a row are split.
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
                let rest = word.split_off(width);
                rows.push(word.iter().collect());
                word = rest;
            }
        }
    }
    rows.push(row);
    rows
}

/// A stable pseudo-random number in 0..1 from a few integers, for effects
/// that should look random but not flicker.
pub(crate) fn noise(a: i32, b: i32, c: i32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1)
        ^ (b as u32).wrapping_mul(0x85EB_CA77)
        ^ (c as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65_535.0
}
