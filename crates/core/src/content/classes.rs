//! What kind of process the player is.

use super::Syscall;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
pub enum Class {
    #[default]
    Sh,
    Daemon,
    Cron,
    Python,
    Rust,
    Kthread,
}

#[derive(Debug)]
pub struct ClassSpec {
    /// Process name shown in `top`.
    pub comm: &'static str,
    pub rss: i32,
    pub atk: (i32, i32),
    pub nice: i8,
    /// The syscalls it knows from the start.
    pub kit: [Syscall; 4],
    pub blurb: &'static str,
    /// What sets it apart, in one line.
    pub passive: &'static str,
    /// How it is unlocked, in one line.
    pub unlock: &'static str,
}

static SH: ClassSpec = ClassSpec {
    comm: "sh",
    rss: 48,
    atk: (4, 7),
    nice: 0,
    kit: [
        Syscall::Fork,
        Syscall::Kill,
        Syscall::Mmap,
        Syscall::Madvise,
    ],
    blurb: "A shell. Nothing special, and nothing missing.",
    passive: "No tricks. Forks, signals, and a way through walls.",
    unlock: "Always available.",
};

static DAEMON: ClassSpec = ClassSpec {
    comm: "sshd",
    rss: 52,
    atk: (2, 5),
    nice: 0,
    kit: [
        Syscall::Sigaction,
        Syscall::Kill,
        Syscall::Mmap,
        Syscall::Madvise,
    ],
    blurb: "Built to stay up. Heavy, patient, hard to interrupt.",
    passive: "Cannot be slowed. Arrives on every floor with two handlers installed.",
    unlock: "Reach depth 3.",
};

static CRON: ClassSpec = ClassSpec {
    comm: "crond",
    rss: 44,
    atk: (5, 8),
    nice: 0,
    kit: [
        Syscall::Nice,
        Syscall::Pipe,
        Syscall::Mmap,
        Syscall::Madvise,
    ],
    blurb: "Does nothing for a long time, then everything at once.",
    passive: "Quantum refills completely every thirty ticks.",
    unlock: "Stay alive for 300 ticks in one run.",
};

static PYTHON: ClassSpec = ClassSpec {
    comm: "python3",
    rss: 72,
    atk: (4, 8),
    nice: 5,
    kit: [
        Syscall::Kill,
        Syscall::Exec,
        Syscall::Mmap,
        Syscall::Madvise,
    ],
    blurb: "Enormous and slow, and it hits like an import of numpy.",
    passive: "The GIL: it cannot fork. Always the biggest thing in the room, so it starts with a swapfile to hide in.",
    unlock: "Reap 30 processes in one run.",
};

static RUST: ClassSpec = ClassSpec {
    comm: "cargo",
    rss: 24,
    atk: (6, 9),
    nice: -1,
    kit: [Syscall::Fork, Syscall::Kill, Syscall::Mmap, Syscall::Mlock],
    blurb: "Tiny, quick, and it does not leak.",
    passive: "Forks cost it no memory, and it may keep one more of them.",
    unlock: "Have the OOM killer take three other processes in one run.",
};

static KTHREAD: ClassSpec = ClassSpec {
    comm: "kworker",
    rss: 36,
    atk: (5, 8),
    nice: 0,
    kit: [Syscall::Kill, Syscall::Mmap, Syscall::Mlock, Syscall::Nice],
    blurb: "Part of the kernel. The OOM killer walks straight past it.",
    passive: "No OOM score, but with nothing left to kill the machine panics. Cannot fork or use free pages; mends slowly on its own.",
    unlock: "Transmit yourself off the box.",
};

impl Class {
    pub const ALL: [Class; 6] = [
        Class::Sh,
        Class::Daemon,
        Class::Cron,
        Class::Python,
        Class::Rust,
        Class::Kthread,
    ];

    pub fn spec(self) -> &'static ClassSpec {
        match self {
            Class::Sh => &SH,
            Class::Daemon => &DAEMON,
            Class::Cron => &CRON,
            Class::Python => &PYTHON,
            Class::Rust => &RUST,
            Class::Kthread => &KTHREAD,
        }
    }

    pub fn comm(self) -> &'static str {
        self.spec().comm
    }

    pub fn can_fork(self) -> bool {
        !matches!(self, Class::Python | Class::Kthread)
    }

    /// The OOM killer never picks this class.
    pub fn oom_immune(self) -> bool {
        self == Class::Kthread
    }

    /// What it holds in fd 3 when a run starts.
    pub fn start_fd(self) -> Option<super::FdItem> {
        // The biggest thing on every floor needs somewhere to hide.
        (self == Class::Python).then_some(super::FdItem::Swapfile)
    }

    /// Free pages are of no use to a kernel thread.
    pub fn uses_pages(self) -> bool {
        self != Class::Kthread
    }

    /// Nothing can raise its nice value or make its actions cost more.
    pub fn unslowable(self) -> bool {
        self == Class::Daemon
    }

    /// Extra forks allowed on top of the usual limit.
    pub fn extra_children(self) -> usize {
        usize::from(self == Class::Rust)
    }

    /// A kernel thread regains one megabyte every this many ticks.
    pub fn regen_period(self) -> Option<u32> {
        (self == Class::Kthread).then_some(10)
    }
}

/// The player and their forks hit one harder for every this many megabytes
/// they hold: memory is health, threat and strength at once.
pub const MELEE_RSS_PER_POINT: i32 = 12;
/// What `cargo` gives each fork, since it does not take it from itself.
pub const RUST_FORK_RSS: i32 = 14;
/// How often `crond`'s quantum refills, in ticks.
pub const CRON_REFILL_PERIOD: u32 = 30;
/// Handlers `sshd` starts each floor with.
pub const DAEMON_START_HANDLERS: u8 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kits_are_four_distinct_calls_a_class_can_actually_make() {
        for class in Class::ALL {
            let spec = class.spec();
            let mut kit = spec.kit.to_vec();
            kit.sort();
            kit.dedup();
            assert_eq!(kit.len(), 4, "{} has a repeated syscall", spec.comm);
            if !class.can_fork() {
                assert!(
                    !spec.kit.contains(&Syscall::Fork),
                    "{} cannot fork",
                    spec.comm
                );
            }
            assert!(
                spec.kit.contains(&Syscall::Mmap),
                "{} could be walled in",
                spec.comm
            );
            assert!(spec.comm.len() <= 8);
            assert!(spec.rss >= 16 && spec.atk.0 <= spec.atk.1);
        }
        assert_eq!(Class::default(), Class::Sh);
    }
}
