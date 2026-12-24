//! Every kind of process that can appear on a floor.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Kind {
    Player,
    /// A fork of the player.
    Child,
    Orphan,
    Leak,
    WildPointer,
    ForkBomb,
    Race,
    /// One half of a deadlock. They come in linked pairs.
    Mutex,
    Daemon,
    Supervisor,
    Zombie,
    Irq,
    Cron,
    Spinlock,
    /// Boss of the syscall gate.
    Scheduler,
    /// Boss of the NIC ring buffer.
    Watchdog,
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
    /// What a person would call it.
    pub name: &'static str,
    pub glyph: char,
    /// Starting resident memory, in megabytes. This is the entity's health.
    pub rss: i32,
    /// Inclusive damage range of its attack.
    pub atk: (i32, i32),
    pub nice: i8,
    /// How far away it notices the player.
    pub sight: i32,
    /// Codex entry.
    pub man: &'static str,
}

macro_rules! proto {
    ($comm:literal, $name:literal, $glyph:literal, $rss:literal, $atk:expr, $nice:literal, $sight:literal, $man:literal) => {
        Proto {
            comm: $comm,
            name: $name,
            glyph: $glyph,
            rss: $rss,
            atk: $atk,
            nice: $nice,
            sight: $sight,
            man: $man,
        }
    };
}

static PLAYER: Proto = proto!(
    "sh",
    "you",
    '@',
    48,
    (4, 7),
    0,
    9,
    "A small process trying to get off a machine that is going down."
);
static CHILD: Proto = proto!(
    "sh",
    "fork",
    '&',
    8,
    (2, 4),
    0,
    8,
    "Your fork. It takes a share of your memory with it, fights what you fight, and follows you. When it dies it stays in the process table until you wait() for it."
);
static ORPHAN: Proto = proto!(
    "orphan",
    "orphan",
    'o',
    8,
    (1, 3),
    -3,
    8,
    "Its parent exited without waiting. Quick, weak, and never moves in a straight line for long."
);
static LEAK: Proto = proto!(
    "leak",
    "memory leak",
    'L',
    14,
    (2, 5),
    4,
    6,
    "Allocates and never frees. Slow, but it keeps growing, which raises memory pressure and makes it the OOM killer's favourite. Leave one alive and you have bait."
);
static WILD_POINTER: Proto = proto!(
    "ptr",
    "wild pointer",
    '*',
    10,
    (5, 9),
    0,
    9,
    "Points somewhere it should not. Hits hard and can turn up at any address near you."
);
static FORK_BOMB: Proto = proto!(
    "forkbomb",
    "fork bomb",
    'f',
    12,
    (1, 3),
    0,
    7,
    "Splits in two every few turns once it has seen you. Each copy is weaker, and each copy is one more process holding memory. Deal with it early."
);
static RACE: Proto = proto!(
    "race",
    "race condition",
    'r',
    10,
    (3, 6),
    0,
    8,
    "Sometimes it gets two turns before you get one. Sometimes none. You cannot plan around it, only finish it."
);
static MUTEX: Proto = proto!(
    "mutex",
    "deadlock",
    'm',
    18,
    (1, 3),
    1,
    7,
    "Half of a deadlock. One alone is a nuisance. With both next to you, you cannot step away until one of them is gone."
);
static DAEMON: Proto = proto!(
    "daemon",
    "daemon",
    'D',
    12,
    (1, 3),
    0,
    7,
    "Never leaves its post and signals anything it can see. Kill it and it lingers as a zombie; its supervisor will start another."
);
static SUPERVISOR: Proto = proto!(
    "supervis",
    "supervisor",
    'S',
    20,
    (2, 4),
    -1,
    9,
    "Keeps its distance and restarts its dead daemons. Kill it and every zombie it has not reaped goes with it."
);
static ZOMBIE: Proto = proto!(
    "defunct",
    "zombie",
    'Z',
    1,
    (1, 2),
    8,
    6,
    "Already dead, so nothing you do hurts it. It goes when its parent is killed, or when it is written to /dev/null."
);
static IRQ: Proto = proto!(
    "irq",
    "interrupt",
    'i',
    5,
    (2, 4),
    -8,
    9,
    "Preempts everything. It will act twice before you act once, but one good hit ends it."
);
static CRON: Proto = proto!(
    "cronjob",
    "cron job",
    'c',
    14,
    (4, 7),
    -2,
    0,
    "Dormant until the schedule fires, every thirty ticks. Then every cron job on the floor comes for you at once, wherever you are, and goes quiet again."
);
static SPINLOCK: Proto = proto!(
    "spinlock",
    "spinlock",
    '0',
    14,
    (1, 2),
    0,
    2,
    "Does not move. Stand next to one and you spin: everything you do takes twice as long."
);
static SCHEDULER: Proto = proto!(
    "sched",
    "the Scheduler",
    'Q',
    88,
    (3, 6),
    1,
    14,
    "Decides who runs. It renices you so that you get fewer turns, and raises interrupts to fill the ones you lose. The gate opens when it stops."
);
static WATCHDOG: Proto = proto!(
    "watchdog",
    "the Watchdog",
    'W',
    128,
    (4, 7),
    2,
    14,
    "Bites anything that stops moving. Stand on one cell for three turns and it finds you from anywhere. It guards the way out."
);
static OOM_KILLER: Proto = proto!(
    "oom_kill",
    "the OOM killer",
    'K',
    1,
    (0, 0),
    8,
    99,
    "Arrives when memory runs out and kills whichever process holds the most. It is slow, and walls do not stop it. Nothing does. Outpace it to the exit, or stop being the biggest."
);

impl Kind {
    /// Everything that gets a codex entry, in the order it is listed.
    pub const CODEX: [Kind; 16] = [
        Kind::Child,
        Kind::Orphan,
        Kind::Leak,
        Kind::WildPointer,
        Kind::ForkBomb,
        Kind::Race,
        Kind::Mutex,
        Kind::Daemon,
        Kind::Supervisor,
        Kind::Zombie,
        Kind::Irq,
        Kind::Cron,
        Kind::Spinlock,
        Kind::Scheduler,
        Kind::Watchdog,
        Kind::OomKiller,
    ];

    pub fn proto(self) -> &'static Proto {
        match self {
            Kind::Player => &PLAYER,
            Kind::Child => &CHILD,
            Kind::Orphan => &ORPHAN,
            Kind::Leak => &LEAK,
            Kind::WildPointer => &WILD_POINTER,
            Kind::ForkBomb => &FORK_BOMB,
            Kind::Race => &RACE,
            Kind::Mutex => &MUTEX,
            Kind::Daemon => &DAEMON,
            Kind::Supervisor => &SUPERVISOR,
            Kind::Zombie => &ZOMBIE,
            Kind::Irq => &IRQ,
            Kind::Cron => &CRON,
            Kind::Spinlock => &SPINLOCK,
            Kind::Scheduler => &SCHEDULER,
            Kind::Watchdog => &WATCHDOG,
            Kind::OomKiller => &OOM_KILLER,
        }
    }

    pub fn comm(self) -> &'static str {
        self.proto().comm
    }

    pub fn name(self) -> &'static str {
        self.proto().name
    }

    pub fn glyph(self) -> char {
        self.proto().glyph
    }

    pub fn faction(self) -> Faction {
        match self {
            Kind::Player => Faction::Player,
            Kind::Child => Faction::Ally,
            Kind::OomKiller => Faction::Kernel,
            _ => Faction::Hostile,
        }
    }

    /// Damage does nothing to it.
    pub fn invulnerable(self) -> bool {
        matches!(self, Kind::Zombie | Kind::OomKiller)
    }

    /// The OOM killer never picks it.
    pub fn oom_immune(self) -> bool {
        matches!(
            self,
            Kind::Zombie | Kind::OomKiller | Kind::Scheduler | Kind::Watchdog
        )
    }

    /// It never leaves the cell it spawned on.
    pub fn stationary(self) -> bool {
        matches!(self, Kind::Daemon | Kind::Spinlock)
    }

    pub fn is_boss(self) -> bool {
        matches!(self, Kind::Scheduler | Kind::Watchdog)
    }
}

/// A memory leak stops growing at this size.
pub const LEAK_CAP: i32 = 64;
/// A leak grows by one megabyte every this many of its turns.
pub const LEAK_PERIOD: u32 = 2;
/// A fork bomb splits every this many of its turns while awake.
pub const FORK_BOMB_PERIOD: u16 = 5;
/// A fork bomb needs at least this much memory to split.
pub const FORK_BOMB_MIN_RSS: i32 = 4;
/// No floor holds more processes than this; spawners stop at the limit.
pub const PROCESS_LIMIT: usize = 36;
/// How far a daemon can signal.
pub const DAEMON_RANGE: i32 = 5;
/// A supervisor restarts one dead daemon every this many of its turns.
pub const SUPERVISOR_PERIOD: u16 = 20;
/// A supervisor backs away from anything friendly within this distance.
pub const SUPERVISOR_SHY: i32 = 4;
/// Cron jobs fire when the tick count is a multiple of this.
pub const CRON_PERIOD: u32 = 30;
/// How many of its turns a cron job stays active once fired.
pub const CRON_ACTIVE: u16 = 12;
/// The scheduler renices the player every this many of its turns.
pub const SCHED_RENICE_PERIOD: u16 = 8;
/// How long the scheduler's renice lasts, in ticks.
pub const SCHED_RENICE_TICKS: u16 = 6;
/// How much the scheduler adds to the player's nice value.
pub const SCHED_RENICE: i8 = 3;
/// The scheduler raises an interrupt every this many of its turns.
pub const SCHED_IRQ_PERIOD: u16 = 12;
/// It keeps at most this many interrupts alive.
pub const SCHED_IRQ_MAX: usize = 2;
/// Player turns on one cell before the watchdog bites.
pub const WATCHDOG_PATIENCE: u8 = 3;
/// Damage range of the watchdog's remote bite.
pub const WATCHDOG_BITE: (i32, i32) = (6, 9);
/// In interrupt context a new interrupt arrives every this many ticks.
pub const IRQ_STORM_PERIOD: u32 = 14;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_well_formed() {
        let mut glyphs = std::collections::BTreeSet::new();
        for kind in Kind::CODEX.into_iter().chain([Kind::Player]) {
            let p = kind.proto();
            assert!(p.comm.len() <= 8, "{} is too long for top", p.comm);
            assert!(!p.man.is_empty() && !p.name.is_empty());
            assert!(p.atk.0 <= p.atk.1);
            assert!(p.rss > 0);
            assert!(glyphs.insert(p.glyph), "glyph {:?} is used twice", p.glyph);
        }
    }

    #[test]
    fn bosses_and_the_undead_are_not_oom_targets() {
        for kind in Kind::CODEX {
            if kind.is_boss() || kind.invulnerable() {
                assert!(kind.oom_immune(), "{kind:?}");
            }
        }
        assert!(!Kind::Leak.oom_immune());
    }
}
