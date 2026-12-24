//! Processes: the player and everything else that takes turns.

use crate::content::{FLOOR_RAM, Faction, Kind, Loot};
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
    /// Turns left fighting for the player under `ptrace`.
    pub puppet: u16,
    /// A countdown whose meaning depends on the kind.
    pub timer: u16,
    /// The other half of a mutex pair, or 0.
    pub link: Pid,
    /// The post of a daemon, or of the daemon a zombie used to be.
    pub home: Pos,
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
            puppet: 0,
            timer: 0,
            link: 0,
            home: pos,
        }
    }

    pub fn is_player(&self) -> bool {
        self.kind == Kind::Player
    }

    /// Which side it is on right now. A traced hostile counts as an ally.
    pub fn faction(&self) -> Faction {
        match self.kind.faction() {
            Faction::Hostile if self.puppet > 0 => Faction::Ally,
            faction => faction,
        }
    }

    pub fn is_hostile(&self) -> bool {
        self.faction() == Faction::Hostile
    }

    /// The player, one of their forks, or something they have traced.
    pub fn is_friend(&self) -> bool {
        matches!(self.faction(), Faction::Player | Faction::Ally)
    }

    pub fn is_kernel(&self) -> bool {
        self.faction() == Faction::Kernel
    }

    pub fn glyph(&self) -> char {
        self.kind.glyph()
    }

    /// Share of the floor's memory, scaled to 0..=1000 as the kernel does.
    /// `None` for kinds the OOM killer never picks.
    pub fn base_oom_score(&self) -> Option<i32> {
        (!self.kind.oom_immune()).then(|| (self.rss.max(0) * 1000 / FLOOR_RAM).clamp(0, 1000))
    }
}

/// Something lying on the floor. Walking over it picks it up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pickup {
    pub pos: Pos,
    pub loot: Loot,
}
