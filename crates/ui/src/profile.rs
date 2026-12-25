//! What persists between runs: unlocks, the codex, history and settings.

use crate::theme::ThemeId;
use crate::tips::Tip;
use notsyncing_core::{Class, Ending, FdItem, Game, Kind, Perk, Region, Syscall};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const PROFILE_VERSION: u32 = 1;
/// How many finished runs are kept.
pub const HISTORY_LEN: usize = 30;

/// One finished run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Days since 1970-01-01 when it ended.
    pub day: u32,
    pub seed: u64,
    pub class: Class,
    pub daily: bool,
    pub depth: u32,
    pub ticks: u32,
    pub kills: u32,
    pub oom_kills: u32,
    pub peak_rss: i32,
    pub ending: Ending,
}

impl RunRecord {
    pub fn of(game: &Game, day: u32, daily: bool) -> Self {
        RunRecord {
            day,
            seed: game.seed,
            class: game.class,
            daily,
            depth: game.depth,
            ticks: game.tick,
            kills: game.stats.kills,
            oom_kills: game.stats.oom_kills,
            peak_rss: game.stats.peak_rss,
            ending: game.state.into(),
        }
    }

    pub fn won(&self) -> bool {
        self.ending == Ending::Won
    }

    /// Whether this run meets a class's unlock condition.
    pub fn unlocks(&self, class: Class) -> bool {
        match class {
            Class::Sh => true,
            Class::Daemon => self.depth >= 3,
            Class::Cron => self.ticks >= 300,
            Class::Python => self.kills >= 30,
            Class::Rust => self.oom_kills >= 3,
            Class::Kthread => self.won(),
        }
    }
}

/// Walking speeds offered in settings, in milliseconds per step.
pub const WALK_SPEEDS: [(u32, &str); 3] = [(25, "fast"), (45, "normal"), (90, "slow")];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub version: u32,
    pub unlocked: BTreeSet<Class>,
    /// The class the next run will use.
    pub class: Class,
    // The codex: everything met so far.
    pub kinds: BTreeSet<Kind>,
    pub syscalls: BTreeSet<Syscall>,
    pub items: BTreeSet<FdItem>,
    pub perks: BTreeSet<Perk>,
    pub regions: BTreeSet<Region>,
    /// Finished runs, oldest first.
    pub history: Vec<RunRecord>,
    pub runs: u32,
    pub wins: u32,
    pub best_depth: u32,
    /// The day of the last daily run that counted, if there has been one.
    pub last_daily: Option<u32>,
    /// Hints already shown.
    pub tips: BTreeSet<Tip>,
    pub tips_on: bool,
    pub theme: ThemeId,
    pub walk_ms: u32,
    /// How loud: an index into `SOUND_LEVELS`, 0 being off.
    pub sound: u8,
    pub music: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            version: PROFILE_VERSION,
            unlocked: BTreeSet::from([Class::Sh]),
            class: Class::Sh,
            kinds: BTreeSet::new(),
            syscalls: BTreeSet::new(),
            items: BTreeSet::new(),
            perks: BTreeSet::new(),
            regions: BTreeSet::new(),
            history: Vec::new(),
            runs: 0,
            wins: 0,
            best_depth: 0,
            last_daily: None,
            tips: BTreeSet::new(),
            tips_on: true,
            theme: ThemeId::default(),
            walk_ms: WALK_SPEEDS[1].0,
            sound: 2,
            music: true,
        }
    }
}

impl Profile {
    /// Whether `json` is a profile at all. A file that is not must not be
    /// silently replaced by a fresh one.
    pub fn parses(json: &str) -> bool {
        serde_json::from_str::<Profile>(json).is_ok()
    }

    /// Reads a saved profile. Anything unreadable gives a fresh one, so a
    /// damaged file never stops the game from starting.
    pub fn from_json(json: &str) -> Profile {
        let mut profile: Profile = serde_json::from_str(json).unwrap_or_default();
        profile.repair();
        profile
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Puts right anything a hand-edited or older file could have wrong.
    fn repair(&mut self) {
        self.version = PROFILE_VERSION;
        self.unlocked.insert(Class::Sh);
        if !self.unlocked.contains(&self.class) {
            self.class = Class::Sh;
        }
        if !WALK_SPEEDS.iter().any(|(ms, _)| *ms == self.walk_ms) {
            self.walk_ms = WALK_SPEEDS[1].0;
        }
        self.sound = self.sound.min(crate::sound::SOUND_LEVELS.len() as u8 - 1);
        let excess = self.history.len().saturating_sub(HISTORY_LEN);
        self.history.drain(..excess);
    }

    /// Adds what a game in progress has shown to the codex. Returns whether
    /// anything was new.
    pub fn discover(&mut self, game: &Game) -> bool {
        !self.discover_kinds(game).is_empty() | self.discover_rest(game)
    }

    /// Adds the kinds of process a game has shown, and returns the ones
    /// never met before, in a stable order.
    pub fn discover_kinds(&mut self, game: &Game) -> Vec<Kind> {
        let new: Vec<Kind> = game
            .met
            .iter()
            .copied()
            .filter(|k| *k != Kind::Player && !self.kinds.contains(k))
            .collect();
        self.kinds.extend(new.iter().copied());
        new
    }

    fn discover_rest(&mut self, game: &Game) -> bool {
        let before = self.codex_found();
        self.syscalls.extend(game.learned.iter().copied());
        self.items.extend(game.fds.iter().flatten().copied());
        self.perks.extend(game.perks.iter().copied());
        self.regions.insert(game.region);
        self.codex_found() != before
    }

    /// Records a finished run and returns the classes it unlocked.
    pub fn record(&mut self, run: RunRecord) -> Vec<Class> {
        self.runs += 1;
        self.wins += u32::from(run.won());
        self.best_depth = self.best_depth.max(run.depth);
        if run.daily {
            self.last_daily = Some(run.day);
        }
        let new: Vec<Class> = Class::ALL
            .into_iter()
            .filter(|c| !self.unlocked.contains(c) && run.unlocks(*c))
            .collect();
        self.unlocked.extend(new.iter().copied());
        self.history.push(run);
        self.repair();
        new
    }

    pub fn codex_found(&self) -> usize {
        self.kinds.len()
            + self.syscalls.len()
            + self.items.len()
            + self.perks.len()
            + self.regions.len()
    }

    pub fn codex_total() -> usize {
        Kind::CODEX.len()
            + Syscall::ALL.len()
            + FdItem::ALL.len()
            + Perk::ALL.len()
            + Region::ALL.len()
    }
}

/// The calendar date of a day number, as `(year, month, day)`.
pub fn civil_date(days_since_epoch: u32) -> (i32, u32, u32) {
    // Howard Hinnant's days-to-civil algorithm.
    let z = i64::from(days_since_epoch) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

pub fn date_string(days_since_epoch: u32) -> String {
    let (y, m, d) = civil_date(days_since_epoch);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(depth: u32, ticks: u32, kills: u32, oom_kills: u32, ending: Ending) -> RunRecord {
        RunRecord {
            day: 20_000,
            seed: 1,
            class: Class::Sh,
            daily: false,
            depth,
            ticks,
            kills,
            oom_kills,
            peak_rss: 48,
            ending,
        }
    }

    #[test]
    fn a_fresh_profile_has_only_the_shell() {
        let p = Profile::default();
        assert_eq!(p.unlocked.iter().copied().collect::<Vec<_>>(), [Class::Sh]);
        assert_eq!((p.runs, p.codex_found()), (0, 0));
        assert_eq!(Profile::codex_total(), 16 + 12 + 6 + 7 + 8);
        assert!(p.tips_on);
    }

    #[test]
    fn each_class_unlocks_on_its_own_condition() {
        let dead = Ending::Killed(Kind::Leak);
        let cases = [
            (run(3, 10, 0, 0, dead), vec![Class::Daemon]),
            (run(1, 300, 0, 0, dead), vec![Class::Cron]),
            (run(1, 10, 30, 0, dead), vec![Class::Python]),
            (run(1, 10, 0, 3, dead), vec![Class::Rust]),
            (run(1, 10, 0, 0, Ending::Won), vec![Class::Kthread]),
            (run(2, 299, 29, 2, dead), vec![]),
        ];
        for (record, expected) in cases {
            let mut p = Profile::default();
            assert_eq!(p.record(record), expected);
            // The same feat again unlocks nothing new.
            let again = p.history[0].clone();
            assert_eq!(p.record(again), vec![]);
        }
        // One great run can unlock several at once.
        let mut p = Profile::default();
        assert_eq!(p.record(run(8, 900, 45, 3, Ending::Won)).len(), 5);
        assert_eq!((p.runs, p.wins, p.best_depth), (1, 1, 8));
    }

    #[test]
    fn history_is_capped_and_keeps_the_newest() {
        let mut p = Profile::default();
        for i in 0..(HISTORY_LEN as u32 + 12) {
            p.record(run(1, i, 0, 0, Ending::Unfinished));
        }
        assert_eq!(p.history.len(), HISTORY_LEN);
        assert_eq!(p.history.last().unwrap().ticks, HISTORY_LEN as u32 + 11);
        assert_eq!(p.runs, HISTORY_LEN as u32 + 12);
    }

    #[test]
    fn profiles_survive_a_round_trip_and_bad_input() {
        let mut p = Profile::default();
        p.record(run(8, 900, 45, 3, Ending::Won));
        p.tips.insert(Tip::Start);
        p.theme = ThemeId::Amber;
        p.class = Class::Rust;
        assert_eq!(Profile::from_json(&p.to_json()), p);

        assert_eq!(Profile::from_json("not json at all"), Profile::default());
        assert_eq!(Profile::from_json("{}"), Profile::default());
        // A file that selects a class it has not unlocked, with a nonsense
        // speed, is put right rather than trusted.
        let odd = Profile::from_json(r#"{"class":"Kthread","walk_ms":7,"unlocked":[]}"#);
        assert_eq!(odd.class, Class::Sh);
        assert_eq!(odd.walk_ms, WALK_SPEEDS[1].0);
        assert!(odd.unlocked.contains(&Class::Sh));
        // Unknown fields from a newer version are ignored.
        assert_eq!(
            Profile::from_json(r#"{"runs":4,"some_future_field":true}"#).runs,
            4
        );
    }

    #[test]
    fn the_codex_fills_in_from_play() {
        let mut p = Profile::default();
        let g = Game::new(1, Class::Sh);
        assert!(p.discover(&g));
        assert!(!p.discover(&g), "nothing new the second time");
        assert_eq!(p.syscalls.len(), 4);
        assert!(p.regions.contains(&Region::Heap));
        assert!(!p.kinds.contains(&Kind::Player));
    }

    #[test]
    fn day_numbers_convert_to_calendar_dates() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(59), (1970, 3, 1));
        assert_eq!(civil_date(11_016), (2000, 2, 29));
        assert_eq!(civil_date(11_017), (2000, 3, 1));
        assert_eq!(date_string(20_811), "2026-12-24");
    }
}
