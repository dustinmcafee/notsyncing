//! One-time hints, shown in the log the first time each situation comes up.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Tip {
    Start,
    Hostile,
    Hurt,
    Pages,
    Pressure,
    Reclaim,
    Critical,
    OomYou,
    OomOther,
    ManPage,
    Fd,
    Perk,
    Gate,
    Leak,
    Zombie,
    Deadlock,
    Spinlock,
    NoWait,
    Watchdog,
    JumpSlot,
    ChildDied,
    Quantum,
}

impl Tip {
    pub const ALL: [Tip; 22] = [
        Tip::Start,
        Tip::Hostile,
        Tip::Hurt,
        Tip::Pages,
        Tip::Pressure,
        Tip::Reclaim,
        Tip::Critical,
        Tip::OomYou,
        Tip::OomOther,
        Tip::ManPage,
        Tip::Fd,
        Tip::Perk,
        Tip::Gate,
        Tip::Leak,
        Tip::Zombie,
        Tip::Deadlock,
        Tip::Spinlock,
        Tip::NoWait,
        Tip::Watchdog,
        Tip::JumpSlot,
        Tip::ChildDied,
        Tip::Quantum,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Tip::Start => {
                "Walk into things to hit them. Find > to go deeper: s explores for you. ? lists the keys."
            }
            Tip::Hostile => "It has seen you. top, on the right, lists every process in view.",
            Tip::Hurt => "RES is your health. Walk over + to map free pages back in.",
            Tip::Pages => {
                "Memory is health, strength and OOM score at once: the fuller you are, the harder you hit and the likelier the OOM killer picks you."
            }
            Tip::Pressure => {
                "Past 60% pressure, kswapd evicts ground you have seen but are not looking at, oldest first."
            }
            Tip::Reclaim => {
                "The shaded cells are reclaimed. Press m to map one back, or find another way."
            }
            Tip::Critical => {
                "At 90% the OOM killer K comes for whoever holds the most memory. It is slow and nothing stops it: shed memory, or get to the exit first."
            }
            Tip::OomYou => {
                "It is coming for YOU. Press d to shed memory until something else is bigger, or leave the floor."
            }
            Tip::OomOther => {
                "It is coming for something bigger than you. Stay smaller and let it work."
            }
            Tip::ManPage => {
                "A new syscall. The sys panel lists what you know and what each costs in CPU."
            }
            Tip::Fd => "File descriptors are one-use items. Press the number to use one.",
            Tip::Perk => "Shared objects last the whole run. Press c to see everything you carry.",
            Tip::Gate => "The way out is shut until this floor's guardian is dead.",
            Tip::Leak => {
                "L is a leak: slow, and always growing. It drives pressure up, and it makes good OOM bait."
            }
            Tip::Zombie => {
                "Z cannot be hurt. Kill its supervisor S and every zombie it has goes with it."
            }
            Tip::Deadlock => "Two linked mutexes beside you hold you in place. Break one of them.",
            Tip::Spinlock => {
                "Next to a spinlock 0, everything you do takes twice as long. Kill it or step away."
            }
            Tip::NoWait => {
                "Nothing may sleep in interrupt context: you cannot wait here. Keep moving."
            }
            Tip::Watchdog => "W bites if you spend three turns on one cell. Hit, step, hit.",
            Tip::JumpSlot => "^ is a jump slot. Step on one and you come out at its partner.",
            Tip::ChildDied => {
                "A dead fork keeps its slot in the process table until you wait() for it."
            }
            Tip::Quantum => {
                "Syscalls cost CPU quantum, and it comes back slowly. Spend it where it counts."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tip_is_listed_once_and_says_something() {
        let mut all = Tip::ALL.to_vec();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), Tip::ALL.len());
        for tip in Tip::ALL {
            assert!(tip.text().len() > 20 && tip.text().len() < 150, "{tip:?}");
        }
    }
}
