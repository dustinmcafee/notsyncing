//! Static game content: what kinds of process exist and where they live.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Kind {
    Player,
    Orphan,
    Leak,
    WildPointer,
}

/// The fixed properties of a kind of process.
#[derive(Debug)]
pub struct Proto {
    /// Short process name, as `top` would show it.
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
    man: "Allocates and never frees. Slow, but it gets bigger every time it runs.",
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

impl Kind {
    pub fn proto(self) -> &'static Proto {
        match self {
            Kind::Player => &PLAYER,
            Kind::Orphan => &ORPHAN,
            Kind::Leak => &LEAK,
            Kind::WildPointer => &WILD_POINTER,
        }
    }

    pub fn comm(self) -> &'static str {
        self.proto().comm
    }

    pub fn glyph(self) -> char {
        self.proto().glyph
    }
}

/// A memory leak stops growing at this size.
pub const LEAK_CAP: i32 = 64;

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
