//! What happened during a step. Frontends turn these into log lines and
//! animations; the simulation never waits on them.

use crate::content::{Kind, Region};
use crate::entity::{PLAYER_PID, Pid};
use crate::grid::Pos;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Moved {
        pid: Pid,
        from: Pos,
        to: Pos,
    },
    /// The player walked into something solid. No time passed.
    Bump {
        pos: Pos,
    },
    Hit {
        attacker: Pid,
        attacker_kind: Kind,
        target: Pid,
        target_kind: Kind,
        dmg: i32,
        pos: Pos,
    },
    Died {
        pid: Pid,
        kind: Kind,
        pos: Pos,
        freed: i32,
    },
    Woke {
        pid: Pid,
        kind: Kind,
        pos: Pos,
    },
    Teleported {
        pid: Pid,
        kind: Kind,
        from: Pos,
        to: Pos,
        addr: u32,
    },
    Picked {
        pos: Pos,
        pages: i32,
        rss: i32,
        rss_max: i32,
    },
    Descended {
        depth: u32,
        region: Region,
    },
    PlayerDied {
        by: Kind,
        by_pid: Pid,
    },
    Won,
}

/// How a log line should be coloured.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Good,
    Warn,
    Bad,
    Kernel,
}

impl Event {
    /// A `dmesg`-style line for this event, or `None` if it is not worth one.
    pub fn describe(&self) -> Option<(Level, String)> {
        Some(match *self {
            Event::Moved { .. } | Event::Bump { .. } => return None,
            Event::Hit {
                attacker_kind: Kind::Player,
                target,
                target_kind,
                dmg,
                ..
            } => (
                Level::Info,
                format!("you clobber {}[{target}] (-{dmg}M)", target_kind.comm()),
            ),
            Event::Hit {
                attacker,
                attacker_kind,
                target_kind: Kind::Player,
                dmg,
                ..
            } => (
                Level::Bad,
                format!(
                    "{}[{attacker}] clobbers you (-{dmg}M)",
                    attacker_kind.comm()
                ),
            ),
            Event::Hit {
                attacker,
                attacker_kind,
                target,
                target_kind,
                dmg,
                ..
            } => (
                Level::Info,
                format!(
                    "{}[{attacker}] clobbers {}[{target}] (-{dmg}M)",
                    attacker_kind.comm(),
                    target_kind.comm()
                ),
            ),
            Event::Died {
                pid, kind, freed, ..
            } => (
                Level::Good,
                format!("{}[{pid}] exited, {freed}M freed", kind.comm()),
            ),
            Event::Woke { pid, kind, .. } => (
                Level::Warn,
                format!("{}[{pid}]: woken by pid {PLAYER_PID}", kind.comm()),
            ),
            Event::Teleported {
                pid, kind, addr, ..
            } => (
                Level::Warn,
                format!("{}[{pid}]: dereferenced, now at {addr:#010x}", kind.comm()),
            ),
            Event::Picked {
                pages,
                rss,
                rss_max,
                ..
            } => (
                Level::Good,
                format!("mmap: +{pages}M free pages (rss {rss}/{rss_max}M)"),
            ),
            Event::Descended { depth, region } => (
                Level::Kernel,
                format!("entered region {} (depth {depth})", region.name()),
            ),
            Event::PlayerDied { by, by_pid } => (
                Level::Bad,
                format!(
                    "Killed process {PLAYER_PID} (sh) by {}[{by_pid}]",
                    by.comm()
                ),
            ),
            Event::Won => (
                Level::Good,
                "sendto(): process transmitted. You are off the box.".to_string(),
            ),
        })
    }
}
