//! Colours and glyphs.

use notsyncing_core::content::{KSWAPD_ON, PRESSURE_CRITICAL};
use notsyncing_core::{Kind, Loot};
use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, Serialize};

pub const WALL: char = '#';
pub const FLOOR: char = '\u{b7}'; // middle dot
pub const LOCKED_FLOOR: char = ':';
pub const VOID: char = '\u{2591}'; // light shade
pub const DISSOLVE: char = '\u{2592}'; // medium shade
pub const EXIT: char = '>';
pub const GATE: char = '=';
pub const PLT: char = '^';
pub const BEAM: char = '*';
/// Marks the OOM killer's pick in `top`.
pub const MARK: char = '\u{25ba}';

pub fn loot_glyph(loot: Loot) -> char {
    loot.glyph()
}

/// How a log line is coloured.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Bad,
    Kernel,
    Tip,
}

impl From<notsyncing_core::Level> for Tone {
    fn from(level: notsyncing_core::Level) -> Self {
        use notsyncing_core::Level;
        match level {
            Level::Info => Tone::Info,
            Level::Good => Tone::Good,
            Level::Warn => Tone::Warn,
            Level::Bad => Tone::Bad,
            Level::Kernel => Tone::Kernel,
        }
    }
}

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
pub enum ThemeId {
    #[default]
    Tokyo,
    Amber,
    Phosphor,
    Paper,
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [
        ThemeId::Tokyo,
        ThemeId::Amber,
        ThemeId::Phosphor,
        ThemeId::Paper,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ThemeId::Tokyo => "tokyo night",
            ThemeId::Amber => "amber crt",
            ThemeId::Phosphor => "green phosphor",
            ThemeId::Paper => "paper",
        }
    }

    pub fn next(self) -> ThemeId {
        let i = ThemeId::ALL.iter().position(|t| *t == self).unwrap_or(0);
        ThemeId::ALL[(i + 1) % ThemeId::ALL.len()]
    }

    pub fn theme(self) -> Theme {
        match self {
            ThemeId::Tokyo => TOKYO,
            ThemeId::Amber => mono((255, 176, 0), (255, 96, 48)),
            ThemeId::Phosphor => mono((80, 255, 120), (230, 255, 90)),
            ThemeId::Paper => PAPER,
        }
    }
}

/// Every colour the UI uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub dim: Color,
    pub faint: Color,
    pub accent: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
    pub violet: Color,
    pub teal: Color,
    wall_lit: (Color, Color),
    wall_dim: (Color, Color),
    floor_lit: Color,
    floor_dim: Color,
    void_lit: Color,
    void_dim: Color,
    flash_bg: Color,
    spark_bg: Color,
    target_bg: Color,
    alarm: (Color, Color),
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

const TOKYO: Theme = Theme {
    bg: rgb(13, 17, 23),
    fg: rgb(192, 202, 245),
    dim: rgb(86, 95, 137),
    faint: rgb(52, 59, 88),
    accent: rgb(0, 217, 255),
    good: rgb(158, 206, 106),
    warn: rgb(224, 175, 104),
    bad: rgb(247, 118, 142),
    violet: rgb(187, 154, 247),
    teal: rgb(115, 218, 202),
    wall_lit: (rgb(122, 132, 178), rgb(41, 46, 66)),
    wall_dim: (rgb(52, 59, 88), rgb(22, 24, 34)),
    floor_lit: rgb(86, 95, 137),
    floor_dim: rgb(40, 45, 66),
    void_lit: rgb(44, 50, 74),
    void_dim: rgb(28, 32, 48),
    flash_bg: rgb(120, 30, 50),
    spark_bg: rgb(20, 80, 100),
    target_bg: rgb(40, 52, 80),
    alarm: (rgb(255, 255, 255), rgb(190, 30, 60)),
};

const PAPER: Theme = Theme {
    bg: rgb(246, 242, 232),
    fg: rgb(48, 44, 40),
    dim: rgb(130, 122, 110),
    faint: rgb(196, 188, 172),
    accent: rgb(0, 110, 150),
    good: rgb(60, 130, 40),
    warn: rgb(170, 110, 0),
    bad: rgb(190, 40, 50),
    violet: rgb(120, 70, 170),
    teal: rgb(0, 130, 120),
    wall_lit: (rgb(90, 84, 74), rgb(210, 202, 186)),
    wall_dim: (rgb(170, 162, 146), rgb(230, 224, 210)),
    floor_lit: rgb(150, 142, 128),
    floor_dim: rgb(206, 198, 182),
    void_lit: rgb(190, 180, 160),
    void_dim: rgb(218, 210, 194),
    flash_bg: rgb(250, 170, 170),
    spark_bg: rgb(170, 220, 240),
    target_bg: rgb(220, 226, 200),
    alarm: (rgb(255, 255, 255), rgb(190, 40, 50)),
};

/// A single-hue theme: `base` at several brightnesses, with `hot` for
/// danger so that warnings still stand out.
fn mono(base: (u8, u8, u8), hot: (u8, u8, u8)) -> Theme {
    let shade = |pct: u16| {
        let s = |c: u8| (u16::from(c) * pct / 100) as u8;
        rgb(s(base.0), s(base.1), s(base.2))
    };
    let hot = rgb(hot.0, hot.1, hot.2);
    Theme {
        bg: rgb(8, 8, 6),
        fg: shade(82),
        dim: shade(48),
        faint: shade(26),
        accent: shade(100),
        good: shade(92),
        warn: shade(70),
        bad: hot,
        violet: shade(76),
        teal: shade(88),
        wall_lit: (shade(60), shade(18)),
        wall_dim: (shade(30), shade(9)),
        floor_lit: shade(42),
        floor_dim: shade(20),
        void_lit: shade(22),
        void_dim: shade(12),
        flash_bg: shade(45),
        spark_bg: shade(30),
        target_bg: shade(20),
        alarm: (rgb(8, 8, 6), hot),
    }
}

/// The theme's main colours as plain RGB, for views that do not draw with
/// terminal styles.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Palette {
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub dim: [u8; 3],
    pub faint: [u8; 3],
    pub accent: [u8; 3],
    pub good: [u8; 3],
    pub warn: [u8; 3],
    pub bad: [u8; 3],
    pub violet: [u8; 3],
    pub teal: [u8; 3],
}

fn rgb_of(colour: Color) -> [u8; 3] {
    match colour {
        Color::Rgb(r, g, b) => [r, g, b],
        _ => [128, 128, 128],
    }
}

impl Palette {
    pub fn tone(&self, tone: Tone) -> [u8; 3] {
        match tone {
            Tone::Info => self.fg,
            Tone::Good => self.good,
            Tone::Warn => self.warn,
            Tone::Bad => self.bad,
            Tone::Kernel => self.dim,
            Tone::Tip => self.accent,
        }
    }

    /// The colour a kind of process is drawn in.
    pub fn entity(&self, kind: Kind, traced: bool) -> [u8; 3] {
        if traced {
            return self.teal;
        }
        match kind {
            Kind::Player => self.accent,
            Kind::Child => self.teal,
            Kind::Orphan | Kind::ForkBomb => self.good,
            Kind::Leak | Kind::Mutex | Kind::Spinlock => self.violet,
            Kind::WildPointer | Kind::Race | Kind::Irq => self.bad,
            Kind::Daemon | Kind::Supervisor | Kind::Cron => self.warn,
            Kind::Zombie => self.dim,
            Kind::Scheduler | Kind::Watchdog | Kind::OomKiller => self.bad,
        }
    }

    pub fn loot(&self, loot: Loot) -> [u8; 3] {
        match loot {
            Loot::Pages(_) => self.teal,
            Loot::ManPage(_) => self.accent,
            Loot::Fd(_) => self.warn,
            Loot::Perk(_) => self.violet,
        }
    }
}

impl Theme {
    pub fn palette(&self) -> Palette {
        Palette {
            bg: rgb_of(self.bg),
            fg: rgb_of(self.fg),
            dim: rgb_of(self.dim),
            faint: rgb_of(self.faint),
            accent: rgb_of(self.accent),
            good: rgb_of(self.good),
            warn: rgb_of(self.warn),
            bad: rgb_of(self.bad),
            violet: rgb_of(self.violet),
            teal: rgb_of(self.teal),
        }
    }

    pub fn fg(&self, colour: Color) -> Style {
        Style::new().fg(colour).bg(self.bg)
    }

    pub fn base(&self) -> Style {
        self.fg(self.fg)
    }

    pub fn dim(&self) -> Style {
        self.fg(self.dim)
    }

    pub fn faint(&self) -> Style {
        self.fg(self.faint)
    }

    pub fn border(&self) -> Style {
        self.fg(self.faint)
    }

    pub fn accent(&self) -> Style {
        self.fg(self.accent)
    }

    pub fn title(&self) -> Style {
        self.fg(self.accent).add_modifier(Modifier::BOLD)
    }

    pub fn key(&self) -> Style {
        self.fg(self.accent).add_modifier(Modifier::BOLD)
    }

    /// A highlighted row or tab.
    pub fn selected(&self) -> Style {
        Style::new()
            .fg(self.bg)
            .bg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    /// The header row of a table.
    pub fn header(&self) -> Style {
        Style::new()
            .fg(self.bg)
            .bg(self.dim)
            .add_modifier(Modifier::BOLD)
    }

    /// Something that must not be missed.
    pub fn alarm(&self) -> Style {
        Style::new()
            .fg(self.alarm.0)
            .bg(self.alarm.1)
            .add_modifier(Modifier::BOLD)
    }

    pub fn wall(&self, lit: bool) -> Style {
        let (fg, bg) = if lit { self.wall_lit } else { self.wall_dim };
        Style::new().fg(fg).bg(bg)
    }

    pub fn floor(&self, lit: bool) -> Style {
        self.fg(if lit { self.floor_lit } else { self.floor_dim })
    }

    pub fn locked(&self, lit: bool) -> Style {
        let s = self.fg(self.teal);
        if lit {
            s
        } else {
            s.add_modifier(Modifier::DIM)
        }
    }

    pub fn void(&self, lit: bool) -> Style {
        self.fg(if lit { self.void_lit } else { self.void_dim })
    }

    pub fn exit(&self, lit: bool) -> Style {
        let s = self.fg(self.warn);
        if lit {
            s.add_modifier(Modifier::BOLD)
        } else {
            s.add_modifier(Modifier::DIM)
        }
    }

    pub fn gate(&self, lit: bool) -> Style {
        let s = self.fg(self.bad);
        if lit {
            s.add_modifier(Modifier::BOLD)
        } else {
            s.add_modifier(Modifier::DIM)
        }
    }

    pub fn plt(&self, lit: bool) -> Style {
        let s = self.fg(self.violet);
        if lit {
            s.add_modifier(Modifier::BOLD)
        } else {
            s.add_modifier(Modifier::DIM)
        }
    }

    pub fn loot(&self, loot: Loot) -> Style {
        let fg = match loot {
            Loot::Pages(_) => self.teal,
            Loot::ManPage(_) => self.accent,
            Loot::Fd(_) => self.warn,
            Loot::Perk(_) => self.violet,
        };
        self.fg(fg).add_modifier(Modifier::BOLD)
    }

    pub fn dissolve(&self) -> Style {
        self.fg(self.warn)
    }

    pub fn beam(&self) -> Style {
        self.fg(self.accent).add_modifier(Modifier::BOLD)
    }

    pub fn flash(&self, style: Style) -> Style {
        style.bg(self.flash_bg)
    }

    pub fn spark(&self, style: Style) -> Style {
        style.bg(self.spark_bg)
    }

    /// A cell the current aim could be fired at.
    pub fn target(&self, style: Style) -> Style {
        style.bg(self.target_bg)
    }

    /// The targeting cursor.
    pub fn cursor(&self, style: Style) -> Style {
        style
            .fg(self.bg)
            .bg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn entity(&self, kind: Kind, traced: bool) -> Style {
        if traced {
            return self
                .fg(self.teal)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        }
        let fg = match kind {
            Kind::Player => self.accent,
            Kind::Child => self.teal,
            Kind::Orphan | Kind::ForkBomb => self.good,
            Kind::Leak | Kind::Mutex | Kind::Spinlock => self.violet,
            Kind::WildPointer | Kind::Race | Kind::Irq => self.bad,
            Kind::Daemon | Kind::Supervisor | Kind::Cron => self.warn,
            Kind::Zombie => self.dim,
            Kind::Scheduler | Kind::Watchdog | Kind::OomKiller => return self.alarm(),
        };
        self.fg(fg).add_modifier(Modifier::BOLD)
    }

    pub fn tone(&self, tone: Tone) -> Style {
        match tone {
            Tone::Info => self.base(),
            Tone::Good => self.fg(self.good),
            Tone::Warn => self.fg(self.warn),
            Tone::Bad => self.fg(self.bad),
            Tone::Kernel => self.dim(),
            Tone::Tip => self.fg(self.accent).add_modifier(Modifier::ITALIC),
        }
    }

    /// Colour for memory pressure in permille.
    pub fn pressure(&self, permille: i32) -> Color {
        if permille >= PRESSURE_CRITICAL {
            self.bad
        } else if permille >= KSWAPD_ON {
            self.warn
        } else {
            self.good
        }
    }

    /// Colour for a health-like fraction: good when full, bad when nearly gone.
    pub fn gauge(&self, num: i32, den: i32) -> Color {
        if den <= 0 || num * 4 <= den {
            self.bad
        } else if num * 2 <= den {
            self.warn
        } else {
            self.good
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_cycle_and_differ() {
        let mut seen = vec![ThemeId::default()];
        let mut t = ThemeId::default();
        for _ in 1..ThemeId::ALL.len() {
            t = t.next();
            assert!(!seen.contains(&t));
            seen.push(t);
        }
        assert_eq!(t.next(), ThemeId::default());
        for (i, a) in ThemeId::ALL.iter().enumerate() {
            for b in &ThemeId::ALL[i + 1..] {
                assert_ne!(a.theme(), b.theme());
                assert_ne!(a.name(), b.name());
            }
        }
    }

    #[test]
    fn danger_is_distinguishable_in_every_theme() {
        for id in ThemeId::ALL {
            let t = id.theme();
            assert_ne!(t.bad, t.good, "{id:?}");
            assert_ne!(t.bad, t.fg, "{id:?}");
            assert_ne!(t.fg, t.bg, "{id:?}");
            assert_ne!(t.dim, t.bg, "{id:?}");
            assert_ne!(t.pressure(950), t.pressure(100), "{id:?}");
            assert_ne!(t.alarm().bg, Some(t.bg), "{id:?}");
        }
    }

    #[test]
    fn every_loot_kind_has_its_own_glyph() {
        use notsyncing_core::{FdItem, Perk, Syscall};
        let glyphs = [
            loot_glyph(Loot::Pages(1)),
            loot_glyph(Loot::ManPage(Syscall::Fork)),
            loot_glyph(Loot::Fd(FdItem::DevNull)),
            loot_glyph(Loot::Perk(Perk::Libfast)),
        ];
        for (i, a) in glyphs.iter().enumerate() {
            assert!(glyphs[i + 1..].iter().all(|b| a != b));
        }
    }
}
