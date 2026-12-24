//! The play screen: the map and the heads-up display around it.

use crate::canvas::{Align, Area, Rgba};
use crate::icons::IconCtx;
use crate::{MapGeom, Renderer, noise};
use notsyncing_core::content::{CPU_MAX, FD_BASE, FD_SLOTS, KSWAPD_ON, OOM_ON, PRESSURE_CRITICAL};
use notsyncing_core::game::FOV_RADIUS;
use notsyncing_core::{Entity, FINAL_DEPTH, Kind, Pos, Tile};
use notsyncing_ui::{App, EffectKind, Input, Panel, Screen, Tone};
use tiny_skia::BlendMode;

impl Renderer {
    pub(crate) fn draw_play(&mut self, app: &App) {
        let full = self.c.area();
        let pad = self.px(10.0);
        if full.w >= full.h * 1.15 {
            let side_w = self.px(336.0).min(full.w * 0.36);
            let (side, rest) = full.split_right(side_w + pad);
            let (bottom, map_a) = rest.split_bottom(self.px(176.0) + pad);
            self.draw_map(app, map_a);
            // Cover whatever the map drew past its edge.
            self.c.rect(side, self.pal.bg);
            self.c.rect(bottom, self.pal.bg);

            let column = Area::new(side.x, side.y + pad, side.w - pad, side.h - 2.0 * pad);
            let (sys_a, upper) = column.split_bottom(self.sys_height(app, column.w));
            let (card_a, top_a) = upper.split_top(self.card_height(app));
            self.draw_card(app, card_a);
            self.draw_top(
                app,
                Area::new(
                    top_a.x,
                    top_a.y + pad,
                    top_a.w,
                    (top_a.h - 2.0 * pad).max(0.0),
                ),
            );
            self.draw_sys(app, sys_a);
            self.draw_log(
                app,
                Area::new(bottom.x + pad, bottom.y, bottom.w - pad, bottom.h - pad),
            );
            self.draw_action(app, map_a);
        } else {
            // Tall screens: status on top, map in the middle, one tabbed
            // panel at the bottom.
            let (card_a, rest) = full.split_top(self.card_height(app) + pad);
            let panel_h = (full.h * 0.30).max(self.px(210.0));
            let (panel_a, map_a) = rest.split_bottom(panel_h);
            self.draw_map(app, map_a);
            self.c.rect(card_a, self.pal.bg);
            self.c.rect(panel_a, self.pal.bg);
            self.draw_card(app, Area::new(pad, pad, full.w - 2.0 * pad, card_a.h - pad));
            self.draw_tabbed(
                app,
                Area::new(pad, panel_a.y, full.w - 2.0 * pad, panel_a.h - pad),
            );
            self.draw_action(app, map_a);
        }
        self.draw_banner(app);
    }

    /// The one button on the map: whatever the obvious next thing is. It
    /// explores, stops exploring, or takes the exit you are standing on, so
    /// that a mouse or a thumb never has to walk a cave cell by cell.
    fn draw_action(&mut self, app: &App, map_a: Area) {
        if app.screen() != Screen::Play || app.aim().is_some() || app.game().is_over() {
            return;
        }
        let pal = self.pal;
        let (key, label, colour, input) = if app.is_exploring() {
            ("esc", "stop", pal.warn, Input::StopWalk)
        } else if app.game().on_exit() {
            (">", "descend", pal.good, Input::Descend)
        } else {
            ("s", "explore", pal.accent, Input::Explore)
        };
        let size = self.font(14.0);
        let cap = self.px(24.0);
        let pad = self.px(10.0);
        let cap_w = cap.max(self.c.fonts.width(key, (cap * 0.62).round()) + cap * 0.5);
        let w = pad + cap_w + self.px(8.0) + self.c.fonts.width(label, size) + pad * 1.4;
        let h = self.px(40.0);
        let a = Area::new(
            map_a.right() - w - self.px(14.0),
            map_a.bottom() - h - self.px(14.0),
            w,
            h,
        );
        self.c.round_rect(a, h / 2.0, pal.panel);
        self.c.round_rect(a, h / 2.0, colour.a(0.12));
        self.c
            .round_rect_stroke(a.inset(0.5), h / 2.0, self.px(1.2), colour.a(0.75));
        self.keycap(a.x + pad, a.y + (h - cap) / 2.0, cap, key, true);
        self.c.text_mid(
            label,
            a.x + pad + cap_w + self.px(8.0) + self.c.fonts.width(label, size) / 2.0,
            a.cy(),
            size,
            pal.fg,
            true,
        );
        self.hit(a, input);
    }

    // ---- the map ---------------------------------------------------------------

    fn draw_map(&mut self, app: &App, area: Area) {
        let g = app.game();
        let map = &g.map;
        let wide = area.w >= area.h;
        let cell = if wide {
            (area.h / 15.5).clamp(self.px(20.0), self.px(48.0))
        } else {
            (area.w / 13.5).clamp(self.px(20.0), self.px(64.0))
        }
        .round();

        // Keep the view inside the map where the map is bigger than the view.
        let me = self.actor_pos(app, g.player);
        let focus = self.cam.unwrap_or((me.0 + 0.5, me.1 + 0.5));
        let clamp_axis = |c: f32, view_px: f32, size: i32| {
            let half = view_px / cell / 2.0;
            let size = size as f32;
            if size <= half * 2.0 {
                size / 2.0
            } else {
                c.clamp(half - 0.5, size - half + 0.5)
            }
        };
        let cam = (
            clamp_axis(focus.0, area.w, map.w()),
            clamp_axis(focus.1, area.h, map.h()),
        );
        let geom = MapGeom { area, cell, cam };
        self.map = Some(geom);

        let cols = (area.w / cell / 2.0).ceil() as i32 + 1;
        let rows = (area.h / cell / 2.0).ceil() as i32 + 1;
        let (cx, cy) = (cam.0.floor() as i32, cam.1.floor() as i32);
        let player_centre = (me.0 + 0.5, me.1 + 0.5);
        let pal = self.pal;

        // A faint grid of address marks, so the unknown is not dead black.
        for y in cy - rows..=cy + rows {
            for x in cx - cols..=cx + cols {
                if map.in_bounds(Pos::new(x, y)) && !map.is_seen(Pos::new(x, y)) {
                    let (px, py) = geom.centre(x as f32, y as f32);
                    let s = (cell * 0.06).max(1.0);
                    self.c
                        .rect(Area::new(px - s / 2.0, py - s / 2.0, s, s), pal.fg.a(0.07));
                }
            }
        }

        // Tiles.
        for y in cy - rows..=cy + rows {
            for x in cx - cols..=cx + cols {
                let p = Pos::new(x, y);
                if !map.is_seen(p) {
                    continue;
                }
                let lit = map.is_visible(p);
                let brightness = if lit {
                    let d = ((x as f32 + 0.5 - player_centre.0).powi(2)
                        + (y as f32 + 0.5 - player_centre.1).powi(2))
                    .sqrt();
                    0.52 + 0.48
                        * (1.0 - d / (FOV_RADIUS as f32 + 2.0))
                            .clamp(0.0, 1.0)
                            .powf(0.6)
                } else {
                    0.22
                };
                let (px, py) = geom.centre(x as f32, y as f32);
                let tile = Area::new(px - cell / 2.0, py - cell / 2.0, cell, cell);
                self.draw_tile(app, p, tile, brightness, lit);
            }
        }

        // Loot.
        for pickup in g.pickups.iter().filter(|k| map.is_visible(k.pos)) {
            let (px, py) = geom.centre(pickup.pos.x as f32, pickup.pos.y as f32);
            let colour = Rgba::rgb(pal.raw.loot(pickup.loot));
            let bob =
                (self.time * 2.2 + noise(pickup.pos.x, pickup.pos.y, 3) * 6.0).sin() * cell * 0.04;
            self.c.glow(px, py + bob, cell * 0.75, colour.a(0.30));
            self.loot_icon(pickup.loot, px, py + bob, cell * 0.27, colour.lighten(0.15));
        }

        self.draw_aim(app, geom);
        self.draw_effects_under(app, geom);

        // Processes, the player last so that nothing covers it.
        let mut seen: Vec<&Entity> = g
            .entities
            .iter()
            .filter(|e| e.is_kernel() || map.is_visible(e.pos))
            .collect();
        seen.sort_by_key(|e| (e.is_player(), e.is_kernel(), e.pid));
        let target = g
            .oom_target()
            .map(|e| e.pid)
            .filter(|_| g.rules.pressure && g.pressure() >= KSWAPD_ON);
        for e in seen {
            self.draw_entity(app, e, geom, target == Some(e.pid));
        }

        self.draw_effects_over(app, geom);
        self.draw_atmosphere(app, area);
    }

    fn draw_tile(&mut self, app: &App, p: Pos, a: Area, b: f32, lit: bool) {
        let pal = self.pal;
        let map = &app.game().map;
        let cell = a.w;
        let gap = (cell * 0.05).max(1.0);
        let inner = a.inset(gap / 2.0);
        let floor = pal.bg.mix(pal.dim, 0.13 + 0.33 * b);
        let floor_edge = pal.fg.a(0.03 + 0.07 * b);
        match map.tiles[p] {
            Tile::Wall => {
                // A raised block seen from slightly in front: a lit top
                // face, and a darker front face where floor lies below it.
                let top = pal.bg.mix(pal.dim, 0.22 + 0.50 * b);
                self.c.rect(a, top);
                let above = Pos::new(p.x, p.y - 1);
                if !(map.is_seen(above) && map.tiles[above] == Tile::Wall) {
                    self.c.rect(
                        Area::new(a.x, a.y, a.w, (cell * 0.08).max(1.0)),
                        top.lighten(0.20 * b),
                    );
                }
                let below = Pos::new(p.x, p.y + 1);
                if map.in_bounds(below) && map.is_seen(below) && map.tiles[below] != Tile::Wall {
                    let face = (cell * 0.34).round();
                    self.c.rect(
                        Area::new(a.x, a.bottom() - face, a.w, face),
                        pal.bg.mix(pal.faint, 0.30 + 0.55 * b),
                    );
                    self.c.rect(
                        Area::new(a.x, a.bottom() - face, a.w, (cell * 0.05).max(1.0)),
                        pal.bg.a(0.35),
                    );
                }
            }
            Tile::Floor => {
                self.c.round_rect(inner, cell * 0.14, floor);
                self.c
                    .round_rect_stroke(inner.inset(0.5), cell * 0.14, 1.0, floor_edge);
                if map.is_locked(p) {
                    // Pinned pages wear teal corners.
                    let c = pal.teal.a(0.35 + 0.5 * b);
                    let l = cell * 0.22;
                    let w = (cell * 0.06).max(1.0);
                    for (sx, sy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                        let (x, y) = (inner.x + sx * (inner.w - l), inner.y + sy * (inner.h - w));
                        self.c.rect(Area::new(x, y, l, w), c);
                        let (x, y) = (inner.x + sx * (inner.w - w), inner.y + sy * (inner.h - l));
                        self.c.rect(Area::new(x, y, w, l), c);
                    }
                }
            }
            Tile::Void => {
                // Reclaimed: a hole with a little static in it.
                self.c.round_rect_stroke(
                    inner.inset(cell * 0.08),
                    cell * 0.1,
                    1.0,
                    pal.warn.a(0.05 + 0.10 * b),
                );
                let frame = (self.time * 5.0) as i32;
                for i in 0..3 {
                    let n = noise(p.x * 7 + i, p.y * 13, frame / (2 + i));
                    if n > 0.55 {
                        let x = a.x + noise(p.x, p.y + i, frame) * (cell - 3.0);
                        let y = a.y + noise(p.x + i, p.y, frame + 9) * (cell - 3.0);
                        let s = (cell * 0.07).max(1.5);
                        self.c.rect(
                            Area::new(x, y, s, s),
                            pal.warn.a((n - 0.5) * 0.5 * (0.3 + b)),
                        );
                    }
                }
            }
            Tile::Exit => {
                self.c.round_rect(inner, cell * 0.14, floor);
                let pulse = (self.time * 2.4).sin() * 0.5 + 0.5;
                let colour = pal.warn;
                if lit {
                    self.c
                        .glow(a.cx(), a.cy(), cell * (1.0 + 0.3 * pulse), colour.a(0.30));
                }
                self.c.ring(
                    a.cx(),
                    a.cy(),
                    cell * (0.30 + 0.08 * pulse),
                    (cell * 0.06).max(1.5),
                    colour.a(0.5 + 0.4 * b),
                );
                self.exit_icon(
                    a.cx(),
                    a.cy(),
                    cell * 0.34,
                    colour.lighten(0.4).a(0.5 + 0.5 * b),
                    self.time,
                );
            }
            Tile::Gate => {
                self.c
                    .round_rect(inner, cell * 0.14, pal.bg.mix(pal.bad, 0.18 * b));
                let colour = pal.bad.a(0.5 + 0.5 * b);
                self.c
                    .ring(a.cx(), a.cy(), cell * 0.34, (cell * 0.06).max(1.5), colour);
                let w = (cell * 0.07).max(1.5);
                for i in -1..=1 {
                    let x = a.cx() + i as f32 * cell * 0.16 - w / 2.0;
                    self.c
                        .rect(Area::new(x, a.cy() - cell * 0.24, w, cell * 0.48), colour);
                }
            }
            Tile::Plt => {
                self.c.round_rect(inner, cell * 0.14, floor);
                let colour = pal.violet;
                let spin = self.time * 0.9;
                let r = cell * 0.30;
                let pts: Vec<(f32, f32)> = (0..4)
                    .map(|i| {
                        let ang = spin + i as f32 * std::f32::consts::FRAC_PI_2;
                        (a.cx() + r * ang.cos(), a.cy() + r * ang.sin())
                    })
                    .collect();
                if lit {
                    self.c.glow(a.cx(), a.cy(), cell * 0.9, colour.a(0.25));
                }
                self.c.poly(&pts, colour.a(0.25 + 0.35 * b));
                self.c.circle(
                    a.cx(),
                    a.cy(),
                    cell * 0.08,
                    colour.lighten(0.6).a(0.5 + 0.5 * b),
                );
            }
        }
    }

    /// How big a process is drawn: its radius, as a share of a cell, grows
    /// with the memory it holds, so the biggest thing in view looks it.
    fn orb_radius(rss: i32) -> f32 {
        (0.25 + 0.034 * (rss.max(0) as f32).sqrt()).clamp(0.3, 0.64)
    }

    fn draw_entity(&mut self, app: &App, e: &Entity, geom: MapGeom, oom_target: bool) {
        let pal = self.pal;
        let g = app.game();
        let cell = geom.cell;
        let at = self.actor_pos(app, e.pid);
        let (px, py) = geom.centre(at.0, at.1);
        let colour = Rgba::rgb(pal.raw.entity(e.kind, e.puppet > 0));
        let asleep = !e.awake && !e.is_friend();
        let vivid = if asleep { 0.55 } else { 1.0 };

        if e.kind == Kind::OomKiller {
            // Not a process: a red reticle that turns as it hunts.
            let pulse = (self.time * 6.0).sin() * 0.5 + 0.5;
            let r = cell * 0.46;
            if let Some(t) = g.oom_target() {
                let to = self.actor_pos(app, t.pid);
                let (tx, ty) = geom.centre(to.0, to.1);
                self.c.line(
                    px,
                    py,
                    tx,
                    ty,
                    (cell * 0.05).max(1.0),
                    pal.bad.a(0.18 + 0.2 * pulse),
                );
            }
            self.c
                .glow(px, py, cell * 1.8, pal.bad.a(0.45 + 0.2 * pulse));
            let pts: Vec<(f32, f32)> = (0..6)
                .map(|i| {
                    let ang = i as f32 * std::f32::consts::TAU / 6.0 + self.time * 0.6;
                    (px + r * ang.cos(), py + r * ang.sin())
                })
                .collect();
            self.c.poly(&pts, pal.bad.darken(0.25));
            for k in 0..3 {
                self.c.arc(
                    px,
                    py,
                    r * 1.35,
                    (cell * 0.07).max(1.5),
                    self.time * 0.9 + k as f32 / 3.0,
                    0.16,
                    pal.bad.lighten(0.2),
                );
            }
            self.kind_icon(
                Kind::OomKiller,
                px,
                py,
                cell * 0.5,
                Rgba::WHITE,
                IconCtx {
                    time: self.time,
                    ..IconCtx::default()
                },
            );
            return;
        }

        let r = cell * Self::orb_radius(e.rss);
        let is_boss = e.kind.is_boss();
        self.c.glow(
            px,
            py,
            r * if is_boss { 3.4 } else { 2.6 },
            colour.a(0.32 * vivid),
        );
        if e.is_player() {
            self.c.glow(px, py, cell * 4.5, colour.a(0.12));
        }
        // The body: dark core, bright rim, and the rim's lit part is how
        // much of its memory it still holds.
        self.c.circle(px, py, r, pal.bg.mix(colour, 0.30 * vivid));
        self.c.radial(
            px - r * 0.3,
            py - r * 0.35,
            r * 0.9,
            colour.lighten(0.4).a(0.35 * vivid),
            colour.a(0.0),
            BlendMode::SourceOver,
        );
        let rim = (cell * 0.075).max(1.5);
        self.c.ring(px, py, r, rim, colour.a(0.28 * vivid));
        let frac = if e.rss_max > 0 {
            e.rss.max(0) as f32 / e.rss_max as f32
        } else {
            0.0
        };
        self.c.arc(px, py, r, rim, 0.0, frac, colour.a(vivid));
        if is_boss {
            self.c
                .ring(px, py, r + rim * 1.8, (rim * 0.6).max(1.0), pal.bad.a(0.8));
        }
        if e.puppet > 0 {
            self.c.arc(
                px,
                py,
                r + rim * 1.6,
                (rim * 0.7).max(1.0),
                self.time * 0.5,
                0.7,
                pal.teal,
            );
        }
        // Its icon looks towards the player where that means something.
        let me = self.actor_pos(app, g.player);
        let (dx, dy) = (me.0 - at.0, me.1 - at.1);
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        let ctx = IconCtx {
            time: if asleep { 0.0 } else { self.time },
            aim: (dx / len, dy / len),
            phase: (g.tick % notsyncing_core::content::CRON_PERIOD) as f32
                / notsyncing_core::content::CRON_PERIOD as f32,
            seed: (e.pid % 97) as f32 / 97.0,
        };
        self.kind_icon(
            e.kind,
            px,
            py,
            r,
            colour.lighten(0.72).a(0.55 + 0.45 * vivid),
            ctx,
        );
        if asleep {
            // Asleep: a few bubbles drifting up.
            for i in 0..3 {
                let f = i as f32;
                self.c.circle(
                    px + r * (0.75 + 0.22 * f),
                    py - r * (0.75 + 0.3 * f),
                    (cell * (0.035 + 0.02 * f)).max(1.0),
                    pal.dim.a(0.9),
                );
            }
        }
        if oom_target {
            // The mark of whoever the OOM killer would take.
            for k in 0..4 {
                self.c.arc(
                    px,
                    py,
                    r + rim * 3.2,
                    (rim * 0.8).max(1.5),
                    self.time * 0.25 + k as f32 * 0.25,
                    0.1,
                    pal.bad,
                );
            }
        }
    }

    fn draw_aim(&mut self, app: &App, geom: MapGeom) {
        let Some((_, cursor, targets)) = app.aim() else {
            return;
        };
        let pal = self.pal;
        let cell = geom.cell;
        for t in &targets {
            let (px, py) = geom.centre(t.x as f32, t.y as f32);
            let a = Area::new(px - cell / 2.0, py - cell / 2.0, cell, cell).inset(cell * 0.06);
            self.c.round_rect(a, cell * 0.14, pal.accent.a(0.10));
            self.c
                .round_rect_stroke(a, cell * 0.14, 1.0, pal.accent.a(0.35));
        }
        let me = self.actor_pos(app, app.game().player);
        let (sx, sy) = geom.centre(me.0, me.1);
        let (px, py) = geom.centre(cursor.x as f32, cursor.y as f32);
        self.c
            .line(sx, sy, px, py, (cell * 0.05).max(1.0), pal.accent.a(0.35));
        let pulse = (self.time * 7.0).sin() * 0.5 + 0.5;
        let a = Area::new(px - cell / 2.0, py - cell / 2.0, cell, cell).inset(-cell * 0.04 * pulse);
        self.c.round_rect(a, cell * 0.18, pal.accent.a(0.14));
        self.c
            .round_rect_stroke(a, cell * 0.18, (cell * 0.08).max(2.0), pal.accent);
    }

    fn draw_effects_under(&mut self, app: &App, geom: MapGeom) {
        let pal = self.pal;
        let cell = geom.cell;
        for e in app.effects() {
            let p = 1.0 - e.ttl_ms as f32 / e.life_ms.max(1) as f32;
            let (px, py) = geom.centre(e.pos.x as f32, e.pos.y as f32);
            if e.kind == EffectKind::Dissolve {
                // The page crumbles: it shrinks, and bits of it drift off.
                let s = cell * 0.9 * (1.0 - p);
                self.c.round_rect(
                    Area::new(px - s / 2.0, py - s / 2.0, s, s),
                    s * 0.15,
                    pal.warn.a(0.55 * (1.0 - p)),
                );
                for i in 0..5 {
                    let ang = noise(e.pos.x, e.pos.y, i) * std::f32::consts::TAU;
                    let d = cell * (0.2 + 0.9 * p) * (0.5 + noise(e.pos.y, i, e.pos.x));
                    let b = (cell * 0.12 * (1.0 - p)).max(1.0);
                    self.c.rect(
                        Area::new(
                            px + ang.cos() * d - b / 2.0,
                            py + ang.sin() * d - b / 2.0,
                            b,
                            b,
                        ),
                        pal.warn.a(0.8 * (1.0 - p)),
                    );
                }
            }
        }
    }

    fn draw_effects_over(&mut self, app: &App, geom: MapGeom) {
        let pal = self.pal;
        let cell = geom.cell;
        let visible = |p: Pos| app.game().map.is_visible(p);
        for e in app.effects() {
            let p = 1.0 - e.ttl_ms as f32 / e.life_ms.max(1) as f32;
            let (px, py) = geom.centre(e.pos.x as f32, e.pos.y as f32);
            match e.kind {
                EffectKind::Hit if visible(e.pos) => {
                    self.c
                        .glow(px, py, cell * (0.8 + p), Rgba::WHITE.a(0.55 * (1.0 - p)));
                    self.c.ring(
                        px,
                        py,
                        cell * (0.25 + 0.55 * p),
                        (cell * 0.09 * (1.0 - p)).max(1.0),
                        pal.bad.lighten(0.5).a(1.0 - p),
                    );
                }
                EffectKind::Spark => {
                    self.c.glow(
                        px,
                        py,
                        cell * (0.6 + 0.8 * p),
                        pal.accent.a(0.45 * (1.0 - p)),
                    );
                    self.c.ring(
                        px,
                        py,
                        cell * (0.2 + 0.6 * p),
                        (cell * 0.06).max(1.0),
                        pal.accent.a(1.0 - p),
                    );
                }
                EffectKind::Beam if visible(e.pos) => {
                    self.c
                        .glow(px, py, cell * 0.8, pal.accent.a(0.6 * (1.0 - p)));
                    self.c.circle(
                        px,
                        py,
                        cell * 0.13 * (1.0 - p * 0.5),
                        pal.accent.lighten(0.6).a(1.0 - p),
                    );
                }
                _ => {}
            }
        }
        // Numbers rising from where memory changed hands.
        let size = (cell * 0.42).round().max(self.font(12.0));
        for (i, f) in app.floaters().iter().enumerate() {
            if !visible(f.pos) {
                continue;
            }
            let p = 1.0 - f.ttl_ms as f32 / f.life_ms.max(1) as f32;
            let (px, py) = geom.centre(f.pos.x as f32, f.pos.y as f32);
            // Several on one cell fan out sideways rather than pile up.
            let px = px + (noise(i as i32, f.pos.x, f.pos.y) - 0.5) * cell * 0.9;
            let y = py - cell * (0.55 + 0.9 * p);
            let alpha = (1.0 - p * p).clamp(0.0, 1.0);
            let colour = Rgba::rgb(pal.raw.tone(f.tone));
            let top = y - size / 2.0;
            self.c.text_at(
                &f.text,
                px + 1.5,
                top + 1.5,
                size,
                Rgba::BLACK.a(0.7 * alpha),
                true,
                Align::Center,
            );
            self.c.text_at(
                &f.text,
                px,
                top,
                size,
                colour.lighten(0.25).a(alpha),
                true,
                Align::Center,
            );
        }
    }

    /// Darkened corners, and a red wash that rises with memory pressure.
    fn draw_atmosphere(&mut self, app: &App, area: Area) {
        let pal = self.pal;
        let g = app.game();
        let r = (area.w.powi(2) + area.h.powi(2)).sqrt() * 0.62;
        self.c.radial(
            area.cx(),
            area.cy(),
            r * 1.15,
            pal.bg.a(0.0),
            pal.bg.darken(0.6).a(0.5),
            BlendMode::SourceOver,
        );
        if !g.rules.pressure {
            return;
        }
        let pressure = g.pressure();
        if pressure >= PRESSURE_CRITICAL {
            let over = ((pressure - PRESSURE_CRITICAL) as f32
                / (OOM_ON - PRESSURE_CRITICAL) as f32)
                .clamp(0.0, 1.0);
            let pulse = (self.time * 3.0).sin() * 0.5 + 0.5;
            self.c.radial(
                area.cx(),
                area.cy(),
                r,
                pal.bad.a(0.0),
                pal.bad.a(0.10 + 0.14 * over + 0.06 * pulse),
                BlendMode::SourceOver,
            );
        }
        let hunted = g.oom_killer().is_some() && g.oom_target().is_some_and(|t| t.is_player());
        if hunted {
            let pulse = (self.time * 8.0).sin() * 0.5 + 0.5;
            let w = self.px(5.0);
            self.c.round_rect_stroke(
                area.inset(w),
                self.px(6.0),
                w,
                pal.bad.a(0.35 + 0.5 * pulse),
            );
        }
    }

    /// The line at the top of the map: what is being aimed, or where a
    /// replay has got to.
    fn draw_banner(&mut self, app: &App) {
        let Some(geom) = self.map else { return };
        let pal = self.pal;
        let text = if let Some((aim, _, _)) = app.aim() {
            Some((
                format!(
                    "{}: click a target, or aim and press Enter. Esc cancels",
                    app.aim_label(aim)
                ),
                pal.accent,
            ))
        } else if let (Screen::Replay, Some(r)) = (app.screen(), app.replay_status()) {
            let state = if r.index >= r.len {
                "END"
            } else if r.paused {
                "PAUSED"
            } else {
                "REPLAY"
            };
            Some((
                format!(
                    "{state}  {}/{}  {}ms per step   space pause, l step, k j speed, q exit",
                    r.index, r.len, r.step_ms
                ),
                pal.warn,
            ))
        } else {
            None
        };
        let size = self.font(13.0);
        let pad = self.px(10.0);
        if let Some((text, colour)) = text {
            let w = self.c.fonts.width(&text, size) + pad * 2.0;
            let a = Area::new(geom.area.cx() - w / 2.0, geom.area.y + pad, w, size + pad);
            self.c.round_rect(a, a.h / 2.0, pal.bg.a(0.88));
            self.c.round_rect_stroke(a, a.h / 2.0, 1.0, colour.a(0.8));
            self.c
                .text(&text, a.x + pad, a.y + pad / 2.0 - 1.0, size, colour, true);
        } else {
            // Where you are, quietly, in the corner.
            let g = app.game();
            let label = format!("{}  {:#010x}", g.region.title(), g.addr(g.player_pos()));
            self.c.text(
                &label,
                geom.area.x + pad * 1.4,
                geom.area.y + pad,
                size,
                pal.dim.a(0.9),
                false,
            );
        }
    }

    // ---- the heads-up display -----------------------------------------------------

    fn card_height(&self, app: &App) -> f32 {
        let g = app.game();
        let mut h = 152.0;
        if g.boss().is_some_and(|b| b.awake) {
            h += 24.0;
        }
        if !app.status_tags().is_empty() || app.oom_note().is_some() {
            h += 30.0;
        }
        self.px(h)
    }

    /// Who you are and how you are doing.
    fn draw_card(&mut self, app: &App, area: Area) {
        let pal = self.pal;
        let g = app.game();
        let p = g.player();
        let inner = self.panel(area, None);
        self.hit(area, Input::Sheet);
        let big = self.font(22.0);
        let small = self.font(12.0);
        let normal = self.font(13.0);

        let w = self.c.text(
            g.class.comm(),
            inner.x,
            inner.y - self.px(4.0),
            big,
            pal.accent,
            true,
        );
        self.c.text(
            &format!("pid {}", p.pid),
            inner.x + w + self.px(10.0),
            inner.y + self.px(5.0),
            small,
            pal.dim,
            false,
        );
        self.c.text_at(
            &format!("depth {}/{FINAL_DEPTH}", g.depth),
            inner.right(),
            inner.y - self.px(1.0),
            normal,
            pal.fg,
            true,
            Align::Right,
        );
        self.c.text_at(
            &format!("{}  up {}", g.region.name(), app.uptime()),
            inner.right(),
            inner.y + self.px(17.0),
            small,
            pal.dim,
            false,
            Align::Right,
        );

        let label_w = self.px(38.0);
        let value_w = self.px(74.0);
        let bar_h = self.px(9.0);
        let mut y = inner.y + self.px(42.0);
        let row = self.px(23.0);
        let mut gauge = |r: &mut Renderer,
                         label: &str,
                         frac: f32,
                         colour: Rgba,
                         value: String,
                         ticks: &[f32]| {
            r.c.text(label, inner.x, y, small, pal.dim, true);
            let bar = Area::new(
                inner.x + label_w,
                y + small * 0.42,
                inner.w - label_w - value_w,
                bar_h,
            );
            r.bar(bar, frac, colour, ticks);
            r.c.text_at(
                &value,
                inner.right(),
                y - 1.0,
                normal,
                colour,
                true,
                Align::Right,
            );
            y += row;
        };

        let health = if p.rss_max > 0 {
            p.rss.max(0) as f32 / p.rss_max as f32
        } else {
            0.0
        };
        let health_colour = if health <= 0.25 {
            pal.bad
        } else if health <= 0.5 {
            pal.warn
        } else {
            pal.good
        };
        gauge(
            self,
            "MEM",
            health,
            health_colour,
            format!("{}/{}M", p.rss.max(0), p.rss_max),
            &[],
        );
        if g.rules.pressure {
            let permille = g.pressure();
            let colour = if permille >= PRESSURE_CRITICAL {
                pal.bad
            } else if permille >= KSWAPD_ON {
                pal.warn
            } else {
                pal.good
            };
            gauge(
                self,
                "PRS",
                permille as f32 / 1000.0,
                colour,
                format!("{}%", permille / 10),
                &[0.6, 0.9],
            );
        }
        if let Some(boss) = g.boss().filter(|b| b.awake) {
            let frac = boss.rss.max(0) as f32 / boss.rss_max.max(1) as f32;
            gauge(
                self,
                "BOSS",
                frac,
                pal.bad,
                format!("{}M", boss.rss.max(0)),
                &[],
            );
        }

        // Quantum as pips: one per point.
        self.c.text("CPU", inner.x, y, small, pal.dim, true);
        let pips = Area::new(
            inner.x + label_w,
            y + small * 0.25,
            inner.w - label_w - value_w,
            self.px(12.0),
        );
        let gap = self.px(3.0);
        let pip_w = (pips.w - gap * (CPU_MAX - 1) as f32) / CPU_MAX as f32;
        for i in 0..CPU_MAX {
            let a = Area::new(pips.x + i as f32 * (pip_w + gap), pips.y, pip_w, pips.h);
            let colour = if i < g.cpu {
                pal.accent
            } else {
                pal.fg.a(0.08)
            };
            self.c.round_rect(a, self.px(2.5), colour);
        }
        self.c.text_at(
            &format!("{}/{CPU_MAX}", g.cpu),
            inner.right(),
            y - 1.0,
            normal,
            pal.accent,
            true,
            Align::Right,
        );
        y += row + self.px(2.0);

        // What is acting on you right now.
        let mut x = inner.x;
        if let Some((text, hunting, you)) = app.oom_note() {
            let colour = if you {
                pal.bad
            } else if hunting {
                pal.warn
            } else {
                pal.dim
            };
            x += self.chip(x, y, &text, colour, hunting && you) + self.px(6.0);
        }
        for tag in app.status_tags() {
            let colour = Rgba::rgb(pal.raw.tone(tag.tone));
            if x + self.px(60.0) > inner.right() {
                break;
            }
            x += self.chip(x, y, &tag.text, colour, tag.alarm) + self.px(6.0);
        }
    }

    /// Every process in view, biggest first, the way `top` would list them.
    fn draw_top(&mut self, app: &App, area: Area) {
        if area.h < self.px(60.0) {
            return;
        }
        let pal = self.pal;
        let g = app.game();
        let inner = self.panel(area, Some("top"));
        let small = self.font(11.0);
        let normal = self.font(13.0);
        let row_h = self.px(24.0);
        let res_x = inner.right() - self.px(58.0);
        let oom_x = inner.right();
        self.c.text_at(
            "RES",
            res_x,
            inner.y - small - self.px(6.0),
            small,
            pal.dim,
            true,
            Align::Right,
        );
        self.c.text_at(
            "OOM",
            oom_x,
            inner.y - small - self.px(6.0),
            small,
            pal.dim,
            true,
            Align::Right,
        );

        let target = g.oom_target().map(|e| e.pid).filter(|_| g.rules.pressure);
        let biggest = g.entities.iter().map(|e| e.rss).max().unwrap_or(1).max(1) as f32;
        let mut y = inner.y + self.px(2.0);
        for e in app.top_rows() {
            if y + row_h > inner.bottom() + 1.0 {
                break;
            }
            let colour = Rgba::rgb(pal.raw.entity(e.kind, e.puppet > 0));
            let marked = target == Some(e.pid);
            if marked {
                self.c.round_rect(
                    Area::new(
                        inner.x - self.px(6.0),
                        y - self.px(2.0),
                        inner.w + self.px(12.0),
                        row_h - self.px(2.0),
                    ),
                    self.px(5.0),
                    pal.bad.a(0.13),
                );
            }
            let cy = y + row_h / 2.0 - self.px(2.0);
            let r = self.px(9.5);
            self.c.circle(inner.x + r, cy, r, pal.bg.mix(colour, 0.35));
            self.c.ring(inner.x + r, cy, r, self.px(1.5), colour);
            self.kind_icon(
                e.kind,
                inner.x + r,
                cy,
                r,
                colour.lighten(0.6),
                IconCtx::default(),
            );
            let name = if e.is_player() {
                format!("{} (you)", g.comm(e))
            } else {
                g.comm(e).to_string()
            };
            self.c.text(
                &name,
                inner.x + r * 2.0 + self.px(8.0),
                y,
                normal,
                if e.is_player() {
                    pal.fg
                } else {
                    colour.lighten(0.2)
                },
                e.is_player(),
            );

            match g.oom_score(e) {
                Some(score) => {
                    // Memory relative to the biggest process on the floor.
                    let bar_w = self.px(54.0);
                    let bar = Area::new(
                        res_x - self.px(46.0) - bar_w,
                        y + normal * 0.5,
                        bar_w,
                        self.px(5.0),
                    );
                    self.bar(bar, e.rss.max(0) as f32 / biggest, colour.a(0.9), &[]);
                    self.c.text_at(
                        &format!("{}M", e.rss.max(0)),
                        res_x,
                        y,
                        normal,
                        pal.fg,
                        false,
                        Align::Right,
                    );
                    let oom_colour = if marked { pal.bad } else { pal.dim };
                    self.c.text_at(
                        &score.to_string(),
                        oom_x,
                        y,
                        normal,
                        oom_colour,
                        marked,
                        Align::Right,
                    );
                }
                None if e.is_kernel() => {
                    self.c
                        .text_at("kernel", oom_x, y, normal, pal.bad, true, Align::Right);
                }
                None => {
                    self.c.text_at(
                        &format!("{}M", e.rss.max(0)),
                        res_x,
                        y,
                        normal,
                        pal.fg,
                        false,
                        Align::Right,
                    );
                    self.c
                        .text_at("-", oom_x, y, normal, pal.dim, false, Align::Right);
                }
            }
            y += row_h;
        }
    }

    fn sys_height(&self, app: &App, width: f32) -> f32 {
        let cols = if width >= self.px(300.0) { 2 } else { 1 };
        let rows = app.game().learned.len().div_ceil(cols) as f32;
        self.px(40.0 + rows * 30.0 + 46.0)
    }

    /// The syscalls you know, as keys to press or click, and the fd table.
    fn draw_sys(&mut self, app: &App, area: Area) {
        let pal = self.pal;
        let g = app.game();
        let inner = self.panel(area, Some("syscalls"));
        let cols = if inner.w >= self.px(270.0) { 2 } else { 1 };
        let col_w = inner.w / cols as f32;
        let row_h = self.px(30.0);
        let key = self.px(24.0);
        let normal = self.font(13.0);
        let aiming = app.aim().map(|(aim, _, _)| aim);
        for (i, sys) in g.learned.iter().copied().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let a = Area::new(
                inner.x + col as f32 * col_w,
                inner.y + row as f32 * row_h,
                col_w - self.px(4.0),
                row_h - self.px(4.0),
            );
            if a.bottom() > inner.bottom() - self.px(36.0) {
                break;
            }
            let usable = app.can_call(sys);
            if aiming == Some(notsyncing_ui::Aim::Sys(sys)) {
                self.c
                    .round_rect(a.inset(-self.px(2.0)), self.px(6.0), pal.accent.a(0.18));
            }
            self.keycap(a.x, a.y, key, &sys.key().to_string(), usable);
            let colour = if usable { pal.fg } else { pal.dim.a(0.7) };
            self.c.text(
                sys.name(),
                a.x + key + self.px(8.0),
                a.y + self.px(3.0),
                normal,
                colour,
                false,
            );
            let cost = g.cost_of(sys, None);
            if cost > 0 {
                self.c.text_at(
                    &cost.to_string(),
                    a.right() - self.px(4.0),
                    a.y + self.px(3.0),
                    normal,
                    if usable { pal.accent } else { pal.faint },
                    true,
                    Align::Right,
                );
            }
            self.hit(a, Input::Sys(sys));
        }

        // The file descriptor table along the bottom.
        let slot_w = inner.w / FD_SLOTS as f32;
        let y = inner.bottom() - self.px(28.0);
        for slot in 0..FD_SLOTS {
            let a = Area::new(
                inner.x + slot as f32 * slot_w,
                y,
                slot_w - self.px(6.0),
                self.px(28.0),
            );
            let number = (slot + FD_BASE).to_string();
            match g.fds[slot] {
                Some(item) => {
                    self.c.round_rect(a, self.px(6.0), pal.warn.a(0.13));
                    self.c
                        .round_rect_stroke(a.inset(0.5), self.px(6.0), 1.0, pal.warn.a(0.7));
                    self.c.text(
                        &number,
                        a.x + self.px(7.0),
                        a.y + self.px(5.0),
                        normal,
                        pal.warn,
                        true,
                    );
                    self.c.text(
                        item.short(),
                        a.x + self.px(22.0),
                        a.y + self.px(5.0),
                        normal,
                        pal.fg,
                        false,
                    );
                }
                None => {
                    self.c
                        .round_rect_stroke(a.inset(0.5), self.px(6.0), 1.0, pal.faint.a(0.7));
                    self.c.text(
                        &number,
                        a.x + self.px(7.0),
                        a.y + self.px(5.0),
                        normal,
                        pal.faint,
                        true,
                    );
                }
            }
            self.hit(a, Input::Fd(slot as u8));
        }
    }

    /// The newest lines of the log, the latest brightest.
    fn draw_log(&mut self, app: &App, area: Area) {
        let pal = self.pal;
        let inner = self.panel(area, Some("dmesg"));
        let size = self.font(13.0);
        let line_h = (size * 1.5).round();
        let stamp_w = self.c.fonts.width("[00000.000] ", size);
        let stamps = inner.w > self.px(520.0);
        let text_x = inner.x + if stamps { stamp_w } else { 0.0 };
        let cols = self.c.chars_in(inner.right() - text_x, size).max(8);
        let rows = (inner.h / line_h).floor() as usize;

        // Wrap from the newest line back until the panel is full.
        let mut lines: Vec<(Option<String>, String, Tone, usize)> = Vec::new();
        for (age, l) in app.log_lines().rev().enumerate() {
            if lines.len() >= rows {
                break;
            }
            let chunks = crate::wrap(&l.text, cols);
            for (i, chunk) in chunks.into_iter().enumerate().rev() {
                lines.push(((i == 0).then(|| l.stamp.clone()), chunk, l.tone, age));
            }
        }
        lines.truncate(rows);
        let mut y = inner.bottom() - line_h;
        for (stamp, text, tone, age) in lines {
            let fade = (1.0 - age as f32 * 0.09).clamp(0.45, 1.0);
            if let (true, Some(stamp)) = (stamps, stamp) {
                self.c
                    .text(&stamp, inner.x, y, size, pal.dim.a(0.6 * fade), false);
            }
            let colour = Rgba::rgb(pal.raw.tone(tone));
            self.c
                .text(&text, text_x, y, size, colour.a(fade), tone == Tone::Tip);
            y -= line_h;
        }
        // A way to the help from anywhere.
        let help = Area::new(
            area.right() - self.px(64.0),
            area.y + self.px(8.0),
            self.px(54.0),
            self.px(20.0),
        );
        self.c.text_at(
            "? help",
            help.right(),
            help.y,
            self.font(11.0),
            pal.dim,
            true,
            Align::Right,
        );
        self.hit(help, Input::Help);
        // And to the menu, for a mouse or a thumb. Only in a run: elsewhere
        // Escape leaves the screen.
        if app.screen() != Screen::Play {
            return;
        }
        let menu = Area::new(help.x - self.px(84.0), help.y, self.px(74.0), self.px(20.0));
        self.c.text_at(
            "esc menu",
            menu.right(),
            menu.y,
            self.font(11.0),
            pal.dim,
            true,
            Align::Right,
        );
        self.hit(menu, Input::Cancel);
    }

    /// On tall screens the log, the process list and the syscalls share one
    /// panel behind tabs.
    fn draw_tabbed(&mut self, app: &App, area: Area) {
        let pal = self.pal;
        let tab_h = self.px(34.0);
        let (tabs, body) = area.split_top(tab_h);
        let labels = ["dmesg", "top", "syscalls"];
        let panels = [Panel::Dmesg, Panel::Top, Panel::Sys];
        let tab_w = tabs.w / labels.len() as f32;
        for (i, label) in labels.into_iter().enumerate() {
            let a = Area::new(
                tabs.x + i as f32 * tab_w,
                tabs.y,
                tab_w - self.px(6.0),
                tab_h - self.px(6.0),
            );
            let active = app.panel() == panels[i];
            self.c.round_rect(
                a,
                self.px(7.0),
                if active { pal.accent.a(0.9) } else { pal.panel },
            );
            self.c.text_mid(
                label,
                a.cx(),
                a.cy(),
                self.font(13.0),
                if active { pal.bg } else { pal.dim },
                true,
            );
            self.hit(a, Input::Tab(i as u8));
        }
        match app.panel() {
            Panel::Dmesg => self.draw_log(app, body),
            Panel::Top => self.draw_top(app, body),
            Panel::Sys => self.draw_sys(app, body),
        }
    }
}
