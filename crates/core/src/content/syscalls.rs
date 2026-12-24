//! What the player can ask the kernel to do, and how it can refuse.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Syscall {
    Fork,
    Kill,
    Mmap,
    Madvise,
    Nice,
    Mlock,
    Pipe,
    Sigaction,
    Ptrace,
    Dup2,
    Exec,
    Wait,
}

impl Syscall {
    pub const ALL: [Syscall; 12] = [
        Syscall::Fork,
        Syscall::Kill,
        Syscall::Mmap,
        Syscall::Madvise,
        Syscall::Nice,
        Syscall::Mlock,
        Syscall::Pipe,
        Syscall::Sigaction,
        Syscall::Ptrace,
        Syscall::Dup2,
        Syscall::Exec,
        Syscall::Wait,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Syscall::Fork => "fork",
            Syscall::Kill => "kill",
            Syscall::Mmap => "mmap",
            Syscall::Madvise => "madvise",
            Syscall::Nice => "nice",
            Syscall::Mlock => "mlock",
            Syscall::Pipe => "pipe",
            Syscall::Sigaction => "sigaction",
            Syscall::Ptrace => "ptrace",
            Syscall::Dup2 => "dup2",
            Syscall::Exec => "exec",
            Syscall::Wait => "wait",
        }
    }

    /// The key that makes this call, the same in every frontend. None of
    /// these collide with the movement keys.
    pub fn key(self) -> char {
        match self {
            Syscall::Fork => 'f',
            Syscall::Kill => 'x',
            Syscall::Mmap => 'm',
            Syscall::Madvise => 'd',
            Syscall::Nice => 'i',
            Syscall::Mlock => 'o',
            Syscall::Pipe => 'p',
            Syscall::Sigaction => 'a',
            Syscall::Ptrace => 't',
            Syscall::Dup2 => 'z',
            Syscall::Exec => 'e',
            Syscall::Wait => 'w',
        }
    }

    pub fn from_key(key: char) -> Option<Syscall> {
        Syscall::ALL.into_iter().find(|s| s.key() == key)
    }

    /// CPU quantum spent. `mmap` through a wall costs [`MMAP_WALL_COST`]
    /// instead.
    pub fn cost(self) -> i32 {
        match self {
            Syscall::Fork => 6,
            Syscall::Kill => 4,
            Syscall::Mmap => 2,
            Syscall::Madvise => 0,
            Syscall::Nice => 5,
            Syscall::Mlock => 4,
            Syscall::Pipe => 5,
            Syscall::Sigaction => 4,
            Syscall::Ptrace => 8,
            Syscall::Dup2 => 3,
            Syscall::Exec => 10,
            Syscall::Wait => 1,
        }
    }

    /// Whether it needs a target cell.
    pub fn targeted(self) -> bool {
        self.range() > 0
    }

    /// Maximum distance to the target, in steps. Zero for untargeted calls.
    pub fn range(self) -> i32 {
        match self {
            Syscall::Kill => 7,
            Syscall::Mmap => 2,
            Syscall::Pipe => 8,
            Syscall::Ptrace => 5,
            Syscall::Dup2 => 6,
            _ => 0,
        }
    }

    /// A description short enough for a phone-width row.
    pub fn brief(self) -> &'static str {
        match self {
            Syscall::Fork => "child takes 1/4 of your RES",
            Syscall::Kill => "damage a process you see",
            Syscall::Mmap => "bridge void, or open a wall",
            Syscall::Madvise => "shed 1/4 RES, lower OOM",
            Syscall::Nice => "more turns, bigger target",
            Syscall::Mlock => "pin the ground around you",
            Syscall::Pipe => "jump to a cell you see",
            Syscall::Sigaction => "catch the next two hits",
            Syscall::Ptrace => "a hostile fights for you",
            Syscall::Dup2 => "swap places with a process",
            Syscall::Exec => "reset memory, once a floor",
            Syscall::Wait => "reap dead forks for memory",
        }
    }

    pub fn man(self) -> &'static str {
        match self {
            Syscall::Fork => {
                "Split off a child that fights beside you. It takes a quarter of your memory, which also takes a quarter off your OOM score."
            }
            Syscall::Kill => {
                "Signal a process you can see. Heavy damage at range. Holding CAP_KILL makes it SIGKILL."
            }
            Syscall::Mmap => {
                "Map pages: turn nearby void into floor, four cells at a time in a straight line away from you, or one cell of wall at a higher price. The way back across ground that has been reclaimed."
            }
            Syscall::Madvise => {
                "MADV_DONTNEED. Give back a quarter of your memory. It costs no quantum, only health and the strength that goes with it, and it is the quickest way to stop being the biggest process on the floor."
            }
            Syscall::Nice => {
                "Raise your own priority for a dozen ticks. You get more turns than everything around you, and your OOM score rises while it lasts."
            }
            Syscall::Mlock => {
                "Pin every floor cell within three steps. Pinned ground is never reclaimed."
            }
            Syscall::Pipe => {
                "Write yourself down a pipe to any empty cell you can see, across void, past anything in the way."
            }
            Syscall::Sigaction => {
                "Install a handler. The next two hits on you are caught and do nothing. The OOM killer sends SIGKILL, which cannot be caught."
            }
            Syscall::Ptrace => {
                "Attach to a hostile process. For a dozen of its turns it does what you would do. Bosses and the dead cannot be traced."
            }
            Syscall::Dup2 => {
                "Swap places with a process you can see. Put something else where you were standing."
            }
            Syscall::Exec => {
                "Replace your process image, once per floor. Memory goes back to your class's starting size, in both directions, and every effect on you ends. Every file descriptor you hold is closed, and your forks are orphaned and will not forgive you."
            }
            Syscall::Wait => {
                "Reap your dead forks. Each one gives back half the memory it died with and frees its slot in the process table."
            }
        }
    }
}

pub const MMAP_WALL_COST: i32 = 4;
/// One `mmap` over reclaimed ground maps up to this many cells in a line.
pub const MMAP_RUN: usize = 4;
/// Damage range of `kill`.
pub const KILL_DAMAGE: (i32, i32) = (7, 11);
/// `kill` does this many times the damage while CAP_KILL is held.
pub const SIGKILL_MULT: i32 = 3;
/// How many forks the player may have, alive or unreaped.
pub const MAX_CHILDREN: usize = 2;
/// `fork` needs at least this much memory to split.
pub const FORK_MIN_RSS: i32 = 12;
/// `madvise` needs at least this much memory to give any back.
pub const MADVISE_MIN_RSS: i32 = 8;
/// What `nice` adds to the player's nice value, and for how many ticks.
pub const NICE_BOOST: i8 = -6;
pub const NICE_TICKS: u16 = 12;
/// What a boosted process adds to its OOM score.
pub const NICE_OOM_PENALTY: i32 = 120;
pub const MLOCK_RADIUS: i32 = 3;
/// Handlers installed per `sigaction`, and the most that can be held.
pub const HANDLERS_PER_CALL: u8 = 2;
pub const HANDLERS_MAX: u8 = 3;
/// How many of its own turns a traced process stays on your side.
pub const PUPPET_TURNS: u16 = 12;

/// CPU quantum the player can bank.
pub const CPU_MAX: i32 = 12;
/// One point of quantum comes back every this many ticks.
pub const CPU_REGEN_PERIOD: u32 = 3;

/// Why the kernel refused something. No time passes when it does.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Errno {
    /// Not enough CPU quantum, or the process table is full.
    Eagain,
    /// Not enough memory to do it.
    Enomem,
    /// Nothing to act on there.
    Esrch,
    /// The target is not yours to touch.
    Eperm,
    /// That target makes no sense for this call.
    Einval,
    /// Nowhere to put the result.
    Enospc,
    /// No dead forks to reap.
    Echild,
    /// You have not learned this call.
    Enosys,
    /// The file descriptor table is full, or that slot is empty.
    Emfile,
    Ebadf,
    /// `exec` has already been used on this floor.
    Etxtbsy,
}

impl Errno {
    pub fn name(self) -> &'static str {
        match self {
            Errno::Eagain => "EAGAIN",
            Errno::Enomem => "ENOMEM",
            Errno::Esrch => "ESRCH",
            Errno::Eperm => "EPERM",
            Errno::Einval => "EINVAL",
            Errno::Enospc => "ENOSPC",
            Errno::Echild => "ECHILD",
            Errno::Enosys => "ENOSYS",
            Errno::Emfile => "EMFILE",
            Errno::Ebadf => "EBADF",
            Errno::Etxtbsy => "ETXTBSY",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Errno::Eagain => "Resource temporarily unavailable",
            Errno::Enomem => "Cannot allocate memory",
            Errno::Esrch => "No such process",
            Errno::Eperm => "Operation not permitted",
            Errno::Einval => "Invalid argument",
            Errno::Enospc => "No space left on device",
            Errno::Echild => "No child processes",
            Errno::Enosys => "Function not implemented",
            Errno::Emfile => "Too many open files",
            Errno::Ebadf => "Bad file descriptor",
            Errno::Etxtbsy => "Text file busy",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_avoid_movement() {
        let reserved = "hjklyubn.>?qr345 ";
        let mut seen = std::collections::BTreeSet::new();
        for sys in Syscall::ALL {
            let key = sys.key();
            assert!(
                !reserved.contains(key),
                "{} uses reserved key {key}",
                sys.name()
            );
            assert!(seen.insert(key), "key {key} is bound twice");
            assert_eq!(Syscall::from_key(key), Some(sys));
            assert!(sys.brief().len() <= 29, "{}: brief is too long", sys.name());
            assert!(sys.name().len() <= 9);
            assert_eq!(sys.targeted(), sys.range() > 0);
        }
        assert_eq!(Syscall::from_key('Q'), None);
    }
}
