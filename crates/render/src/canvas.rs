//! A small drawing toolkit over a pixel buffer: shapes, glow and text.

use fontdue::{Font, FontSettings};
use std::collections::HashMap;
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

static REGULAR: &[u8] = include_bytes!("../assets/NotoSansMono-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../assets/NotoSansMono-Bold.ttf");

/// A colour with straight (not premultiplied) alpha.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub const WHITE: Rgba = Rgba {
        r: 255,
        g: 255,
        b: 255,
        a: 1.0,
    };
    pub const BLACK: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 1.0,
    };

    pub const fn rgb(c: [u8; 3]) -> Rgba {
        Rgba {
            r: c[0],
            g: c[1],
            b: c[2],
            a: 1.0,
        }
    }

    /// The same colour at a different opacity.
    pub fn a(self, alpha: f32) -> Rgba {
        Rgba {
            a: alpha.clamp(0.0, 1.0),
            ..self
        }
    }

    /// Scales this colour's own opacity.
    pub fn fade(self, by: f32) -> Rgba {
        self.a(self.a * by)
    }

    /// Blends towards `other`: 0 is this colour, 1 is the other.
    pub fn mix(self, other: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Rgba {
            r: lerp(self.r, other.r),
            g: lerp(self.g, other.g),
            b: lerp(self.b, other.b),
            a: self.a + (other.a - self.a) * t,
        }
    }

    pub fn lighten(self, t: f32) -> Rgba {
        self.mix(Rgba::WHITE.a(self.a), t)
    }

    pub fn darken(self, t: f32) -> Rgba {
        self.mix(Rgba::BLACK.a(self.a), t)
    }

    fn sk(self) -> Color {
        Color::from_rgba8(
            self.r,
            self.g,
            self.b,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }
}

/// A rectangle in pixels.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Area {
        Area { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }

    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    /// Shrunk by `d` on every side.
    pub fn inset(&self, d: f32) -> Area {
        Area::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }

    /// The top `h` pixels and what is left below them.
    pub fn split_top(&self, h: f32) -> (Area, Area) {
        let h = h.min(self.h);
        (
            Area::new(self.x, self.y, self.w, h),
            Area::new(self.x, self.y + h, self.w, self.h - h),
        )
    }

    /// The bottom `h` pixels and what is left above them.
    pub fn split_bottom(&self, h: f32) -> (Area, Area) {
        let h = h.min(self.h);
        (
            Area::new(self.x, self.bottom() - h, self.w, h),
            Area::new(self.x, self.y, self.w, self.h - h),
        )
    }

    /// The right `w` pixels and what is left of them.
    pub fn split_right(&self, w: f32) -> (Area, Area) {
        let w = w.min(self.w);
        (
            Area::new(self.right() - w, self.y, w, self.h),
            Area::new(self.x, self.y, self.w - w, self.h),
        )
    }

    /// A `w` by `h` area centred in this one, shrunk to fit.
    pub fn centered(&self, w: f32, h: f32) -> Area {
        let (w, h) = (w.min(self.w), h.min(self.h));
        Area::new(
            self.x + (self.w - w) / 2.0,
            self.y + (self.h - h) / 2.0,
            w,
            h,
        )
    }
}

struct Glyph {
    width: usize,
    height: usize,
    /// Offset of the bitmap's left edge from the pen position.
    xmin: i32,
    /// Offset of the bitmap's bottom edge from the baseline.
    ymin: i32,
    coverage: Vec<u8>,
}

/// The two faces of the bundled font and a cache of rasterised glyphs.
pub struct Fonts {
    regular: Font,
    bold: Font,
    cache: HashMap<(char, u32, bool), Glyph>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    pub fn new() -> Self {
        let load = |bytes: &'static [u8]| {
            Font::from_bytes(bytes, FontSettings::default()).expect("the bundled font is valid")
        };
        Fonts {
            regular: load(REGULAR),
            bold: load(BOLD),
            cache: HashMap::new(),
        }
    }

    fn face(&self, bold: bool) -> &Font {
        if bold { &self.bold } else { &self.regular }
    }

    /// The width of one character: the font is monospaced.
    pub fn advance(&self, size: f32) -> f32 {
        self.regular.metrics('M', size).advance_width
    }

    pub fn width(&self, text: &str, size: f32) -> f32 {
        self.advance(size) * text.chars().count() as f32
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&self, size: f32) -> f32 {
        self.regular
            .horizontal_line_metrics(size)
            .map_or(size * 0.8, |m| m.ascent)
    }

    /// The height of the capital letters, for centring text vertically.
    pub fn cap_height(&self, size: f32) -> f32 {
        self.regular.metrics('H', size).height as f32
    }

    fn glyph(&mut self, ch: char, size: f32, bold: bool) -> &Glyph {
        let key = (ch, (size * 4.0).round() as u32, bold);
        if !self.cache.contains_key(&key) {
            let (m, coverage) = self.face(bold).rasterize(ch, size);
            let glyph = Glyph {
                width: m.width,
                height: m.height,
                xmin: m.xmin,
                ymin: m.ymin,
                coverage,
            };
            // Keep the cache from growing without bound across many sizes.
            if self.cache.len() > 4000 {
                self.cache.clear();
            }
            self.cache.insert(key, glyph);
        }
        &self.cache[&key]
    }
}

/// How text is placed relative to the point given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas {
    pub pm: Pixmap,
    pub fonts: Fonts,
}

/// Strokes this thin or thinner take the rasteriser's hairline path, which
/// has a debug assertion that some of our shapes trip. Nothing we draw
/// needs to be thinner.
const MIN_STROKE: f32 = 1.1;

fn stroke(width: f32, cap: LineCap) -> Stroke {
    Stroke {
        width: width.max(MIN_STROKE),
        line_cap: cap,
        line_join: tiny_skia::LineJoin::Round,
        ..Stroke::default()
    }
}

fn solid(colour: Rgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(colour.sk());
    paint.anti_alias = true;
    paint
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas {
            pm: Pixmap::new(w.max(1), h.max(1)).expect("a non-empty canvas"),
            fonts: Fonts::new(),
        }
    }

    /// Makes the canvas this size, keeping the font cache.
    pub fn resize(&mut self, w: u32, h: u32) {
        if self.pm.width() != w.max(1) || self.pm.height() != h.max(1) {
            self.pm = Pixmap::new(w.max(1), h.max(1)).expect("a non-empty canvas");
        }
    }

    pub fn w(&self) -> f32 {
        self.pm.width() as f32
    }

    pub fn h(&self) -> f32 {
        self.pm.height() as f32
    }

    pub fn area(&self) -> Area {
        Area::new(0.0, 0.0, self.w(), self.h())
    }

    pub fn clear(&mut self, colour: Rgba) {
        self.pm.fill(colour.sk());
    }

    pub fn rect(&mut self, a: Area, colour: Rgba) {
        let mut paint = solid(colour);
        // A sliver has no whole pixels for the anti-aliased filler to fill,
        // which it treats as a bug. Snap slivers to the pixel grid instead.
        let a = if a.w < 2.0 || a.h < 2.0 {
            paint.anti_alias = false;
            Area::new(
                a.x.round(),
                a.y.round(),
                a.w.round().max(1.0),
                a.h.round().max(1.0),
            )
        } else {
            a
        };
        if let Some(rect) = Rect::from_xywh(a.x, a.y, a.w, a.h) {
            self.pm.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    fn round_path(a: Area, radius: f32) -> Option<tiny_skia::Path> {
        if a.w <= 0.0 || a.h <= 0.0 {
            return None;
        }
        let r = radius.min(a.w / 2.0).min(a.h / 2.0).max(0.0);
        let (x0, y0, x1, y1) = (a.x, a.y, a.right(), a.bottom());
        let mut pb = PathBuilder::new();
        pb.move_to(x0 + r, y0);
        pb.line_to(x1 - r, y0);
        pb.quad_to(x1, y0, x1, y0 + r);
        pb.line_to(x1, y1 - r);
        pb.quad_to(x1, y1, x1 - r, y1);
        pb.line_to(x0 + r, y1);
        pb.quad_to(x0, y1, x0, y1 - r);
        pb.line_to(x0, y0 + r);
        pb.quad_to(x0, y0, x0 + r, y0);
        pb.close();
        pb.finish()
    }

    pub fn round_rect(&mut self, a: Area, radius: f32, colour: Rgba) {
        if let Some(path) = Self::round_path(a, radius) {
            self.pm.fill_path(
                &path,
                &solid(colour),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn round_rect_stroke(&mut self, a: Area, radius: f32, width: f32, colour: Rgba) {
        if let Some(path) = Self::round_path(a, radius) {
            let stroke = stroke(width, LineCap::Butt);
            self.pm
                .stroke_path(&path, &solid(colour), &stroke, Transform::identity(), None);
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, colour: Rgba) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
            self.pm.fill_path(
                &path,
                &solid(colour),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, width: f32, colour: Rgba) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
            let stroke = stroke(width, LineCap::Butt);
            self.pm
                .stroke_path(&path, &solid(colour), &stroke, Transform::identity(), None);
        }
    }

    /// Part of a ring. Angles are in turns, clockwise from the top.
    #[allow(clippy::too_many_arguments)] // A drawing call: each argument is one obvious thing.
    pub fn arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        width: f32,
        start: f32,
        sweep: f32,
        colour: Rgba,
    ) {
        let sweep = sweep.clamp(0.0, 1.0);
        if sweep <= 0.0 {
            return;
        }
        let steps = ((sweep * 48.0).ceil() as usize).max(2);
        let mut pb = PathBuilder::new();
        for i in 0..=steps {
            let turn = start + sweep * i as f32 / steps as f32;
            let angle = (turn - 0.25) * std::f32::consts::TAU;
            let (x, y) = (cx + r * angle.cos(), cy + r * angle.sin());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(path) = pb.finish() {
            let stroke = stroke(width, LineCap::Round);
            self.pm
                .stroke_path(&path, &solid(colour), &stroke, Transform::identity(), None);
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, colour: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            let stroke = stroke(width, LineCap::Round);
            self.pm
                .stroke_path(&path, &solid(colour), &stroke, Transform::identity(), None);
        }
    }

    /// A line through several points, with rounded ends and corners.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, colour: Rgba) {
        let Some((&(x, y), rest)) = points.split_first() else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.move_to(x, y);
        for &(x, y) in rest {
            pb.line_to(x, y);
        }
        if let Some(path) = pb.finish() {
            let stroke = stroke(width, LineCap::Round);
            self.pm
                .stroke_path(&path, &solid(colour), &stroke, Transform::identity(), None);
        }
    }

    /// A filled polygon.
    pub fn poly(&mut self, points: &[(f32, f32)], colour: Rgba) {
        let Some((&(x, y), rest)) = points.split_first() else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.move_to(x, y);
        for &(x, y) in rest {
            pb.line_to(x, y);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            self.pm.fill_path(
                &path,
                &solid(colour),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    /// A soft light: `colour` at the centre fading to nothing at `r`, added
    /// to what is already there.
    pub fn glow(&mut self, cx: f32, cy: f32, r: f32, colour: Rgba) {
        self.radial(cx, cy, r, colour, colour.a(0.0), BlendMode::Plus);
    }

    /// A radial gradient from `inner` at the centre to `outer` at `r`.
    pub fn radial(&mut self, cx: f32, cy: f32, r: f32, inner: Rgba, outer: Rgba, blend: BlendMode) {
        let r = r.max(0.5);
        let centre = Point::from_xy(cx, cy);
        let stops = vec![
            GradientStop::new(0.0, inner.sk()),
            GradientStop::new(1.0, outer.sk()),
        ];
        let Some(shader) = RadialGradient::new(
            centre,
            centre,
            r,
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        // The edge of the square is fully transparent, so it needs no smoothing.
        let paint = Paint {
            shader,
            anti_alias: false,
            blend_mode: blend,
            ..Paint::default()
        };
        if let Some(rect) = Rect::from_xywh(cx - r, cy - r, r * 2.0, r * 2.0) {
            self.pm.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    /// Draws text with its top-left corner at `(x, y)`. Returns the width.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, colour: Rgba, bold: bool) -> f32 {
        let advance = self.fonts.advance(size);
        let baseline = (y + self.fonts.ascent(size)).round() as i32;
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let alpha = colour.a.clamp(0.0, 1.0);
        let mut pen = x;
        for ch in text.chars() {
            if ch != ' ' {
                let glyph = self.fonts.glyph(ch, size, bold);
                let gx = pen.round() as i32 + glyph.xmin;
                let gy = baseline - glyph.ymin - glyph.height as i32;
                let (gw, gh) = (glyph.width as i32, glyph.height as i32);
                // The cache borrow ends here: copy what the blit needs.
                let coverage: &[u8] = &glyph.coverage;
                let data = self.pm.data_mut();
                for row in 0..gh {
                    let py = gy + row;
                    if py < 0 || py >= h {
                        continue;
                    }
                    for col in 0..gw {
                        let px = gx + col;
                        if px < 0 || px >= w {
                            continue;
                        }
                        let cov = f32::from(coverage[(row * gw + col) as usize]) / 255.0 * alpha;
                        if cov <= 0.0 {
                            continue;
                        }
                        let i = ((py * w + px) * 4) as usize;
                        let inv = 1.0 - cov;
                        // The buffer is premultiplied; so is the source once
                        // scaled by its coverage.
                        data[i] =
                            (f32::from(colour.r) * cov + f32::from(data[i]) * inv).round() as u8;
                        data[i + 1] = (f32::from(colour.g) * cov + f32::from(data[i + 1]) * inv)
                            .round() as u8;
                        data[i + 2] = (f32::from(colour.b) * cov + f32::from(data[i + 2]) * inv)
                            .round() as u8;
                        data[i + 3] = (255.0 * cov + f32::from(data[i + 3]) * inv).round() as u8;
                    }
                }
            }
            pen += advance;
        }
        pen - x
    }

    /// Draws text aligned about `x`, with its top at `y`.
    #[allow(clippy::too_many_arguments)] // A drawing call: each argument is one obvious thing.
    pub fn text_at(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        colour: Rgba,
        bold: bool,
        align: Align,
    ) {
        let w = self.fonts.width(text, size);
        let x = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        self.text(text, x, y, size, colour, bold);
    }

    /// Draws text centred on a point both ways, by the height of its capitals.
    pub fn text_mid(&mut self, text: &str, cx: f32, cy: f32, size: f32, colour: Rgba, bold: bool) {
        let top = cy + self.fonts.cap_height(size) / 2.0 - self.fonts.ascent(size);
        self.text_at(text, cx, top, size, colour, bold, Align::Center);
    }

    /// How many characters of this size fit in `width` pixels.
    pub fn chars_in(&self, width: f32, size: f32) -> usize {
        (width / self.fonts.advance(size)).floor().max(0.0) as usize
    }

    /// The pixels as opaque `0x00RRGGBB` words, the layout a window surface
    /// wants.
    pub fn to_xrgb(&self, out: &mut [u32]) {
        for (dst, px) in out.iter_mut().zip(self.pm.data().chunks_exact(4)) {
            *dst = (u32::from(px[0]) << 16) | (u32::from(px[1]) << 8) | u32::from(px[2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(c: &Canvas, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * c.pm.width() + x) * 4) as usize;
        c.pm.data()[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn shapes_land_where_they_are_asked_to() {
        let mut c = Canvas::new(64, 64);
        c.clear(Rgba::BLACK);
        c.rect(Area::new(10.0, 10.0, 20.0, 20.0), Rgba::rgb([255, 0, 0]));
        assert_eq!(px(&c, 15, 15), [255, 0, 0, 255]);
        assert_eq!(px(&c, 40, 40), [0, 0, 0, 255]);
        c.circle(48.0, 48.0, 8.0, Rgba::rgb([0, 255, 0]));
        assert_eq!(px(&c, 48, 48), [0, 255, 0, 255]);
        assert_eq!(
            px(&c, 58, 58),
            [0, 0, 0, 255],
            "outside the circle's corner"
        );
        // Half-transparent white over black is mid grey.
        c.rect(Area::new(0.0, 0.0, 4.0, 4.0), Rgba::WHITE.a(0.5));
        let p = px(&c, 1, 1);
        assert!((120..=135).contains(&p[0]), "{p:?}");
    }

    #[test]
    fn glow_adds_light_and_fades_outwards() {
        let mut c = Canvas::new(64, 64);
        c.clear(Rgba::rgb([10, 10, 10]));
        c.glow(32.0, 32.0, 20.0, Rgba::rgb([0, 200, 255]).a(0.8));
        let centre = px(&c, 32, 32);
        let mid = px(&c, 42, 32);
        let edge = px(&c, 60, 32);
        assert!(
            centre[2] > mid[2] && mid[2] > edge[2],
            "{centre:?} {mid:?} {edge:?}"
        );
        assert_eq!(edge, [10, 10, 10, 255], "nothing outside the radius");
    }

    #[test]
    fn text_is_drawn_measured_and_clipped() {
        let mut c = Canvas::new(120, 40);
        c.clear(Rgba::BLACK);
        let w = c.text("top", 4.0, 4.0, 20.0, Rgba::WHITE, true);
        assert!((w - c.fonts.width("top", 20.0)).abs() < 0.01);
        let lit = c.pm.data().chunks_exact(4).filter(|p| p[0] > 128).count();
        assert!(lit > 40, "only {lit} bright pixels");
        // Monospaced: every character is as wide as every other.
        assert_eq!(c.fonts.width("iii", 20.0), c.fonts.width("MMM", 20.0));
        // Drawing mostly off the canvas must not panic or wrap around.
        c.text(
            "clipped text that runs off the edge",
            100.0,
            30.0,
            24.0,
            Rgba::WHITE,
            false,
        );
        c.text("above", -30.0, -30.0, 24.0, Rgba::WHITE, false);
        assert_eq!(c.chars_in(c.fonts.advance(16.0) * 10.5, 16.0), 10);
    }

    #[test]
    fn the_bundled_font_has_every_glyph_the_game_uses() {
        let fonts = Fonts::new();
        for ch in "@&oL*frmDSZic0QWK+?$~#>=^:.,-_/[]()%!<>|ABCxyz0189\u{b7}\u{25ba}".chars() {
            for face in [&fonts.regular, &fonts.bold] {
                assert_ne!(face.lookup_glyph_index(ch), 0, "missing {ch:?}");
            }
        }
    }

    #[test]
    fn areas_split_and_nest() {
        let a = Area::new(0.0, 0.0, 100.0, 60.0);
        let (top, rest) = a.split_top(20.0);
        assert_eq!((top.h, rest.y, rest.h), (20.0, 20.0, 40.0));
        let (right, left) = a.split_right(30.0);
        assert_eq!((right.x, left.w), (70.0, 70.0));
        let (bottom, above) = a.split_bottom(999.0);
        assert_eq!(
            (bottom.h, above.h),
            (60.0, 0.0),
            "a split never exceeds what there is"
        );
        assert_eq!(a.inset(10.0), Area::new(10.0, 10.0, 80.0, 40.0));
        assert_eq!(a.centered(50.0, 20.0), Area::new(25.0, 20.0, 50.0, 20.0));
        assert!(a.contains(99.9, 59.9) && !a.contains(100.0, 10.0));
    }

    #[test]
    fn colours_mix_and_fade() {
        let red = Rgba::rgb([200, 0, 0]);
        assert_eq!(
            red.mix(Rgba::rgb([0, 0, 200]), 0.5),
            Rgba {
                r: 100,
                g: 0,
                b: 100,
                a: 1.0
            }
        );
        assert_eq!(red.a(0.5).fade(0.5).a, 0.25);
        assert_eq!(red.a(7.0).a, 1.0);
        assert!(red.lighten(0.5).g > 100 && red.darken(0.5).r < 110);
    }

    #[test]
    fn frames_convert_to_window_pixels() {
        let mut c = Canvas::new(2, 1);
        c.clear(Rgba::rgb([0x12, 0x34, 0x56]));
        let mut out = [0u32; 2];
        c.to_xrgb(&mut out);
        assert_eq!(out, [0x0012_3456, 0x0012_3456]);
    }
}
