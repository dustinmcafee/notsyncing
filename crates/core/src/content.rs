//! Static game content: what kinds of process exist, what the player can
//! ask the kernel to do, and where it all happens.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Kind {
    Player,
    Orphan,
    Leak,
    WildPointer,
    /// A fork of the player.
    Child,
    /// The kernel's out-of-memory killer. Not a process: it cannot be hurt.
    OomKiller,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Faction {
    Player,
    Ally,
    Hostile,
    /// Kernel machinery. Takes no side and is not counted as using memory.
    Kernel,
}

/// The fixed properties of a kind of process.
#[derive(Debug)]
pub struct Proto {
    /// Short process name, as `top` would show it. At most 8 characters.
    pub comm: &'static str,
    pub glyph: char,
    /// Starting resident memory, in megabytes. This is the entity's health.
    pub rss: i32,
    /// Inclusive damage range of its attack.
    pub atk: (i32, i32),
    pub nice: i8,
    /// How far away it notices the player.
    pub sight: i32,
    /// One-line description for the codex.
    pub man: &'static str,
}

static PLAYER: Proto = Proto {
    comm: "sh",
    glyph: '@',
    rss: 48,
    atk: (4, 7),
    nice: 0,
    sight: 9,
    man: "You. A small shell trying to get off a machine that is going down.",
};

static ORPHAN: Proto = Proto {
    comm: "orphan",
    glyph: 'o',
    rss: 8,
    atk: (1, 3),
    nice: -3,
    sight: 8,
    man: "Its parent exited without waiting. Quick, weak, and never moves in a straight line for long.",
};

static LEAK: Proto = Proto {
    comm: "leak",
    glyph: 'L',
    rss: 14,
    atk: (2, 5),
    nice: 4,
    sight: 6,
    man: "Allocates and never frees. Slow, but it keeps growing, which raises memory pressure and makes it the OOM killer's favourite.",
};

static WILD_POINTER: Proto = Proto {
    comm: "ptr",
    glyph: '*',
    rss: 10,
    atk: (5, 9),
    nice: 0,
    sight: 9,
    man: "Points somewhere it should not. Hits hard and can turn up at any address near you.",
};

static CHILD: Proto = Proto {
    comm: "sh",
    glyph: '&',
    rss: 8,
    atk: (2, 4),
    nice: 0,
    sight: 8,
    man: "Your fork. It takes a quarter of your memory with it, fights what you fight, and follows you.",
};

static OOM_KILLER: Proto = Proto {
    comm: "oom_kill",
    glyph: 'K',
    rss: 1,
    atk: (0, 0),
    nice: -2,
    sight: 99,
    man: "Arrives when memory runs out and kills whichever process holds the most. Walls do not stop it. Nothing does.",
};

impl Kind {
    pub fn proto(self) -> &'static Proto {
        match self {
            Kind::Player => &PLAYER,
            Kind::Orphan => &ORPHAN,
            Kind::Leak => &LEAK,
            Kind::WildPointer => &WILD_POINTER,
            Kind::Child => &CHILD,
            Kind::OomKiller => &OOM_KILLER,
        }
    }

    pub fn comm(self) -> &'static str {
        self.proto().comm
    }

    pub fn glyph(self) -> char {
        self.proto().glyph
    }

    pub fn faction(self) -> Faction {
        match self {
            Kind::Player => Faction::Player,
            Kind::Child => Faction::Ally,
            Kind::Orphan | Kind::Leak | Kind::WildPointer => Faction::Hostile,
            Kind::OomKiller => Faction::Kernel,
        }
    }
}

/// A memory leak stops growing at this size.
pub const LEAK_CAP: i32 = 64;
/// A leak grows by one megabyte every this many of its turns.
pub const LEAK_PERIOD: u32 = 2;

/// Something the player can ask the kernel to do.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Syscall {
    Fork,
    Kill,
    Mmap,
    Madvise,
}

impl Syscall {
    pub const ALL: [Syscall; 4] = [
        Syscall::Fork,
        Syscall::Kill,
        Syscall::Mmap,
        Syscall::Madvise,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Syscall::Fork => "fork",
            Syscall::Kill => "kill",
            Syscall::Mmap => "mmap",
            Syscall::Madvise => "madvise",
        }
    }

    /// CPU quantum spent. `mmap` through a wall costs [`MMAP_WALL_COST`]
    /// instead.
    pub fn cost(self) -> i32 {
        match self {
            Syscall::Fork => 6,
            Syscall::Kill => 4,
            Syscall::Mmap => 2,
            Syscall::Madvise => 0,
        }
    }

    /// Whether it needs a target cell.
    pub fn targeted(self) -> bool {
        matches!(self, Syscall::Kill | Syscall::Mmap)
    }

    /// Maximum distance to the target, in steps.
    pub fn range(self) -> i32 {
        match self {
            Syscall::Kill => 7,
            Syscall::Mmap => 2,
            Syscall::Fork | Syscall::Madvise => 0,
        }
    }

    /// A description short enough for a phone-width row.
    pub fn brief(self) -> &'static str {
        match self {
            Syscall::Fork => "child takes 1/4 of your RES",
            Syscall::Kill => "damage a process you see",
            Syscall::Mmap => "void or wall into floor",
            Syscall::Madvise => "shed 1/4 RES, lower OOM",
        }
    }

    pub fn man(self) -> &'static str {
        match self {
            Syscall::Fork => "Split off a child. It takes a quarter of your memory.",
            Syscall::Kill => "Signal a process you can see. Heavy damage at range.",
            Syscall::Mmap => "Map a page: turn nearby void or wall into floor.",
            Syscall::Madvise => "Give back a quarter of your memory to lower your OOM score.",
        }
    }
}

pub const MMAP_WALL_COST: i32 = 4;
/// Damage range of `kill`.
pub const KILL_DAMAGE: (i32, i32) = (7, 11);
/// How many forks the player may have alive at once.
pub const MAX_CHILDREN: usize = 2;
/// `fork` needs at least this much memory to split.
pub const FORK_MIN_RSS: i32 = 12;
/// `madvise` needs at least this much memory to give any back.
pub const MADVISE_MIN_RSS: i32 = 8;

/// Why the kernel refused a syscall. No time passes when it does.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Errno {
    /// Not enough CPU quantum, or too many children.
    Eagain,
    /// Not enough memory to do it.
    Enomem,
    /// Nothing to signal there.
    Esrch,
    /// The target is not yours to signal.
    Eperm,
    /// That target makes no sense for this call.
    Einval,
    /// Nowhere to put the result.
    Enospc,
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
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Region {
    Heap,
}

impl Region {
    pub fn name(self) -> &'static str {
        match self {
            Region::Heap => "heap",
        }
    }

    /// Base of the fake address range shown for cells of this region.
    pub fn base_addr(self) -> u32 {
        match self {
            Region::Heap => 0x5580_0000,
        }
    }

    pub fn for_depth(_depth: u32) -> Region {
        Region::Heap
    }
}

/// Reaching the exit of this depth wins the run.
pub const FINAL_DEPTH: u32 = 3;

/// Spawn weights for hostile kinds at a given depth.
pub fn spawn_table(depth: u32) -> [(Kind, u32); 3] {
    [
        (Kind::Orphan, 6),
        (Kind::Leak, 2 + depth),
        (Kind::WildPointer, depth.saturating_mul(2).saturating_sub(1)),
    ]
}

/// How many hostiles a floor starts with.
pub fn spawn_count(depth: u32) -> usize {
    (5 + 2 * depth) as usize
}

// ---- memory pressure -------------------------------------------------------

/// Total memory of a floor, in megabytes.
pub const FLOOR_RAM: i32 = 256;
/// Pressure, in permille, at which kswapd starts reclaiming the map.
pub const KSWAPD_ON: i32 = 600;
/// Pressure at which the log warns that the OOM killer is close.
pub const PRESSURE_CRITICAL: i32 = 800;
/// Pressure at which the OOM killer is invoked.
pub const OOM_ON: i32 = 900;
/// The OOM killer leaves once pressure is back below this.
pub const OOM_OFF: i32 = 800;

// The thresholds only make sense in this order, and every floor must start
// below the point where kswapd wakes.
const _: () = {
    assert!(KSWAPD_ON < PRESSURE_CRITICAL && PRESSURE_CRITICAL < OOM_ON);
    assert!(OOM_OFF < OOM_ON);
    assert!(start_pressure(1) < KSWAPD_ON && start_pressure(FINAL_DEPTH) < KSWAPD_ON);
};

/// Pressure a floor starts at, in permille.
pub const fn start_pressure(depth: u32) -> i32 {
    let d = if depth < 3 { depth } else { 3 };
    460 + 40 * d as i32
}

/// How fast the kernel itself leaks, in quarter-megabytes per tick.
pub fn kernel_leak_rate(depth: u32) -> i32 {
    1 + depth.min(10) as i32
}

/// How many cells kswapd reclaims in one tick at a given pressure.
pub fn reclaim_rate(pressure: i32) -> usize {
    if pressure < KSWAPD_ON {
        0
    } else {
        1 + ((pressure - KSWAPD_ON) / 50) as usize
    }
}

/// CPU quantum the player can bank.
pub const CPU_MAX: i32 = 12;
/// One point of quantum comes back every this many ticks.
pub const CPU_REGEN_PERIOD: u32 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comm_fits_the_top_column() {
        for kind in [
            Kind::Player,
            Kind::Orphan,
            Kind::Leak,
            Kind::WildPointer,
            Kind::Child,
            Kind::OomKiller,
        ] {
            assert!(kind.comm().len() <= 8, "{}", kind.comm());
            assert!(!kind.proto().man.is_empty());
        }
    }

    #[test]
    fn reclaim_speeds_up_with_pressure() {
        assert_eq!(reclaim_rate(KSWAPD_ON - 1), 0);
        assert_eq!(reclaim_rate(KSWAPD_ON), 1);
        assert!(reclaim_rate(OOM_ON) > reclaim_rate(KSWAPD_ON + 100));
    }
}
