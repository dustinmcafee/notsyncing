//! What the game wants heard. Nothing here makes a noise: the app queues
//! [`Cue`]s and describes the [`Scene`], and a frontend with a sound device
//! hands both to the synthesiser in the `audio` crate.

use notsyncing_core::{Event, Pid, Pos, Region};

/// Every distinct sound effect.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Sound {
    // The interface.
    MenuMove,
    MenuSelect,
    MenuBack,
    // Moving and fighting.
    Step,
    Bump,
    Hit,
    Hurt,
    Caught,
    Kill,
    ForkLost,
    Wake,
    // Syscalls and items.
    Fork,
    Signal,
    Sigkill,
    Map,
    Shed,
    Nice,
    Lock,
    Pipe,
    Handler,
    Trace,
    Swap,
    Exec,
    Reap,
    Item,
    Denied,
    // Things picked up.
    Pages,
    Learn,
    GotItem,
    Perk,
    // The machine.
    Teleport,
    Reclaim,
    Pressure,
    OomInvoked,
    OomKill,
    OomDone,
    PanicTick,
    Irq,
    Lockup,
    Split,
    GateOpen,
    Descend,
    // Endings.
    Death,
    Panic,
    Win,
    Unlock,
}

impl Sound {
    pub const ALL: [Sound; 46] = [
        Sound::MenuMove,
        Sound::MenuSelect,
        Sound::MenuBack,
        Sound::Step,
        Sound::Bump,
        Sound::Hit,
        Sound::Hurt,
        Sound::Caught,
        Sound::Kill,
        Sound::ForkLost,
        Sound::Wake,
        Sound::Fork,
        Sound::Signal,
        Sound::Sigkill,
        Sound::Map,
        Sound::Shed,
        Sound::Nice,
        Sound::Lock,
        Sound::Pipe,
        Sound::Handler,
        Sound::Trace,
        Sound::Swap,
        Sound::Exec,
        Sound::Reap,
        Sound::Item,
        Sound::Denied,
        Sound::Pages,
        Sound::Learn,
        Sound::GotItem,
        Sound::Perk,
        Sound::Teleport,
        Sound::Reclaim,
        Sound::Pressure,
        Sound::OomInvoked,
        Sound::OomKill,
        Sound::OomDone,
        Sound::PanicTick,
        Sound::Irq,
        Sound::Lockup,
        Sound::Split,
        Sound::GateOpen,
        Sound::Descend,
        Sound::Death,
        Sound::Panic,
        Sound::Win,
        Sound::Unlock,
    ];
}

/// One sound to play, and where it is heard from: -100 is hard left, 100
/// hard right, 0 the middle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cue {
    pub sound: Sound,
    pub pan: i8,
}

impl Cue {
    pub fn centre(sound: Sound) -> Cue {
        Cue { sound, pan: 0 }
    }

    /// A sound at a map cell, heard from where the player stands.
    pub fn at(sound: Sound, pos: Pos, listener: Pos) -> Cue {
        let pan = ((pos.x - listener.x) * 11).clamp(-100, 100) as i8;
        Cue { sound, pan }
    }
}

/// What the music should be about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    /// The title screen and the menus off it.
    Menu,
    /// A run, on a floor of this region.
    Floor(Region),
    /// The run is over.
    Ended { won: bool },
}

/// The state the soundtrack follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scene {
    pub mood: Mood,
    /// Memory pressure, in permille.
    pub pressure: u16,
    /// The OOM killer is on the floor and it is the player it wants.
    pub hunted: bool,
    /// A guardian is awake.
    pub boss: bool,
    /// A menu is up over the run.
    pub paused: bool,
}

/// How loud: 0 is off.
pub const SOUND_LEVELS: [&str; 4] = ["off", "low", "medium", "high"];

/// The sound for something that happened in the game, if it has one.
pub fn cue_for(event: &Event, player: Pid, listener: Pos) -> Option<Cue> {
    let at = |sound, pos: &Pos| Some(Cue::at(sound, *pos, listener));
    let here = |sound| Some(Cue::centre(sound));
    match event {
        Event::Moved { pid, .. } if *pid == player => here(Sound::Step),
        Event::Bump { .. } => here(Sound::Bump),
        Event::Hit { target, pos, .. }
        | Event::Shot {
            target, to: pos, ..
        } => {
            if *target == player {
                here(Sound::Hurt)
            } else {
                at(Sound::Hit, pos)
            }
        }
        Event::Signalled { pos, sigkill, .. } => at(
            if *sigkill {
                Sound::Sigkill
            } else {
                Sound::Signal
            },
            pos,
        ),
        Event::Caught { .. } => here(Sound::Caught),
        Event::Died { pos, .. } => at(Sound::Kill, pos),
        Event::ChildDied { .. } => here(Sound::ForkLost),
        Event::Woke { pos, .. } => at(Sound::Wake, pos),
        Event::Teleported { to, .. } | Event::Jumped { to, .. } => at(Sound::Teleport, to),
        Event::Descended { .. } => here(Sound::Descend),
        Event::PlayerDied { .. } => here(Sound::Death),
        Event::Panic => here(Sound::Panic),
        Event::Won => here(Sound::Win),
        Event::Denied { .. } | Event::Errno { .. } | Event::FdFull { .. } => here(Sound::Denied),
        Event::Picked { .. } => here(Sound::Pages),
        Event::Learned { .. } => here(Sound::Learn),
        Event::GotFd { .. } => here(Sound::GotItem),
        Event::GotPerk { .. } => here(Sound::Perk),
        Event::Forked { .. } => here(Sound::Fork),
        Event::Mapped { pos, .. } => at(Sound::Map, pos),
        Event::Madvised { .. } => here(Sound::Shed),
        Event::Boosted { .. } => here(Sound::Nice),
        Event::Locked { .. } => here(Sound::Lock),
        Event::Piped { .. } => here(Sound::Pipe),
        Event::Handler { .. } => here(Sound::Handler),
        Event::Traced { pos, .. } => at(Sound::Trace, pos),
        Event::Swapped { .. } => here(Sound::Swap),
        Event::Execed { .. } => here(Sound::Exec),
        Event::Waited { .. } => here(Sound::Reap),
        Event::Deleted { .. }
        | Event::Zeroed { .. }
        | Event::Scrambled { .. }
        | Event::SwappedOut { .. }
        | Event::CapArmed { .. }
        | Event::CoreRestored { .. } => here(Sound::Item),
        Event::Split { pos, .. } => at(Sound::Split, pos),
        Event::IrqRaised { pos, .. } => at(Sound::Irq, pos),
        Event::Lockup { .. } => here(Sound::Lockup),
        Event::GateOpened { .. } => here(Sound::GateOpen),
        Event::Pressure { .. } | Event::ReclaimSpent => here(Sound::Pressure),
        Event::Reclaimed { cells } => cells.first().and_then(|c| at(Sound::Reclaim, c)),
        Event::OomInvoked { pos, .. } => at(Sound::OomInvoked, pos),
        Event::OomKill { pos, .. } => at(Sound::OomKill, pos),
        Event::OomDone { .. } => here(Sound::OomDone),
        Event::PanicSoon { .. } => here(Sound::PanicTick),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notsyncing_core::PLAYER_PID;

    #[test]
    fn every_sound_is_listed_once() {
        let mut all = Sound::ALL.to_vec();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), Sound::ALL.len());
        assert_eq!(*all.last().unwrap(), Sound::Unlock);
    }

    #[test]
    fn sounds_are_placed_left_and_right_of_the_listener() {
        let me = Pos::new(10, 10);
        assert_eq!(Cue::at(Sound::Hit, me, me).pan, 0);
        assert!(Cue::at(Sound::Hit, Pos::new(13, 4), me).pan > 0);
        assert!(Cue::at(Sound::Hit, Pos::new(7, 20), me).pan < 0);
        assert_eq!(Cue::at(Sound::Hit, Pos::new(60, 10), me).pan, 100);
        assert_eq!(Cue::at(Sound::Hit, Pos::new(-40, 10), me).pan, -100);
    }

    #[test]
    fn what_happens_to_the_player_is_heard_in_the_middle() {
        let me = Pos::new(10, 10);
        let hurt = Event::Hit {
            attacker: 7,
            attacker_kind: notsyncing_core::Kind::Orphan,
            target: PLAYER_PID,
            target_kind: notsyncing_core::Kind::Player,
            dmg: 3,
            pos: Pos::new(12, 10),
        };
        assert_eq!(
            cue_for(&hurt, PLAYER_PID, me),
            Some(Cue::centre(Sound::Hurt))
        );
        let hit = Event::Hit {
            attacker: PLAYER_PID,
            attacker_kind: notsyncing_core::Kind::Player,
            target: 7,
            target_kind: notsyncing_core::Kind::Orphan,
            dmg: 3,
            pos: Pos::new(12, 10),
        };
        let cue = cue_for(&hit, PLAYER_PID, me).unwrap();
        assert_eq!(cue.sound, Sound::Hit);
        assert!(cue.pan > 0);
        // Somebody else walking makes no sound.
        let other = Event::Moved {
            pid: 7,
            from: me,
            to: me,
        };
        assert_eq!(cue_for(&other, PLAYER_PID, me), None);
    }
}
