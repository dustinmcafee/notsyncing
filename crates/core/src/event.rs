//! What happened during a step. Frontends turn these into log lines and
//! animations; the simulation never waits on them.

use crate::content::{Class, Errno, FdItem, Kind, Perk, Region, Syscall};
use crate::entity::{PLAYER_PID, Pid};
use crate::grid::Pos;
use serde::{Deserialize, Serialize};

/// Why an action that is not a syscall was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Denial {
    /// Waiting in interrupt context.
    Atomic,
    /// Walking away while both halves of a deadlock hold you.
    Deadlocked,
    /// The exit is still a shut gate.
    GateShut,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
    /// A ranged attack.
    Shot {
        attacker: Pid,
        attacker_kind: Kind,
        target: Pid,
        target_kind: Kind,
        dmg: i32,
        from: Pos,
        to: Pos,
    },
    /// The player's `kill` landed.
    Signalled {
        target: Pid,
        target_kind: Kind,
        dmg: i32,
        from: Pos,
        pos: Pos,
        sigkill: bool,
    },
    /// A signal handler swallowed a hit on the player.
    Caught {
        left: u8,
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
    Descended {
        depth: u32,
        region: Region,
    },
    PlayerDied {
        by: Kind,
        by_pid: Pid,
    },
    Won,
    /// A non-syscall action was refused. No time passed.
    Denied {
        why: Denial,
    },

    // Picking things up.
    Picked {
        pos: Pos,
        pages: i32,
        rss: i32,
        rss_max: i32,
    },
    Learned {
        sys: Syscall,
    },
    /// A man page for something already known: quantum instead.
    Refund {
        sys: Syscall,
        cpu: i32,
    },
    GotFd {
        item: FdItem,
        fd: usize,
    },
    FdFull {
        item: FdItem,
    },
    GotPerk {
        perk: Perk,
    },
    /// The player stepped on a jump slot.
    Jumped {
        from: Pos,
        to: Pos,
    },

    // Syscalls.
    /// The kernel refused a syscall or a file descriptor. No time passed.
    Errno {
        call: &'static str,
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
        /// How many cells the call mapped, this one included.
        pages: u32,
    },
    /// Another cell of the same mapping.
    MappedAlso {
        pos: Pos,
    },
    Madvised {
        dropped: i32,
        rss: i32,
    },
    Boosted {
        ticks: u16,
    },
    Locked {
        cells: Vec<Pos>,
    },
    Piped {
        from: Pos,
        to: Pos,
    },
    Handler {
        handlers: u8,
    },
    Traced {
        pid: Pid,
        kind: Kind,
        pos: Pos,
    },
    Untraced {
        pid: Pid,
        kind: Kind,
    },
    Swapped {
        pid: Pid,
        kind: Kind,
        a: Pos,
        b: Pos,
    },
    Execed {
        rss: i32,
        orphaned: u32,
    },
    Waited {
        reaped: u32,
        regained: i32,
    },
    /// One of the player's forks died and now waits to be reaped.
    ChildDied {
        pid: Pid,
        rss: i32,
    },

    // File descriptors.
    Deleted {
        pid: Pid,
        kind: Kind,
        pos: Pos,
    },
    Zeroed {
        gained: i32,
        rss: i32,
    },
    Scrambled {
        count: u32,
    },
    SwappedOut {
        amount: i32,
        rss: i32,
    },
    CapArmed {
        charges: u8,
    },
    CoreRestored {
        rss: i32,
    },

    // Things other processes do.
    Split {
        parent: Pid,
        child: Pid,
        pos: Pos,
    },
    Zombified {
        pid: Pid,
        pos: Pos,
    },
    Respawned {
        pid: Pid,
        pos: Pos,
    },
    Reaped {
        count: u32,
    },
    CronFired {
        count: u32,
    },
    Reniced {
        ticks: u16,
    },
    IrqRaised {
        pid: Pid,
        pos: Pos,
    },
    Lockup {
        dmg: i32,
    },
    GateOpened {
        pos: Pos,
    },

    // Memory.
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
    /// kswapd has freed all it can on this floor. The map stops dissolving,
    /// and nothing holds pressure back any more.
    ReclaimSpent,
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
    /// Memory is gone and nothing can be killed for it: the machine will
    /// panic in this many ticks.
    PanicSoon {
        left: u32,
    },
    /// It did.
    Panic,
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

/// How a process is named in the log. The player and their forks carry the
/// class's process name.
fn who(kind: Kind, pid: Pid, class: Class) -> String {
    match kind {
        Kind::Player => "you".to_string(),
        Kind::Child => format!("{}[{pid}]", class.comm()),
        _ => format!("{}[{pid}]", kind.comm()),
    }
}

impl Event {
    /// A `dmesg`-style line for this event, or `None` if it is not worth one.
    pub fn describe(&self, class: Class) -> Option<(Level, String)> {
        let comm = class.comm();
        Some(match *self {
            Event::Moved { .. }
            | Event::Bump { .. }
            | Event::Reclaimed { .. }
            | Event::MappedAlso { .. } => return None,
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
                        who(attacker_kind, attacker, class),
                        who(target_kind, target, class)
                    ),
                )
            }
            Event::Shot {
                attacker,
                attacker_kind,
                target,
                target_kind,
                dmg,
                ..
            } => (
                if target_kind == Kind::Player {
                    Level::Bad
                } else {
                    Level::Info
                },
                format!(
                    "{} signals {} (-{dmg}M)",
                    who(attacker_kind, attacker, class),
                    who(target_kind, target, class)
                ),
            ),
            Event::Signalled {
                target,
                target_kind,
                dmg,
                sigkill,
                ..
            } => (
                Level::Info,
                format!(
                    "kill: {} to {} (-{dmg}M)",
                    if sigkill { "SIGKILL" } else { "SIGTERM" },
                    who(target_kind, target, class)
                ),
            ),
            Event::Caught { left } => (
                Level::Good,
                format!("{comm}[{PLAYER_PID}]: signal caught by handler ({left} left)"),
            ),
            Event::Died {
                pid, kind, freed, ..
            } => (
                Level::Good,
                format!("{} exited, {freed}M freed", who(kind, pid, class)),
            ),
            Event::Woke { pid, kind, .. } => (
                Level::Warn,
                format!("{}: woken by pid {PLAYER_PID}", who(kind, pid, class)),
            ),
            Event::Teleported {
                pid, kind, addr, ..
            } => (
                Level::Warn,
                format!(
                    "{}: dereferenced, now at {addr:#010x}",
                    who(kind, pid, class)
                ),
            ),
            Event::Descended { depth, region } => (
                Level::Kernel,
                format!("entered {} (depth {depth})", region.title()),
            ),
            Event::PlayerDied {
                by: Kind::OomKiller,
                ..
            } => (
                Level::Bad,
                format!("Out of memory: Killed process {PLAYER_PID} ({comm})"),
            ),
            Event::PlayerDied { by, by_pid } => (
                Level::Bad,
                format!(
                    "{comm}[{PLAYER_PID}]: terminated by {}",
                    who(by, by_pid, class)
                ),
            ),
            Event::Won => (
                Level::Good,
                "sendto(): process transmitted. You are off the box.".to_string(),
            ),
            Event::Denied {
                why: Denial::Atomic,
            } => (
                Level::Warn,
                "BUG: scheduling while atomic. You cannot wait here".to_string(),
            ),
            Event::Denied {
                why: Denial::Deadlocked,
            } => (
                Level::Bad,
                "deadlock: both mutexes hold you. Break one, or pipe out".to_string(),
            ),
            Event::Denied {
                why: Denial::GateShut,
            } => (
                Level::Warn,
                "the gate is shut while its guardian runs".to_string(),
            ),
            Event::Picked {
                pages,
                rss,
                rss_max,
                ..
            } => (
                Level::Good,
                format!("mapped +{pages}M of free pages (rss {rss}/{rss_max}M)"),
            ),
            Event::Learned { sys } => (
                Level::Good,
                format!(
                    "man 2 {}: learned. Press {} to call it",
                    sys.name(),
                    sys.key()
                ),
            ),
            Event::Refund { sys, cpu } => (
                Level::Info,
                format!("man 2 {}: nothing new, +{cpu} quantum", sys.name()),
            ),
            Event::GotFd { item, fd } => (
                Level::Good,
                format!("open(\"{}\") = {fd}. Press {fd} to use it", item.name()),
            ),
            Event::FdFull { item } => (
                Level::Warn,
                format!("open(\"{}\"): Too many open files (EMFILE)", item.name()),
            ),
            Event::GotPerk { perk } => (
                Level::Good,
                format!("LD_PRELOAD={}: {}", perk.name(), perk.brief()),
            ),
            Event::Jumped { to, .. } => (
                Level::Info,
                format!(
                    "jmp *{:#06x}(%rip): resolved",
                    (to.x * 8 + to.y * 256) & 0xffff
                ),
            ),
            Event::Errno { call, errno } => (
                Level::Warn,
                format!("{call}: {} ({})", errno.text(), errno.name()),
            ),
            Event::Forked { child, rss, .. } => (
                Level::Good,
                format!("fork: child {comm}[{child}] has {rss}M"),
            ),
            Event::Mapped {
                addr,
                was_wall,
                pages,
                ..
            } => (
                Level::Info,
                match (was_wall, pages) {
                    (true, _) => format!("mmap: mapped {addr:#010x} (MAP_FIXED)"),
                    (false, 1) => format!("mmap: mapped {addr:#010x}"),
                    (false, n) => format!("mmap: mapped {n} pages at {addr:#010x}"),
                },
            ),
            Event::Madvised { dropped, rss } => (
                Level::Info,
                format!("madvise: gave back {dropped}M (rss {rss}M)"),
            ),
            Event::Boosted { ticks } => (
                Level::Good,
                format!("nice: priority raised for {ticks} ticks. OOM score is up too"),
            ),
            Event::Locked { ref cells } => {
                (Level::Good, format!("mlock: pinned {} pages", cells.len()))
            }
            Event::Piped { .. } => (Level::Info, "pipe: written to the far end".to_string()),
            Event::Handler { handlers } => (
                Level::Good,
                format!("sigaction: {handlers} handlers installed"),
            ),
            Event::Traced { pid, kind, .. } => (
                Level::Good,
                format!("ptrace: attached to {}", who(kind, pid, class)),
            ),
            Event::Untraced { pid, kind } => (
                Level::Warn,
                format!("ptrace: {} detached", who(kind, pid, class)),
            ),
            Event::Swapped { pid, kind, .. } => (
                Level::Info,
                format!("dup2: swapped with {}", who(kind, pid, class)),
            ),
            Event::Execed { rss, orphaned } => (
                Level::Good,
                if orphaned > 0 {
                    format!("exec: new image, {rss}M. {orphaned} forks orphaned")
                } else {
                    format!("exec: new image, {rss}M")
                },
            ),
            Event::Waited { reaped, regained } => {
                (Level::Good, format!("wait: reaped {reaped}, +{regained}M"))
            }
            Event::ChildDied { pid, .. } => (
                Level::Warn,
                format!("{comm}[{pid}] <defunct>: wait() for it"),
            ),
            Event::Deleted { pid, kind, .. } => (
                Level::Good,
                format!("{} > /dev/null", who(kind, pid, class)),
            ),
            Event::Zeroed { gained, rss } => (
                Level::Good,
                format!("read(/dev/zero): +{gained}M (rss {rss}M)"),
            ),
            Event::Scrambled { count } => (
                Level::Good,
                format!("read(/dev/urandom): {count} processes scrambled"),
            ),
            Event::SwappedOut { amount, rss } => (
                Level::Good,
                format!("swap: {amount}M paged out (rss {rss}M)"),
            ),
            Event::CapArmed { charges } => (
                Level::Good,
                format!("capset: CAP_KILL for {charges} signals"),
            ),
            Event::CoreRestored { rss } => (
                Level::Good,
                format!("segfault (core dumped). Restored from core at {rss}M"),
            ),
            Event::Split { parent, child, .. } => (
                Level::Warn,
                format!("forkbomb[{parent}]: forked forkbomb[{child}]"),
            ),
            Event::Zombified { pid, .. } => (
                Level::Warn,
                format!("daemon[{pid}] <defunct>: its supervisor has not reaped it"),
            ),
            Event::Respawned { pid, .. } => {
                (Level::Warn, format!("supervis: restarted daemon[{pid}]"))
            }
            Event::Reaped { count } => (
                Level::Good,
                format!("supervisor gone: {count} zombies reaped"),
            ),
            Event::CronFired { count } => (
                Level::Bad,
                format!("CRON: ({count}) CMD (kill -9 {PLAYER_PID})"),
            ),
            Event::Reniced { ticks } => (
                Level::Bad,
                format!("sched: you are reniced for {ticks} ticks"),
            ),
            Event::IrqRaised { pid, .. } => (Level::Warn, format!("irq[{pid}]: raised")),
            Event::Lockup { dmg } => (
                Level::Bad,
                format!("watchdog: BUG: soft lockup - you stopped moving (-{dmg}M)"),
            ),
            Event::GateOpened { .. } => (Level::Good, "the gate is open".to_string()),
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
                    who(target_kind, target, class)
                ),
            ),
            Event::OomKill { pid, kind, rss, .. } => (
                Level::Good,
                format!(
                    "Out of memory: Killed process {pid} ({}) total-vm:{rss}M",
                    if kind == Kind::Child {
                        comm
                    } else {
                        kind.comm()
                    }
                ),
            ),
            Event::ReclaimSpent => (
                Level::Warn,
                "kswapd0: nothing left to reclaim. Pressure will only climb now".to_string(),
            ),
            Event::PanicSoon { left } => (
                Level::Bad,
                format!("Out of memory and no killable processes: panic in {left} ticks. Leave"),
            ),
            Event::Panic => (
                Level::Bad,
                "Kernel panic - not syncing: Out of memory and no killable processes".to_string(),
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
        let text = |e: Event, c| e.describe(c).unwrap();
        assert_eq!(
            text(hit(Kind::Player, Kind::Leak), Class::Sh),
            (Level::Info, "you clobber leak[2] (-3M)".to_string())
        );
        assert_eq!(
            text(hit(Kind::Orphan, Kind::Player), Class::Sh),
            (Level::Bad, "orphan[1] clobbers you (-3M)".to_string())
        );
        // Forks carry the class's process name.
        assert_eq!(
            text(hit(Kind::Child, Kind::Leak), Class::Rust).1,
            "cargo[1] clobbers leak[2] (-3M)"
        );
    }

    #[test]
    fn errno_lines_read_like_the_real_thing() {
        let e = Event::Errno {
            call: "fork",
            errno: Errno::Eagain,
        };
        assert_eq!(
            e.describe(Class::Sh).unwrap().1,
            "fork: Resource temporarily unavailable (EAGAIN)"
        );
        let e = Event::PlayerDied {
            by: Kind::OomKiller,
            by_pid: 71,
        };
        assert_eq!(
            e.describe(Class::Python).unwrap().1,
            "Out of memory: Killed process 4242 (python3)"
        );
    }
}
