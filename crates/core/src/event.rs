//! What happened during a step. Frontends turn these into log lines and
//! animations; the simulation never waits on them.

use crate::content::{Errno, Kind, Region, Syscall};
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
    /// The player's `kill` landed.
    Signalled {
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

    /// The kernel refused a syscall. No time passed.
    Errno {
        sys: Syscall,
        errno: Errno,
    },
    Forked {
        child: Pid,
        pos: Pos,
        rss: i32,
    },
    Mapped {
        pos: Pos,
        addr: u32,
        was_wall: bool,
    },
    Madvised {
        dropped: i32,
        rss: i32,
    },

    /// Pressure crossed a threshold on the way up. `stage` is 1 when kswapd
    /// starts, 2 when memory is critically low.
    Pressure {
        permille: i32,
        stage: u8,
    },
    /// kswapd evicted these cells.
    Reclaimed {
        cells: Vec<Pos>,
    },
    OomInvoked {
        target: Pid,
        target_kind: Kind,
        score: i32,
        pos: Pos,
    },
    OomKill {
        pid: Pid,
        kind: Kind,
        rss: i32,
        pos: Pos,
    },
    /// The OOM killer left.
    OomDone {
        permille: i32,
    },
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

fn who(kind: Kind, pid: Pid) -> String {
    if kind == Kind::Player {
        "you".to_string()
    } else {
        format!("{}[{pid}]", kind.comm())
    }
}

impl Event {
    /// A `dmesg`-style line for this event, or `None` if it is not worth one.
    pub fn describe(&self) -> Option<(Level, String)> {
        Some(match *self {
            Event::Moved { .. } | Event::Bump { .. } | Event::Reclaimed { .. } => return None,
            Event::Hit {
                attacker,
                attacker_kind,
                target,
                target_kind,
                dmg,
                ..
            } => {
                let level = if target_kind == Kind::Player {
                    Level::Bad
                } else {
                    Level::Info
                };
                let verb = if attacker_kind == Kind::Player {
                    "clobber"
                } else {
                    "clobbers"
                };
                (
                    level,
                    format!(
                        "{} {verb} {} (-{dmg}M)",
                        who(attacker_kind, attacker),
                        who(target_kind, target)
                    ),
                )
            }
            Event::Signalled {
                target,
                target_kind,
                dmg,
                ..
            } => (
                Level::Info,
                format!("kill: SIGTERM to {} (-{dmg}M)", who(target_kind, target)),
            ),
            Event::Died {
                pid, kind, freed, ..
            } => (
                if kind == Kind::Child {
                    Level::Warn
                } else {
                    Level::Good
                },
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
            Event::PlayerDied {
                by: Kind::OomKiller,
                ..
            } => (
                Level::Bad,
                format!("Out of memory: Killed process {PLAYER_PID} (sh)"),
            ),
            Event::PlayerDied { by, by_pid } => (
                Level::Bad,
                format!("sh[{PLAYER_PID}]: terminated by {}[{by_pid}]", by.comm()),
            ),
            Event::Won => (
                Level::Good,
                "sendto(): process transmitted. You are off the box.".to_string(),
            ),
            Event::Errno { sys, errno } => (
                Level::Warn,
                format!("{}: {} ({})", sys.name(), errno.text(), errno.name()),
            ),
            Event::Forked { child, rss, .. } => {
                (Level::Good, format!("fork: child sh[{child}] took {rss}M"))
            }
            Event::Mapped { addr, was_wall, .. } => (
                Level::Info,
                format!(
                    "mmap: mapped {addr:#010x}{}",
                    if was_wall {
                        " (MAP_FIXED over unmapped space)"
                    } else {
                        ""
                    }
                ),
            ),
            Event::Madvised { dropped, rss } => (
                Level::Info,
                format!("madvise: gave back {dropped}M (rss {rss}M)"),
            ),
            Event::Pressure { permille, stage: 1 } => (
                Level::Warn,
                format!("kswapd0: pressure {}%, reclaiming old pages", permille / 10),
            ),
            Event::Pressure { permille, .. } => (
                Level::Bad,
                format!(
                    "warning: low memory ({}%), oom-killer is close",
                    permille / 10
                ),
            ),
            Event::OomInvoked {
                target,
                target_kind,
                score,
                ..
            } => (
                Level::Bad,
                format!(
                    "invoked oom-killer: target {} (score {score})",
                    who(target_kind, target)
                ),
            ),
            Event::OomKill { pid, kind, rss, .. } => (
                Level::Good,
                format!(
                    "Out of memory: Killed process {pid} ({}) total-vm:{rss}M",
                    kind.comm()
                ),
            ),
            Event::OomDone { permille } => (
                Level::Kernel,
                format!("oom_reaper: done, pressure {}%", permille / 10),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_is_addressed_as_you() {
        let hit = |attacker_kind, target_kind| Event::Hit {
            attacker: 1,
            attacker_kind,
            target: 2,
            target_kind,
            dmg: 3,
            pos: Pos::new(0, 0),
        };
        let (level, text) = hit(Kind::Player, Kind::Leak).describe().unwrap();
        assert_eq!(
            (level, text.as_str()),
            (Level::Info, "you clobber leak[2] (-3M)")
        );
        let (level, text) = hit(Kind::Orphan, Kind::Player).describe().unwrap();
        assert_eq!(
            (level, text.as_str()),
            (Level::Bad, "orphan[1] clobbers you (-3M)")
        );
        let (_, text) = hit(Kind::Child, Kind::Leak).describe().unwrap();
        assert_eq!(text, "sh[1] clobbers leak[2] (-3M)");
    }

    #[test]
    fn errno_lines_read_like_the_real_thing() {
        let e = Event::Errno {
            sys: Syscall::Fork,
            errno: Errno::Eagain,
        };
        assert_eq!(
            e.describe().unwrap().1,
            "fork: Resource temporarily unavailable (EAGAIN)"
        );
    }
}
