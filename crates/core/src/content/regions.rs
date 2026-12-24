//! The eight regions of the machine, top to bottom.

use super::Kind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Region {
    Heap,
    Stack,
    Libs,
    PageCache,
    Gate,
    Slab,
    Irq,
    Ring,
}

/// Something the floor generator places.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spawn {
    One(Kind),
    /// Two linked mutexes.
    MutexPair,
    /// A supervisor and two daemons.
    Service,
}

/// Reaching the exit of this depth wins the run.
pub const FINAL_DEPTH: u32 = Region::ALL.len() as u32;

impl Region {
    pub const ALL: [Region; 8] = [
        Region::Heap,
        Region::Stack,
        Region::Libs,
        Region::PageCache,
        Region::Gate,
        Region::Slab,
        Region::Irq,
        Region::Ring,
    ];

    /// Depths start at 1. Anything past the end is the last region.
    pub fn for_depth(depth: u32) -> Region {
        let i = (depth.max(1) - 1).min(FINAL_DEPTH - 1) as usize;
        Region::ALL[i]
    }

    pub fn depth(self) -> u32 {
        Region::ALL.iter().position(|r| *r == self).unwrap_or(0) as u32 + 1
    }

    /// Short name, for status lines.
    pub fn name(self) -> &'static str {
        match self {
            Region::Heap => "heap",
            Region::Stack => "stack",
            Region::Libs => "libs",
            Region::PageCache => "pagecache",
            Region::Gate => "syscall",
            Region::Slab => "slab",
            Region::Irq => "irq",
            Region::Ring => "nic",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Region::Heap => "Userland Heap",
            Region::Stack => "The Stack",
            Region::Libs => "Shared Libraries",
            Region::PageCache => "Page Cache",
            Region::Gate => "Syscall Gate",
            Region::Slab => "Slab Allocator",
            Region::Irq => "Interrupt Context",
            Region::Ring => "NIC Ring Buffer",
        }
    }

    /// Logged on arrival: the one thing to know about this place.
    pub fn intro(self) -> &'static str {
        match self {
            Region::Heap => "brk: the heap is badly fragmented. Find the exit >",
            Region::Stack => "stack: frames unwind behind you. kswapd works double here",
            Region::Libs => "ld.so: jump slots (^) come out somewhere else",
            Region::PageCache => "page cache: plenty lying around, all of it reclaimable",
            Region::Gate => "entering kernel mode. The gate stays shut while sched runs",
            Region::Slab => "slab: objects in rows. Mind the locks",
            Region::Irq => "BUG: scheduling while atomic. You cannot wait here",
            Region::Ring => "eth0: link is up. The watchdog is awake. Keep moving",
        }
    }

    pub fn man(self) -> &'static str {
        match self {
            Region::Heap => {
                "Caves of whatever malloc left behind. Orphans and leaks live here. It is the gentlest part of the machine and it is already running out of memory."
            }
            Region::Stack => {
                "Long frames stacked one on another, joined by narrow return addresses. What you leave behind is reclaimed twice as fast as anywhere else."
            }
            Region::Libs => {
                "Rooms and corridors, mapped read-only into everything. Jump slots carry you to wherever they were bound. A supervisor keeps its daemons running here."
            }
            Region::PageCache => {
                "A grid of identical pages. More free memory on the floor than anywhere, and kswapd takes it back at double speed. Cron jobs run on the half minute."
            }
            Region::Gate => {
                "The boundary. One open hall and the Scheduler, which will not let anything through while it is running."
            }
            Region::Slab => {
                "Kernel objects laid out in rows. Spinlocks hold what stands beside them, and mutexes come in pairs."
            }
            Region::Irq => {
                "Open ground, a storm of interrupts, and one rule: nothing here may sleep. Waiting is refused."
            }
            Region::Ring => {
                "A ring of buffers around the transmit queue. The Watchdog guards it and bites anything that stops moving. Past it is the wire."
            }
        }
    }

    /// Base of the fake address range shown for cells of this region.
    pub fn base_addr(self) -> u32 {
        match self {
            Region::Heap => 0x5580_0000,
            Region::Stack => 0x7ffc_0000,
            Region::Libs => 0x7f3a_0000,
            Region::PageCache => 0x8880_0000,
            Region::Gate => 0xffff_0000,
            Region::Slab => 0xc900_0000,
            Region::Irq => 0xfe00_0000,
            Region::Ring => 0xfee0_0000,
        }
    }

    /// The boss whose death opens the gate, if this floor has one.
    pub fn boss(self) -> Option<Kind> {
        match self {
            Region::Gate => Some(Kind::Scheduler),
            Region::Ring => Some(Kind::Watchdog),
            _ => None,
        }
    }

    /// `Wait` is refused here.
    pub fn no_wait(self) -> bool {
        self == Region::Irq
    }

    /// kswapd reclaims this many times its usual rate.
    pub fn reclaim_mult(self) -> usize {
        match self {
            Region::Stack | Region::PageCache => 2,
            _ => 1,
        }
    }

    /// Reclaiming the map can relieve at most this much memory on a floor.
    /// Each cell is a quarter of a megabyte, so this is also how much of the
    /// map can go: once it is spent kswapd stops.
    pub const fn reclaim_credit_mb(self) -> i32 {
        match self {
            Region::Stack | Region::PageCache => 60,
            _ => 40,
        }
    }

    /// Pressure the floor starts at, in permille.
    pub const fn start_pressure(self) -> i32 {
        match self {
            Region::Heap => 450,
            Region::Stack => 510,
            Region::Libs => 520,
            Region::PageCache => 530,
            Region::Gate => 480,
            Region::Slab => 540,
            Region::Irq => 550,
            Region::Ring => 480,
        }
    }

    /// How fast the kernel itself leaks here, in quarter-megabytes per tick.
    pub fn kernel_leak_rate(self) -> i32 {
        match self {
            Region::Heap | Region::Stack | Region::Gate => 2,
            Region::Libs | Region::PageCache | Region::Slab | Region::Ring => 3,
            Region::Irq => 4,
        }
    }

    /// The kernel's leak grows by a quarter-megabyte per tick for every this
    /// many ticks spent on the floor, so that staying always ends with the
    /// OOM killer. Zero where the floor's guardian is the clock instead.
    pub fn kernel_leak_ramp(self) -> u32 {
        match self {
            Region::Heap => 40,
            Region::Stack => 120,
            Region::Libs => 38,
            Region::PageCache => 55,
            Region::Slab => 42,
            Region::Irq => 32,
            Region::Gate | Region::Ring => 0,
        }
    }

    /// Weighted choices for the floor's ordinary hostiles.
    pub fn spawn_table(self) -> &'static [(Spawn, u32)] {
        use Kind::*;
        use Spawn::*;
        match self {
            Region::Heap => &[(One(Orphan), 6), (One(Leak), 3), (One(WildPointer), 1)],
            Region::Stack => &[
                (One(Orphan), 4),
                (One(Leak), 2),
                (One(WildPointer), 3),
                (One(Race), 3),
            ],
            Region::Libs => &[
                (One(Orphan), 3),
                (One(WildPointer), 3),
                (One(Leak), 2),
                (One(ForkBomb), 2),
                (One(Race), 2),
            ],
            Region::PageCache => &[
                (One(Leak), 4),
                (One(ForkBomb), 2),
                (One(Race), 3),
                (One(Cron), 3),
                (One(Orphan), 2),
            ],
            Region::Gate => &[(One(Irq), 2), (One(Race), 1)],
            Region::Slab => &[
                (One(Spinlock), 4),
                (One(Cron), 2),
                (One(WildPointer), 3),
                (One(Leak), 2),
                (MutexPair, 2),
            ],
            Region::Irq => &[
                (One(Irq), 6),
                (One(Race), 3),
                (One(WildPointer), 2),
                (One(Leak), 1),
            ],
            Region::Ring => &[(One(Cron), 2), (One(Irq), 3), (One(Spinlock), 1)],
        }
    }

    /// How many picks from the spawn table the floor gets.
    pub fn spawn_budget(self) -> usize {
        match self {
            Region::Heap => 9,
            Region::Stack => 10,
            Region::Libs => 8,
            Region::PageCache => 10,
            Region::Gate => 2,
            Region::Slab => 8,
            Region::Irq => 9,
            Region::Ring => 3,
        }
    }

    /// Placed on every floor of this region, on top of the table picks.
    pub fn guaranteed(self) -> &'static [Spawn] {
        match self {
            Region::Libs => &[Spawn::Service],
            Region::Slab => &[Spawn::MutexPair, Spawn::Service],
            Region::Ring => &[Spawn::MutexPair],
            _ => &[],
        }
    }

    /// Inclusive range of free-page piles on the floor.
    pub fn page_piles(self) -> (i32, i32) {
        match self {
            Region::PageCache => (9, 12),
            Region::Gate | Region::Ring => (5, 7),
            _ => (4, 6),
        }
    }

    /// A shared object lies somewhere on the floor.
    pub fn has_perk(self) -> bool {
        matches!(self, Region::Stack | Region::PageCache | Region::Slab)
    }

    /// A man page lies somewhere on the floor.
    pub fn has_man_page(self) -> bool {
        self != Region::Ring
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depths_map_onto_regions_in_order() {
        assert_eq!(FINAL_DEPTH, 8);
        for (i, region) in Region::ALL.into_iter().enumerate() {
            assert_eq!(Region::for_depth(i as u32 + 1), region);
            assert_eq!(region.depth(), i as u32 + 1);
            assert!(region.name().len() <= 9);
            assert!(region.intro().len() <= 64, "{}", region.intro());
        }
        assert_eq!(Region::for_depth(0), Region::Heap);
        assert_eq!(Region::for_depth(99), Region::Ring);
    }

    #[test]
    fn spawn_tables_only_hold_ordinary_hostiles() {
        for region in Region::ALL {
            assert!(!region.spawn_table().is_empty());
            for (spawn, weight) in region.spawn_table() {
                assert!(*weight > 0);
                if let Spawn::One(kind) = spawn {
                    assert!(
                        !kind.is_boss() && !kind.oom_immune(),
                        "{kind:?} in a spawn table"
                    );
                    assert_eq!(kind.faction(), super::super::Faction::Hostile);
                }
            }
        }
        assert_eq!(Region::Gate.boss(), Some(Kind::Scheduler));
        assert_eq!(Region::Ring.boss(), Some(Kind::Watchdog));
        assert!(
            !Region::Ring.has_man_page(),
            "nothing to learn on the last floor"
        );
    }
}
