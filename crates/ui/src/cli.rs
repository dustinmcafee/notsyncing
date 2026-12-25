//! Command-line handling shared by the frontends that have a command line.

use crate::input::Input;
use std::path::PathBuf;

/// Options common to the terminal and desktop binaries. Each uses the ones
/// that apply to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub seed: Option<u64>,
    pub replay: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub no_save: bool,
    /// Desktop: do not open a sound device.
    pub mute: bool,
    pub print_data_dir: bool,
    /// Input script to play before a dump or screenshot.
    pub keys: String,
    /// Terminal: print one frame of this many cells as text and exit.
    pub dump: Option<(u16, u16)>,
    /// Desktop: write one frame to this PNG file and exit.
    pub screenshot: Option<PathBuf>,
    /// Desktop: window or screenshot size in pixels.
    pub size: Option<(u32, u32)>,
    pub fullscreen: bool,
}

/// What the command line asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parsed {
    Run(Args),
    Help,
    Version,
}

pub fn parse_seed(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// The largest window or screenshot that can be asked for, in pixels a side.
pub const MAX_SIZE: u32 = 8192;

/// The largest text frame that can be asked for, in cells a side.
pub const MAX_DUMP: u16 = 1000;

/// Parses `WxH` into two positive numbers.
pub fn parse_size<T: std::str::FromStr + PartialOrd + Default>(s: &str) -> Option<(T, T)> {
    let (w, h) = s.split_once(['x', 'X'])?;
    let (w, h): (T, T) = (w.parse().ok()?, h.parse().ok()?);
    (w > T::default() && h > T::default()).then_some((w, h))
}

pub fn parse_args(mut argv: impl Iterator<Item = String>) -> Result<Parsed, String> {
    let mut args = Args::default();
    while let Some(arg) = argv.next() {
        let mut value = |name: &str| argv.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "--seed" => {
                let v = value("--seed")?;
                args.seed = Some(parse_seed(&v).ok_or(format!("invalid seed: {v}"))?);
            }
            "--replay" => args.replay = Some(PathBuf::from(value("--replay")?)),
            "--data-dir" => args.data_dir = Some(PathBuf::from(value("--data-dir")?)),
            "--no-save" => args.no_save = true,
            "--mute" => args.mute = true,
            "--print-data-dir" => args.print_data_dir = true,
            "--fullscreen" => args.fullscreen = true,
            "--keys" => args.keys = value("--keys")?,
            "--dump" => {
                let v = value("--dump")?;
                let size: (u16, u16) =
                    parse_size(&v).ok_or(format!("invalid size: {v} (want WxH)"))?;
                if size.0 > MAX_DUMP || size.1 > MAX_DUMP {
                    return Err(format!("invalid size: {v} (at most {MAX_DUMP}x{MAX_DUMP})"));
                }
                args.dump = Some(size);
            }
            "--size" => {
                let v = value("--size")?;
                let size: (u32, u32) =
                    parse_size(&v).ok_or(format!("invalid size: {v} (want WxH)"))?;
                if size.0 > MAX_SIZE || size.1 > MAX_SIZE {
                    return Err(format!("invalid size: {v} (at most {MAX_SIZE}x{MAX_SIZE})"));
                }
                args.size = Some(size);
            }
            "--screenshot" => args.screenshot = Some(PathBuf::from(value("--screenshot")?)),
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(Parsed::Run(args))
}

/// Parses a `--keys` script into inputs. Ordinary keys are typed as they
/// are; `{enter}`, `{esc}`, `{tab}`, `{tap:X,Y}` and `{cell:X,Y}` are also
/// understood.
pub fn parse_keys(script: &str) -> Result<Vec<Input>, String> {
    let mut out = Vec::new();
    let mut chars = script.chars();
    while let Some(c) = chars.next() {
        if c != '{' {
            out.push(Input::from_char(c).ok_or(format!("no binding for key {c:?}"))?);
            continue;
        }
        let token: String = chars.by_ref().take_while(|c| *c != '}').collect();
        let pair = |prefix: &str| -> Option<(i32, i32)> {
            let (x, y) = token.strip_prefix(prefix)?.split_once(',')?;
            Some((x.parse().ok()?, y.parse().ok()?))
        };
        out.push(match token.as_str() {
            "enter" => Input::Confirm,
            "esc" => Input::Cancel,
            "tab" => Input::NextPanel,
            _ => {
                if let Some((x, y)) = pair("tap:") {
                    let (x, y) = (u16::try_from(x), u16::try_from(y));
                    match (x, y) {
                        (Ok(x), Ok(y)) => Input::TapCell { x, y },
                        _ => return Err(format!("bad tap position in {{{token}}}")),
                    }
                } else if let Some((x, y)) = pair("cell:") {
                    Input::MapCell { x, y }
                } else {
                    return Err(format!("unknown key token {{{token}}}"));
                }
            }
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notsyncing_core::{Dir, Syscall};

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
        assert_eq!(parse_size::<u16>("80x24"), Some((80, 24)));
        assert_eq!(parse_size::<u32>("1280X800"), Some((1280, 800)));
        assert_eq!(parse_size::<u16>("0x24"), None);
        assert_eq!(parse_size::<u16>("80"), None);
        assert_eq!(parse_size::<u16>("99999x1"), None);
    }

    #[test]
    fn key_scripts_mix_plain_keys_and_tokens() {
        assert_eq!(
            parse_keys("{enter}l.{tab}{tap:3,14}{cell:-2,9}{esc}>f4").unwrap(),
            vec![
                Input::Confirm,
                Input::Move(Dir::E),
                Input::Wait,
                Input::NextPanel,
                Input::TapCell { x: 3, y: 14 },
                Input::MapCell { x: -2, y: 9 },
                Input::Cancel,
                Input::Descend,
                Input::Sys(Syscall::Fork),
                Input::Fd(1),
            ]
        );
        assert!(parse_keys("{bogus}").is_err());
        assert!(parse_keys("{tap:1}").is_err());
        assert!(parse_keys("{tap:-1,2}").is_err());
        assert!(parse_keys("Z").is_err());
    }

    #[test]
    fn arguments_are_validated() {
        let parse = |a: &[&str]| parse_args(a.iter().map(|s| s.to_string()));
        let Parsed::Run(ok) = parse(&[
            "--seed",
            "0x10",
            "--dump",
            "80x24",
            "--keys",
            "hj",
            "--no-save",
        ])
        .unwrap() else {
            panic!("expected a run");
        };
        assert_eq!(
            (ok.seed, ok.dump, ok.keys.as_str(), ok.no_save),
            (Some(16), Some((80, 24)), "hj", true)
        );
        let Parsed::Run(ok) = parse(&[
            "--replay",
            "a.replay",
            "--data-dir",
            "/tmp/x",
            "--size",
            "640x480",
            "--screenshot",
            "o.png",
            "--fullscreen",
        ])
        .unwrap() else {
            panic!("expected a run");
        };
        assert_eq!(ok.replay, Some(PathBuf::from("a.replay")));
        assert_eq!(ok.data_dir, Some(PathBuf::from("/tmp/x")));
        assert_eq!((ok.size, ok.fullscreen), (Some((640, 480)), true));
        assert_eq!(ok.screenshot, Some(PathBuf::from("o.png")));
        assert_eq!(parse(&["--help"]).unwrap(), Parsed::Help);
        assert_eq!(parse(&["-V"]).unwrap(), Parsed::Version);
        assert!(parse(&["--seed"]).is_err());
        assert!(parse(&["--seed", "x"]).is_err());
        assert!(parse(&["--dump", "big"]).is_err());
        // Sizes that could not be allocated are refused, not attempted.
        assert!(parse(&["--dump", "1001x10"]).is_err());
        assert!(parse(&["--dump", "1000x1000"]).is_ok());
        assert!(parse(&["--size", "8193x100"]).is_err());
        assert!(parse(&["--size", "100x999999"]).is_err());
        assert!(parse(&["--size", "8192x8192"]).is_ok());
        assert!(parse(&["--frobnicate"]).is_err());
    }
}
