//! Colours and glyphs.

use notsyncing_core::{Kind, Level};
use ratatui::style::{Color, Modifier, Style};

pub const BG: Color = Color::Rgb(13, 17, 23);
pub const FG: Color = Color::Rgb(192, 202, 245);
pub const DIM: Color = Color::Rgb(86, 95, 137);
pub const FAINT: Color = Color::Rgb(52, 59, 88);
pub const ACCENT: Color = Color::Rgb(0, 217, 255);
pub const GOOD: Color = Color::Rgb(158, 206, 106);
pub const WARN: Color = Color::Rgb(224, 175, 104);
pub const BAD: Color = Color::Rgb(247, 118, 142);
pub const VIOLET: Color = Color::Rgb(187, 154, 247);
pub const TEAL: Color = Color::Rgb(115, 218, 202);

const WALL_LIT_FG: Color = Color::Rgb(122, 132, 178);
const WALL_LIT_BG: Color = Color::Rgb(41, 46, 66);
const WALL_DIM_FG: Color = Color::Rgb(52, 59, 88);
const WALL_DIM_BG: Color = Color::Rgb(22, 24, 34);
const FLOOR_LIT_FG: Color = Color::Rgb(86, 95, 137);
const FLOOR_DIM_FG: Color = Color::Rgb(40, 45, 66);
const FLASH_BG: Color = Color::Rgb(120, 30, 50);
const SPARK_BG: Color = Color::Rgb(20, 80, 100);
const TARGET_BG: Color = Color::Rgb(40, 52, 80);
const VOID_LIT_FG: Color = Color::Rgb(44, 50, 74);
const VOID_DIM_FG: Color = Color::Rgb(28, 32, 48);

pub const WALL: char = '#';
pub const FLOOR: char = '\u{b7}'; // middle dot
pub const VOID: char = '\u{2591}'; // light shade
pub const DISSOLVE: char = '\u{2592}'; // medium shade
pub const EXIT: char = '>';
pub const PAGES: char = '+';

pub fn base() -> Style {
    Style::new().fg(FG).bg(BG)
}

pub fn dim() -> Style {
    Style::new().fg(DIM).bg(BG)
}

pub fn border() -> Style {
    Style::new().fg(FAINT).bg(BG)
}

pub fn title() -> Style {
    Style::new().fg(ACCENT).bg(BG).add_modifier(Modifier::BOLD)
}

pub fn wall(lit: bool) -> Style {
    if lit {
        Style::new().fg(WALL_LIT_FG).bg(WALL_LIT_BG)
    } else {
        Style::new().fg(WALL_DIM_FG).bg(WALL_DIM_BG)
    }
}

pub fn floor(lit: bool) -> Style {
    Style::new()
        .fg(if lit { FLOOR_LIT_FG } else { FLOOR_DIM_FG })
        .bg(BG)
}

pub fn exit(lit: bool) -> Style {
    let s = Style::new().fg(WARN).bg(BG);
    if lit {
        s.add_modifier(Modifier::BOLD)
    } else {
        s.add_modifier(Modifier::DIM)
    }
}

pub fn void(lit: bool) -> Style {
    Style::new()
        .fg(if lit { VOID_LIT_FG } else { VOID_DIM_FG })
        .bg(BG)
}

pub fn dissolve() -> Style {
    Style::new().fg(WARN).bg(BG)
}

pub fn spark(style: Style) -> Style {
    style.bg(SPARK_BG)
}

/// A cell the current syscall could be aimed at.
pub fn target(style: Style) -> Style {
    style.bg(TARGET_BG)
}

/// The targeting cursor.
pub fn cursor(style: Style) -> Style {
    style.fg(BG).bg(ACCENT).add_modifier(Modifier::BOLD)
}

pub fn pages() -> Style {
    Style::new().fg(TEAL).bg(BG)
}

pub fn entity(kind: Kind) -> Style {
    let fg = match kind {
        Kind::Player => ACCENT,
        Kind::Orphan => GOOD,
        Kind::Leak => VIOLET,
        Kind::WildPointer => BAD,
        Kind::Child => TEAL,
        Kind::OomKiller => {
            return Style::new()
                .fg(Color::Rgb(255, 255, 255))
                .bg(Color::Rgb(190, 30, 60))
                .add_modifier(Modifier::BOLD);
        }
    };
    Style::new().fg(fg).bg(BG).add_modifier(Modifier::BOLD)
}

pub fn flash(style: Style) -> Style {
    style.bg(FLASH_BG)
}

pub fn level(level: Level) -> Style {
    let fg = match level {
        Level::Info => FG,
        Level::Good => GOOD,
        Level::Warn => WARN,
        Level::Bad => BAD,
        Level::Kernel => DIM,
    };
    Style::new().fg(fg).bg(BG)
}

/// Colour for memory pressure in permille.
pub fn pressure(permille: i32) -> Color {
    use notsyncing_core::content::{KSWAPD_ON, PRESSURE_CRITICAL};
    if permille >= PRESSURE_CRITICAL {
        BAD
    } else if permille >= KSWAPD_ON {
        WARN
    } else {
        GOOD
    }
}

/// Colour for a health-like fraction: green when full, red when nearly gone.
pub fn gauge(num: i32, den: i32) -> Color {
    if den <= 0 || num * 4 <= den {
        BAD
    } else if num * 2 <= den {
        WARN
    } else {
        GOOD
    }
}
