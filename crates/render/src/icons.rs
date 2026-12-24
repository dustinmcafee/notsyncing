//! Vector icons: one distinct shape for every kind of process, pickup and
//! special tile, drawn from lines, arcs and polygons so they stay crisp at
//! any size.

use crate::Renderer;
use crate::canvas::{Area, Rgba};
use notsyncing_core::{Kind, Loot};
use std::f32::consts::{PI, TAU};

/// What an icon may want to know beyond its kind.
#[derive(Clone, Copy)]
pub(crate) struct IconCtx {
    /// Seconds, for the parts that move.
    pub time: f32,
    /// Unit vector towards whatever it is watching, if anything.
    pub aim: (f32, f32),
    /// A 0..1 progress value: how far a cron job is towards firing.
    pub phase: f32,
    /// Something that differs between two of the same kind, so that they do
    /// not animate in step.
    pub seed: f32,
}

impl Default for IconCtx {
    fn default() -> Self {
        IconCtx {
            time: 0.0,
            aim: (0.0, 1.0),
            phase: 0.0,
            seed: 0.0,
        }
    }
}

impl Renderer {
    /// Draws the icon for a kind of process, fitted inside radius `r`.
    pub(crate) fn kind_icon(
        &mut self,
        kind: Kind,
        cx: f32,
        cy: f32,
        r: f32,
        ink: Rgba,
        ctx: IconCtx,
    ) {
        let s = r * 0.62;
        let w = (s * 0.26).max(1.2);
        let at = |x: f32, y: f32| (cx + x * s, cy + y * s);
        let t = ctx.time + ctx.seed * 7.0;
        match kind {
            Kind::Player | Kind::Child => {
                // A shell prompt: a chevron and a cursor.
                self.c
                    .polyline(&[at(-0.85, -0.62), at(-0.15, 0.0), at(-0.85, 0.62)], w, ink);
                let blink = kind == Kind::Child || (ctx.time * 2.4).sin() > -0.3;
                if blink {
                    let (x, y) = at(0.05, 0.42);
                    self.c.rect(Area::new(x, y, s * 0.85, w), ink);
                }
            }
            Kind::Orphan => {
                // A small dart that never points the same way for long.
                let a = t * 2.2 + (t * 0.7).sin() * 1.5;
                let pts: Vec<(f32, f32)> = [0.0, 2.5, PI, -2.5]
                    .iter()
                    .zip([1.0, 0.75, 0.25, 0.75])
                    .map(|(da, len)| (cx + (a + da).cos() * s * len, cy + (a + da).sin() * s * len))
                    .collect();
                self.c.poly(&pts, ink);
            }
            Kind::Leak => {
                // A droplet, with a drip falling from it.
                let (bx, by) = at(0.0, 0.22);
                self.c.circle(bx, by, s * 0.6, ink);
                self.c
                    .poly(&[at(-0.52, -0.02), at(0.0, -1.0), at(0.52, -0.02)], ink);
                let fall = (t * 0.9).fract();
                let (dx, dy) = at(0.0, 0.95 + fall * 0.5);
                self.c
                    .circle(dx, dy, s * 0.14 * (1.0 - fall), ink.fade(1.0 - fall));
            }
            Kind::WildPointer => {
                // An arrow pointing somewhere it should not.
                self.c.line(
                    at(-0.72, 0.72).0,
                    at(-0.72, 0.72).1,
                    at(0.3, -0.3).0,
                    at(0.3, -0.3).1,
                    w,
                    ink,
                );
                self.c
                    .poly(&[at(0.85, -0.85), at(-0.05, -0.62), at(0.62, 0.05)], ink);
            }
            Kind::ForkBomb => {
                // A fork: one stem, two branches.
                self.c
                    .polyline(&[at(0.0, 0.9), at(0.0, 0.1), at(-0.65, -0.6)], w, ink);
                self.c.polyline(&[at(0.0, 0.1), at(0.65, -0.6)], w, ink);
                for x in [-0.65, 0.65] {
                    let (px, py) = at(x, -0.68);
                    self.c.circle(px, py, w * 0.95, ink);
                }
            }
            Kind::Race => {
                // Two of it, not quite in the same place.
                let shift = (t * 9.0).sin() * 0.22;
                for (dx, alpha) in [(-0.45 + shift, 0.45), (0.25 - shift, 1.0)] {
                    self.c.polyline(
                        &[at(dx - 0.3, -0.7), at(dx + 0.35, 0.0), at(dx - 0.3, 0.7)],
                        w,
                        ink.fade(alpha),
                    );
                }
            }
            Kind::Mutex => {
                // A padlock.
                let (x, y) = at(-0.62, -0.1);
                self.c
                    .round_rect(Area::new(x, y, s * 1.24, s * 0.9), s * 0.16, ink);
                let (ax, ay) = at(0.0, -0.1);
                self.c.arc(ax, ay, s * 0.42, w * 0.9, 0.75, 0.5, ink);
            }
            Kind::Daemon => {
                // A turret: a hexagonal base and a barrel that follows you.
                let pts: Vec<(f32, f32)> = (0..6)
                    .map(|i| {
                        let a = i as f32 * TAU / 6.0 + PI / 6.0;
                        (cx + a.cos() * s * 0.9, cy + a.sin() * s * 0.9)
                    })
                    .collect();
                let mut ring = pts.clone();
                ring.push(pts[0]);
                self.c.polyline(&ring, w * 0.8, ink);
                self.c.line(
                    cx,
                    cy,
                    cx + ctx.aim.0 * s * 1.05,
                    cy + ctx.aim.1 * s * 1.05,
                    w * 1.1,
                    ink,
                );
                self.c.circle(cx, cy, s * 0.3, ink);
            }
            Kind::Supervisor => {
                // A hub with its charges in orbit.
                self.c.circle(cx, cy, s * 0.36, ink);
                self.c
                    .ring(cx, cy, s * 0.82, (w * 0.4).max(1.0), ink.fade(0.45));
                for i in 0..3 {
                    let a = t * 1.3 + i as f32 * TAU / 3.0;
                    self.c.circle(
                        cx + a.cos() * s * 0.82,
                        cy + a.sin() * s * 0.82,
                        s * 0.2,
                        ink,
                    );
                }
            }
            Kind::Zombie => {
                // What is left: a broken outline with crossed-out eyes.
                for i in 0..5 {
                    self.c
                        .arc(cx, cy, s * 0.92, w * 0.7, i as f32 / 5.0 + 0.03, 0.12, ink);
                }
                for x in [-0.36, 0.36] {
                    let d = 0.2;
                    self.c.line(
                        at(x - d, -d).0,
                        at(x - d, -d - 0.05).1,
                        at(x + d, d).0,
                        at(x + d, d - 0.05).1,
                        w * 0.6,
                        ink,
                    );
                    self.c.line(
                        at(x + d, -d).0,
                        at(x + d, -d - 0.05).1,
                        at(x - d, d).0,
                        at(x - d, d - 0.05).1,
                        w * 0.6,
                        ink,
                    );
                }
            }
            Kind::Irq => {
                // A lightning bolt.
                self.c.poly(
                    &[
                        at(0.2, -1.0),
                        at(-0.6, 0.12),
                        at(-0.08, 0.12),
                        at(-0.25, 1.0),
                        at(0.6, -0.22),
                        at(0.08, -0.22),
                    ],
                    ink,
                );
            }
            Kind::Cron => {
                // A clock whose long hand shows how close the schedule is.
                self.c.ring(cx, cy, s * 0.88, w * 0.75, ink);
                for i in 0..4 {
                    let a = i as f32 * TAU / 4.0;
                    self.c.line(
                        cx + a.cos() * s * 0.62,
                        cy + a.sin() * s * 0.62,
                        cx + a.cos() * s * 0.74,
                        cy + a.sin() * s * 0.74,
                        w * 0.5,
                        ink,
                    );
                }
                let a = ctx.phase * TAU - PI / 2.0;
                self.c.line(
                    cx,
                    cy,
                    cx + a.cos() * s * 0.62,
                    cy + a.sin() * s * 0.62,
                    w * 0.7,
                    ink,
                );
                self.c.line(cx, cy, cx + s * 0.32, cy, w * 0.7, ink);
            }
            Kind::Spinlock => {
                // It spins. That is all it does.
                for i in 0..3 {
                    self.c
                        .arc(cx, cy, s * 0.8, w * 1.1, t * 1.6 + i as f32 / 3.0, 0.2, ink);
                }
                self.c.circle(cx, cy, s * 0.2, ink);
            }
            Kind::Scheduler => {
                // A gear, turning.
                let teeth = 8;
                let spin = t * 0.5;
                let mut pts = Vec::with_capacity(teeth * 4);
                for i in 0..teeth {
                    let base = spin + i as f32 * TAU / teeth as f32;
                    let half = TAU / teeth as f32 / 2.0;
                    for (da, rad) in [
                        (-half * 0.55, 0.72),
                        (-half * 0.35, 1.0),
                        (half * 0.35, 1.0),
                        (half * 0.55, 0.72),
                    ] {
                        pts.push((
                            cx + (base + da).cos() * s * rad,
                            cy + (base + da).sin() * s * rad,
                        ));
                    }
                }
                self.c.poly(&pts, ink);
                self.c.circle(cx, cy, s * 0.3, ink.darken(0.75));
            }
            Kind::Watchdog => {
                // An eye that follows you.
                let n = 12;
                let mut pts = Vec::with_capacity(n * 2 + 2);
                for i in 0..=n {
                    let u = i as f32 / n as f32;
                    pts.push(at(-1.0 + 2.0 * u, -0.62 * (PI * u).sin()));
                }
                for i in (0..=n).rev() {
                    let u = i as f32 / n as f32;
                    pts.push(at(-1.0 + 2.0 * u, 0.62 * (PI * u).sin()));
                }
                self.c.poly(&pts, ink);
                let (px, py) = (cx + ctx.aim.0 * s * 0.3, cy + ctx.aim.1 * s * 0.18);
                self.c.circle(px, py, s * 0.36, ink.darken(0.8));
                self.c.circle(px + s * 0.1, py - s * 0.1, s * 0.1, ink);
            }
            Kind::OomKiller => {
                // Cross-hairs.
                self.c.ring(cx, cy, s * 0.62, w * 0.7, ink);
                for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    self.c.line(
                        cx + dx * s * 0.3,
                        cy + dy * s * 0.3,
                        cx + dx * s * 1.05,
                        cy + dy * s * 1.05,
                        w * 0.7,
                        ink,
                    );
                }
                self.c.circle(cx, cy, s * 0.13, ink);
            }
        }
    }

    /// Draws the icon for a kind of pickup, fitted inside half-size `r`.
    pub(crate) fn loot_icon(&mut self, loot: Loot, cx: f32, cy: f32, r: f32, ink: Rgba) {
        let s = r;
        let w = (s * 0.18).max(1.2);
        let at = |x: f32, y: f32| (cx + x * s, cy + y * s);
        match loot {
            Loot::Pages(_) => {
                // A stack of pages.
                for (i, alpha) in [(0, 0.4), (1, 0.7), (2, 1.0)] {
                    let o = (i as f32 - 1.0) * 0.26;
                    let (x, y) = at(-0.55 + o, -0.55 - o);
                    self.c
                        .round_rect(Area::new(x, y, s * 1.1, s * 1.1), s * 0.18, ink.fade(alpha));
                }
            }
            Loot::ManPage(_) => {
                // A document with a folded corner.
                self.c.poly(
                    &[
                        at(-0.62, -0.85),
                        at(0.25, -0.85),
                        at(0.62, -0.48),
                        at(0.62, 0.85),
                        at(-0.62, 0.85),
                    ],
                    ink,
                );
                self.c.poly(
                    &[at(0.25, -0.85), at(0.62, -0.48), at(0.25, -0.48)],
                    ink.darken(0.45),
                );
                for y in [-0.15, 0.2, 0.55] {
                    let (x0, y0) = at(-0.38, y);
                    self.c.rect(
                        Area::new(x0, y0, s * 0.76, (w * 0.6).max(1.0)),
                        ink.darken(0.6),
                    );
                }
            }
            Loot::Fd(_) => {
                // A chip with pins: a handle on a device.
                let (x, y) = at(-0.5, -0.5);
                self.c.round_rect(Area::new(x, y, s, s), s * 0.14, ink);
                for i in 0..3 {
                    let o = -0.3 + i as f32 * 0.3;
                    for (x0, x1) in [(-0.9, -0.5), (0.5, 0.9)] {
                        self.c.line(
                            at(x0, o).0,
                            at(x0, o).1,
                            at(x1, o).0,
                            at(x1, o).1,
                            w * 0.7,
                            ink,
                        );
                    }
                }
                self.c.circle(cx, cy, s * 0.16, ink.darken(0.6));
            }
            Loot::Perk(_) => {
                // A cut gem.
                let outer: Vec<(f32, f32)> = (0..6)
                    .map(|i| {
                        let a = i as f32 * TAU / 6.0 - PI / 2.0;
                        (cx + a.cos() * s * 0.9, cy + a.sin() * s * 0.9)
                    })
                    .collect();
                self.c.poly(&outer, ink);
                let inner: Vec<(f32, f32)> = (0..6)
                    .map(|i| {
                        let a = i as f32 * TAU / 6.0 - PI / 2.0;
                        (cx + a.cos() * s * 0.45, cy + a.sin() * s * 0.45)
                    })
                    .collect();
                self.c.poly(&inner, ink.lighten(0.5));
                for (o, i) in outer.iter().zip(&inner) {
                    self.c
                        .line(o.0, o.1, i.0, i.1, (w * 0.4).max(1.0), ink.darken(0.4));
                }
            }
        }
    }

    /// Two chevrons pointing down: the way to the next floor.
    pub(crate) fn exit_icon(&mut self, cx: f32, cy: f32, r: f32, ink: Rgba, time: f32) {
        let w = (r * 0.22).max(1.5);
        let bob = (time * 3.0).sin() * r * 0.08;
        for dy in [-0.3, 0.3] {
            let y = cy + dy * r + bob;
            self.c.polyline(
                &[
                    (cx - r * 0.5, y - r * 0.22),
                    (cx, y + r * 0.22),
                    (cx + r * 0.5, y - r * 0.22),
                ],
                w,
                ink,
            );
        }
    }
}
