//! Terminal frontend for Not Syncing.

mod storage;

use notsyncing_core::Dir;
use notsyncing_ui::{App, AppConfig, Input, buffer_text};
use ratatui::DefaultTerminal;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::Rect;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use storage::Storage;

const ACTIVE_FRAME: Duration = Duration::from_millis(33);
const IDLE_FRAME: Duration = Duration::from_millis(250);

const USAGE: &str = "\
notsyncing - a roguelike where you are a process in a dying kernel

USAGE:
    notsyncing [OPTIONS]

OPTIONS:
    --seed <N>        Seed for the first run (decimal or 0x hex). Default: from the clock.
    --replay <FILE>   Play back a recorded run. The last run is always saved
                      as last.replay in the data directory.
    --data-dir <DIR>  Where the profile and recordings are kept.
                      Default: the platform's per-user data directory.
    --no-save         Do not read or write the profile or any recording.
    --dump <WxH>      Do not open the terminal UI. Apply --keys, then print one
                      frame of that size as plain text and exit. Implies --no-save.
    --keys <KEYS>     Input script for --dump. Ordinary keys are typed as-is;
                      {enter} {esc} {tab} and {tap:X,Y} are also understood.
    --print-data-dir  Print the data directory and exit.
    -h, --help        Show this help.
    -V, --version     Show the version.
";

#[derive(Default)]
struct Args {
    seed: Option<u64>,
    replay: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    no_save: bool,
    dump: Option<(u16, u16)>,
    keys: String,
    print_data_dir: bool,
}

fn parse_seed(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

fn parse_size(s: &str) -> Option<(u16, u16)> {
    let (w, h) = s.split_once(['x', 'X'])?;
    let (w, h) = (w.parse().ok()?, h.parse().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

fn parse_args(mut argv: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut args = Args::default();
    while let Some(arg) = argv.next() {
        let mut value = |name: &str| argv.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("notsyncing {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--seed" => {
                let v = value("--seed")?;
                args.seed = Some(parse_seed(&v).ok_or(format!("invalid seed: {v}"))?);
            }
            "--replay" => args.replay = Some(PathBuf::from(value("--replay")?)),
            "--data-dir" => args.data_dir = Some(PathBuf::from(value("--data-dir")?)),
            "--no-save" => args.no_save = true,
            "--print-data-dir" => args.print_data_dir = true,
            "--dump" => {
                let v = value("--dump")?;
                args.dump = Some(parse_size(&v).ok_or(format!("invalid size: {v} (want WxH)"))?);
            }
            "--keys" => args.keys = value("--keys")?,
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(Some(args))
}

/// Parses a `--keys` script into inputs.
fn parse_keys(script: &str) -> Result<Vec<Input>, String> {
    let mut out = Vec::new();
    let mut chars = script.chars();
    while let Some(c) = chars.next() {
        if c != '{' {
            out.push(Input::from_char(c).ok_or(format!("no binding for key {c:?}"))?);
            continue;
        }
        let token: String = chars.by_ref().take_while(|c| *c != '}').collect();
        out.push(match token.as_str() {
            "enter" => Input::Confirm,
            "esc" => Input::Cancel,
            "tab" => Input::NextPanel,
            t => {
                let tap = t
                    .strip_prefix("tap:")
                    .and_then(|xy| xy.split_once(','))
                    .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
                let (x, y) = tap.ok_or(format!("unknown key token {{{t}}}"))?;
                Input::TapCell { x, y }
            }
        });
    }
    Ok(out)
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn clock_seed() -> u64 {
    notsyncing_core::rng::mix(now().as_nanos() as u64)
}

/// Days since 1970-01-01, UTC, so that everyone's daily run turns over at
/// the same moment.
fn today() -> u32 {
    (now().as_secs() / 86_400) as u32
}

fn translate(event: Event) -> Option<Input> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                Some(Input::ForceQuit)
            }
            KeyCode::Char(c) => Some(Input::from_char(c).unwrap_or(Input::Other)),
            KeyCode::Up => Some(Input::Move(Dir::N)),
            KeyCode::Down => Some(Input::Move(Dir::S)),
            KeyCode::Left => Some(Input::Move(Dir::W)),
            KeyCode::Right => Some(Input::Move(Dir::E)),
            KeyCode::Home => Some(Input::Move(Dir::NW)),
            KeyCode::PageUp => Some(Input::Move(Dir::NE)),
            KeyCode::End => Some(Input::Move(Dir::SW)),
            KeyCode::PageDown => Some(Input::Move(Dir::SE)),
            KeyCode::Enter => Some(Input::Confirm),
            KeyCode::Esc => Some(Input::Cancel),
            KeyCode::Tab => Some(Input::NextPanel),
            KeyCode::F(1) => Some(Input::Help),
            KeyCode::Backspace | KeyCode::Delete | KeyCode::Insert | KeyCode::F(_) => {
                Some(Input::Other)
            }
            _ => None,
        },
        Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
            Some(Input::TapCell {
                x: m.column,
                y: m.row,
            })
        }
        _ => None,
    }
}

/// Writes out whatever the app wants kept. Failures are reported once and
/// do not stop the game.
fn persist(app: &mut App, storage: &mut Storage) {
    if let Some(profile) = app.take_save() {
        storage.save_profile(&profile);
    }
    if let Some(replay) = app.take_replay() {
        storage.save_replay(&replay);
    }
}

fn run(terminal: &mut DefaultTerminal, app: &mut App, storage: &mut Storage) -> io::Result<()> {
    let mut last = Instant::now();
    loop {
        terminal.draw(|frame| app.draw(frame))?;
        let wait = if app.is_animating() {
            ACTIVE_FRAME
        } else {
            IDLE_FRAME
        };
        if event::poll(wait)? {
            // Drain everything that is already queued before redrawing.
            loop {
                if let Some(input) = translate(event::read()?) {
                    app.input(input);
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        let now = Instant::now();
        app.tick(now.duration_since(last).as_millis().min(1000) as u32);
        last = now;
        persist(app, storage);
        if app.should_quit() {
            return Ok(());
        }
    }
}

/// Plays a key script without a terminal and prints the resulting frame.
fn dump(app: &mut App, (w, h): (u16, u16), keys: &str) -> Result<(), String> {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    // Draw once first so that taps can be resolved against a layout.
    app.render(area, &mut buf);
    for input in parse_keys(keys)? {
        app.input(input);
        // Let tap-to-walk finish and animations settle before the next key.
        for _ in 0..400 {
            app.tick(50);
            if !app.is_animating() {
                break;
            }
        }
        buf.reset();
        app.render(area, &mut buf);
    }
    print!("{}", buffer_text(&buf));
    Ok(())
}

fn fail(message: String) -> ExitCode {
    eprintln!("notsyncing: {message}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => return fail(format!("{e}\nTry 'notsyncing --help'.")),
    };
    let dumping = args.dump.is_some();
    let dir = if args.no_save || dumping {
        None
    } else {
        args.data_dir.clone().or_else(storage::default_dir)
    };
    if args.print_data_dir {
        match args.data_dir.or_else(storage::default_dir) {
            Some(dir) => println!("{}", dir.display()),
            None => return fail("no data directory could be determined".to_string()),
        }
        return ExitCode::SUCCESS;
    }
    let mut storage = Storage::new(dir);

    let mut app = App::new(AppConfig {
        seed: args.seed.unwrap_or_else(clock_seed),
        // A dump must not depend on the day it is made.
        today: if dumping { 0 } else { today() },
        profile: storage.load_profile(),
    });
    if let Some(path) = &args.replay {
        let json = match std::fs::read_to_string(path) {
            Ok(json) => json,
            Err(e) => return fail(format!("{}: {e}", path.display())),
        };
        if let Err(e) = app.load_replay(&json) {
            return fail(format!("{}: {e}", path.display()));
        }
    }

    if let Some(size) = args.dump {
        return match dump(&mut app, size, &args.keys) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(e),
        };
    }
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        return fail("needs an interactive terminal (or use --dump)".to_string());
    }

    // ratatui::init installs a panic hook that restores the terminal and then
    // calls the one below, so mouse reporting is switched off on a panic too.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouseCapture);
        previous(info);
    }));

    let mut terminal = ratatui::init();
    let result = execute!(io::stdout(), EnableMouseCapture)
        .and_then(|()| run(&mut terminal, &mut app, &mut storage));
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    persist(&mut app, &mut storage);

    if let Some(problem) = storage.problem() {
        eprintln!("notsyncing: {problem}");
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("notsyncing: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notsyncing_core::Syscall;

    #[test]
    fn seeds_parse_as_decimal_or_hex() {
        assert_eq!(parse_seed("42"), Some(42));
        assert_eq!(parse_seed("0xff"), Some(255));
        assert_eq!(parse_seed("0XFF"), Some(255));
        assert_eq!(parse_seed("nope"), None);
        assert_eq!(parse_seed("-1"), None);
    }

    #[test]
    fn sizes_parse_and_reject_zero() {
        assert_eq!(parse_size("80x24"), Some((80, 24)));
        assert_eq!(parse_size("45X30"), Some((45, 30)));
        assert_eq!(parse_size("0x24"), None);
        assert_eq!(parse_size("80"), None);
    }

    #[test]
    fn key_scripts_mix_plain_keys_and_tokens() {
        assert_eq!(
            parse_keys("{enter}l.{tab}{tap:3,14}{esc}>f4").unwrap(),
            vec![
                Input::Confirm,
                Input::Move(Dir::E),
                Input::Wait,
                Input::NextPanel,
                Input::TapCell { x: 3, y: 14 },
                Input::Cancel,
                Input::Descend,
                Input::Sys(Syscall::Fork),
                Input::Fd(1),
            ]
        );
        assert!(parse_keys("{bogus}").is_err());
        assert!(parse_keys("{tap:1}").is_err());
        assert!(parse_keys("Z").is_err());
    }

    #[test]
    fn arguments_are_validated() {
        let parse = |a: &[&str]| parse_args(a.iter().map(|s| s.to_string()));
        let ok = parse(&[
            "--seed",
            "0x10",
            "--dump",
            "80x24",
            "--keys",
            "hj",
            "--no-save",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(
            (ok.seed, ok.dump, ok.keys.as_str(), ok.no_save),
            (Some(16), Some((80, 24)), "hj", true)
        );
        let ok = parse(&["--replay", "a.replay", "--data-dir", "/tmp/x"])
            .unwrap()
            .unwrap();
        assert_eq!(ok.replay, Some(PathBuf::from("a.replay")));
        assert_eq!(ok.data_dir, Some(PathBuf::from("/tmp/x")));
        assert!(parse(&["--seed"]).is_err());
        assert!(parse(&["--seed", "x"]).is_err());
        assert!(parse(&["--dump", "big"]).is_err());
        assert!(parse(&["--frobnicate"]).is_err());
    }

    #[test]
    fn dump_is_reproducible_for_a_seed() {
        let frame = |keys: &str| {
            let mut app = App::new(AppConfig {
                seed: 7,
                today: 0,
                profile: None,
            });
            let area = Rect::new(0, 0, 80, 24);
            let mut buf = Buffer::empty(area);
            for input in parse_keys(keys).unwrap() {
                app.input(input);
            }
            app.render(area, &mut buf);
            buffer_text(&buf)
        };
        assert_eq!(frame("{enter}llkk.."), frame("{enter}llkk.."));
        assert_ne!(frame("{enter}"), frame(""));
    }

    #[test]
    fn the_calendar_day_is_plausible() {
        // After 2025-01-01 and before 2100.
        assert!((20_089..47_482).contains(&today()));
    }
}
