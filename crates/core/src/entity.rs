//! Processes: the player and everything else that takes turns.

use crate::content::{FLOOR_RAM, Faction, Kind};
use crate::grid::Pos;
use serde::{Deserialize, Serialize};

pub type Pid = u32;

pub const PLAYER_PID: Pid = 4242;
/// The OOM killer runs as a low-numbered kernel thread.
pub const OOM_KILLER_PID: Pid = 71;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    pub pid: Pid,
    /// Parent process, or 0 if it has none.
    pub ppid: Pid,
    pub kind: Kind,
    pub pos: Pos,
    /// Resident memory in megabytes. This is health: at zero the process dies.
    pub rss: i32,
    pub rss_max: i32,
    pub nice: i8,
    /// Virtual runtime; see [`crate::sched`].
    pub vruntime: u64,
    /// Hostiles sleep until they notice the player.
    pub awake: bool,
    /// Turns taken so far.
    pub age: u32,
}

impl Entity {
    pub fn spawn(pid: Pid, kind: Kind, pos: Pos, now: u64) -> Self {
        let proto = kind.proto();
        Entity {
            pid,
            ppid: 0,
            kind,
            pos,
            rss: proto.rss,
            rss_max: proto.rss,
            nice: proto.nice,
            vruntime: now,
            awake: kind.faction() != Faction::Hostile,
            age: 0,
        }
    }

    pub fn is_player(&self) -> bool {
        self.kind == Kind::Player
    }

    pub fn faction(&self) -> Faction {
        self.kind.faction()
    }

    pub fn is_hostile(&self) -> bool {
        self.faction() == Faction::Hostile
    }

    /// The player or one of their forks.
    pub fn is_friend(&self) -> bool {
        matches!(self.faction(), Faction::Player | Faction::Ally)
    }

    pub fn is_kernel(&self) -> bool {
        self.faction() == Faction::Kernel
    }

    pub fn comm(&self) -> &'static str {
        self.kind.comm()
    }

    pub fn glyph(&self) -> char {
        self.kind.glyph()
    }

    /// The more memory a process holds, the likelier the OOM killer picks
    /// it: its share of the floor's memory, scaled to 0..=1000 as the kernel
    /// does. Kernel threads have no score and are never picked.
    pub fn oom_score(&self) -> Option<i32> {
        (!self.is_kernel()).then(|| (self.rss.max(0) * 1000 / FLOOR_RAM).clamp(0, 1000))
    }
}

/// Free page frames lying on the floor. Walking over them maps them into
/// your address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pickup {
    pub pos: Pos,
    pub pages: i32,
}
