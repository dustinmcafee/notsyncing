//! Things lying on the floor, and what holding them does.

use super::Syscall;
use serde::{Deserialize, Serialize};

/// Something that can be held in the file descriptor table and used once.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum FdItem {
    DevNull,
    DevZero,
    DevUrandom,
    Swapfile,
    CoreDump,
    CapKill,
}

impl FdItem {
    pub const ALL: [FdItem; 6] = [
        FdItem::DevNull,
        FdItem::DevZero,
        FdItem::DevUrandom,
        FdItem::Swapfile,
        FdItem::CoreDump,
        FdItem::CapKill,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FdItem::DevNull => "/dev/null",
            FdItem::DevZero => "/dev/zero",
            FdItem::DevUrandom => "/dev/urandom",
            FdItem::Swapfile => "swapfile",
            FdItem::CoreDump => "core",
            FdItem::CapKill => "CAP_KILL",
        }
    }

    /// A name short enough to list three to a line.
    pub fn short(self) -> &'static str {
        match self {
            FdItem::DevNull => "null",
            FdItem::DevZero => "zero",
            FdItem::DevUrandom => "urandom",
            FdItem::Swapfile => "swap",
            FdItem::CoreDump => "core",
            FdItem::CapKill => "CAP",
        }
    }

    /// Maximum distance to the target, or zero if it needs none.
    pub fn range(self) -> i32 {
        match self {
            FdItem::DevNull => 6,
            _ => 0,
        }
    }

    /// Held for its effect rather than used.
    pub fn passive(self) -> bool {
        matches!(self, FdItem::CoreDump)
    }

    pub fn brief(self) -> &'static str {
        match self {
            FdItem::DevNull => "delete a process",
            FdItem::DevZero => "refill your memory",
            FdItem::DevUrandom => "scramble what you see",
            FdItem::Swapfile => "hide half your memory",
            FdItem::CoreDump => "survive one crash",
            FdItem::CapKill => "next 3 kills are -9",
        }
    }

    pub fn man(self) -> &'static str {
        match self {
            FdItem::DevNull => {
                "Write a process you can see to /dev/null. Anything small is simply gone, zombies included. Anything large loses a great deal."
            }
            FdItem::DevZero => {
                "Read zero pages until your memory is full. Remember what full memory makes you."
            }
            FdItem::DevUrandom => {
                "Entropy. Every hostile you can see takes random damage and lands somewhere random nearby."
            }
            FdItem::Swapfile => {
                "Swap out half your resident memory. The OOM killer cannot see it there. It pages back in over time."
            }
            FdItem::CoreDump => {
                "Held, not used. The next time something kills you, you are restored from the core instead. It does nothing against the OOM killer: SIGKILL leaves no core."
            }
            FdItem::CapKill => {
                "A capability. Your next three kill calls send SIGKILL, for three times the damage."
            }
        }
    }
}

/// Damage `/dev/null` does to something too big to delete outright.
pub const DEV_NULL_DAMAGE: i32 = 24;
/// Damage range `/dev/urandom` rolls for each hostile in view.
pub const URANDOM_DAMAGE: (i32, i32) = (2, 12);
/// One megabyte comes back from swap every this many ticks.
pub const SWAP_IN_PERIOD: u32 = 2;
/// Memory a core dump restores you to.
pub const CORE_RESTORE_RSS: i32 = 24;
pub const CAP_KILL_CHARGES: u8 = 3;
/// Slots in the file descriptor table. They are numbered from 3, after
/// stdin, stdout and stderr.
pub const FD_SLOTS: usize = 3;
pub const FD_BASE: usize = 3;

/// A shared object loaded for the rest of the run.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Perk {
    Libfast,
    Libjemalloc,
    Libasan,
    Libpthread,
    Libseccomp,
    Librt,
    Libunwind,
}

impl Perk {
    pub const ALL: [Perk; 7] = [
        Perk::Libfast,
        Perk::Libjemalloc,
        Perk::Libasan,
        Perk::Libpthread,
        Perk::Libseccomp,
        Perk::Librt,
        Perk::Libunwind,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Perk::Libfast => "libfast.so",
            Perk::Libjemalloc => "libjemalloc.so",
            Perk::Libasan => "libasan.so",
            Perk::Libpthread => "libpthread.so",
            Perk::Libseccomp => "libseccomp.so",
            Perk::Librt => "librt.so",
            Perk::Libunwind => "libunwind.so",
        }
    }

    pub fn brief(self) -> &'static str {
        match self {
            Perk::Libfast => "nice -2 for good",
            Perk::Libjemalloc => "free pages give half again",
            Perk::Libasan => "every hit on you does 1 less",
            Perk::Libpthread => "one more fork, and stronger",
            Perk::Libseccomp => "syscalls cost 1 less",
            Perk::Librt => "quantum returns faster",
            Perk::Libunwind => "always know where the exit is",
        }
    }

    pub fn man(self) -> &'static str {
        match self {
            Perk::Libfast => {
                "LD_PRELOAD=libfast.so. Your nice value is two lower for the rest of the run."
            }
            Perk::Libjemalloc => {
                "A better allocator. Free pages you pick up are worth half as much again."
            }
            Perk::Libasan => {
                "AddressSanitizer. Every hit on you does one less damage, to a minimum of one."
            }
            Perk::Libpthread => {
                "Threads. You may keep one more fork, and each fork hits two harder."
            }
            Perk::Libseccomp => {
                "A tight filter. Every syscall that costs more than one quantum costs one less."
            }
            Perk::Librt => {
                "Real-time extensions. Quantum comes back every two ticks instead of every three."
            }
            Perk::Libunwind => {
                "You can always read the stack. The exit of every floor is marked the moment you arrive."
            }
        }
    }
}

/// What a pickup holds.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Loot {
    /// Free page frames, in megabytes.
    Pages(i32),
    /// Teaches a syscall.
    ManPage(Syscall),
    Fd(FdItem),
    Perk(Perk),
}

impl Loot {
    /// The character that stands for this kind of loot on the map.
    pub fn glyph(self) -> char {
        match self {
            Loot::Pages(_) => '+',
            Loot::ManPage(_) => '?',
            Loot::Fd(_) => '$',
            Loot::Perk(_) => '~',
        }
    }
}

/// Quantum granted by a man page for a call you already know.
pub const MAN_PAGE_REFUND: i32 = 4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_briefs_fit_their_columns() {
        for item in FdItem::ALL {
            assert!(
                item.name().len() <= 12 && item.brief().len() <= 24,
                "{}",
                item.name()
            );
            assert!(!item.man().is_empty());
        }
        for perk in Perk::ALL {
            assert!(
                perk.name().len() <= 14 && perk.brief().len() <= 29,
                "{}",
                perk.name()
            );
            assert!(perk.name().ends_with(".so"));
        }
    }
}
