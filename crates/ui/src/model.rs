//! What the screens show, as plain data.
//!
//! The terminal view and the graphical view draw the same things in very
//! different ways. Everything they both need to know is worked out here,
//! once, so the two cannot disagree.

use crate::app::{
    Aim, App, CODEX_TABS, Effect, Floater, LogLine, Mode, PAUSE_ITEMS, PauseItem, SETTINGS_ITEMS,
    SettingsItem, TITLE_ITEMS, TitleItem,
};
use crate::profile::{Profile, RunRecord, WALK_SPEEDS, date_string};
use crate::theme::Tone;
use notsyncing_core::content::KSWAPD_ON;
use notsyncing_core::{Class, Entity, FdItem, Kind, Perk, Pos, Region, Syscall};

/// One row of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub label: &'static str,
    pub detail: String,
    pub selected: bool,
}

/// One row of the class list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassRow {
    pub class: Class,
    pub unlocked: bool,
    pub current: bool,
    pub selected: bool,
}

/// One entry of the codex: its name, and its text if it has been met.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodexEntry {
    pub name: String,
    pub glyph: Option<char>,
    /// The kind of process this entry is about, if it is about one.
    pub kind: Option<Kind>,
    pub text: Option<&'static str>,
    pub selected: bool,
}

/// Something currently affecting the player, as a short label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub tone: Tone,
    /// Must not be missed: a deadlock, for instance.
    pub alarm: bool,
}

/// Where a replay is in its playback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayStatus {
    pub index: usize,
    pub len: usize,
    pub paused: bool,
    pub step_ms: u32,
}

impl App {
    // ---- menus -------------------------------------------------------------

    pub fn title_rows(&self) -> Vec<MenuRow> {
        let p = &self.profile;
        TITLE_ITEMS
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let (label, detail) = match item {
                    TitleItem::Run => ("exec", format!("start a run as {}", p.class.comm())),
                    TitleItem::Daily => (
                        "daily",
                        if p.last_daily == Some(self.today) {
                            format!("{} (done, practice only)", date_string(self.today))
                        } else {
                            format!("{}: one seed, one try", date_string(self.today))
                        },
                    ),
                    TitleItem::Class => (
                        "class",
                        format!(
                            "{}  ({} of {} unlocked)",
                            p.class.comm(),
                            p.unlocked.len(),
                            Class::ALL.len()
                        ),
                    ),
                    TitleItem::Codex => (
                        "man",
                        format!("{} of {} entries", p.codex_found(), Profile::codex_total()),
                    ),
                    TitleItem::History => (
                        "history",
                        if p.runs == 0 {
                            "no runs yet".to_string()
                        } else {
                            format!(
                                "{} runs, {} escaped, best depth {}",
                                p.runs, p.wins, p.best_depth
                            )
                        },
                    ),
                    TitleItem::Settings => ("settings", format!("theme: {}", p.theme.name())),
                    TitleItem::Quit => ("exit", String::new()),
                };
                MenuRow {
                    label,
                    detail,
                    selected: i == self.menu,
                }
            })
            .collect()
    }

    pub fn class_rows(&self) -> Vec<ClassRow> {
        Class::ALL
            .into_iter()
            .enumerate()
            .map(|(i, class)| ClassRow {
                class,
                unlocked: self.profile.unlocked.contains(&class),
                current: class == self.profile.class,
                selected: i == self.class_cursor,
            })
            .collect()
    }

    /// The class the cursor is on in the class list.
    pub fn class_in_focus(&self) -> Class {
        Class::ALL[self.class_cursor.min(Class::ALL.len() - 1)]
    }

    /// Section names of the codex, and which one is open.
    pub fn codex_tabs(&self) -> (usize, [&'static str; 5]) {
        (self.codex_tab, CODEX_TABS)
    }

    pub fn codex_entries(&self) -> Vec<CodexEntry> {
        let p = &self.profile;
        let entry = |name: &str, glyph: Option<char>, text: &'static str, found: bool| CodexEntry {
            name: if found {
                name.to_string()
            } else {
                "???".to_string()
            },
            glyph: glyph.filter(|_| found),
            kind: None,
            text: found.then_some(text),
            selected: false,
        };
        let mut entries: Vec<CodexEntry> = match self.codex_tab {
            0 => Kind::CODEX
                .into_iter()
                .map(|k| {
                    let found = p.kinds.contains(&k);
                    CodexEntry {
                        kind: found.then_some(k),
                        ..entry(k.name(), Some(k.glyph()), k.proto().man, found)
                    }
                })
                .collect(),
            1 => Syscall::ALL
                .into_iter()
                .map(|s| entry(s.name(), Some(s.key()), s.man(), p.syscalls.contains(&s)))
                .collect(),
            2 => FdItem::ALL
                .into_iter()
                .map(|f| entry(f.name(), None, f.man(), p.items.contains(&f)))
                .collect(),
            3 => Perk::ALL
                .into_iter()
                .map(|k| entry(k.name(), None, k.man(), p.perks.contains(&k)))
                .collect(),
            _ => Region::ALL
                .into_iter()
                .map(|r| entry(r.title(), None, r.man(), p.regions.contains(&r)))
                .collect(),
        };
        if let Some(e) = entries.get_mut(self.codex_row) {
            e.selected = true;
        }
        entries
    }

    pub fn settings_rows(&self) -> Vec<MenuRow> {
        let p = &self.profile;
        SETTINGS_ITEMS
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let (label, detail) = match item {
                    SettingsItem::Sound => (
                        "sound",
                        crate::sound::SOUND_LEVELS[usize::from(p.sound) % 4].to_string(),
                    ),
                    SettingsItem::Music => {
                        ("music", if p.music { "on" } else { "off" }.to_string())
                    }
                    SettingsItem::Theme => ("theme", p.theme.name().to_string()),
                    SettingsItem::Walk => (
                        "walk speed",
                        WALK_SPEEDS
                            .iter()
                            .find(|(ms, _)| *ms == p.walk_ms)
                            .map_or("normal", |(_, n)| n)
                            .to_string(),
                    ),
                    SettingsItem::Tips => {
                        ("tips", if p.tips_on { "on" } else { "off" }.to_string())
                    }
                    SettingsItem::ResetTips => {
                        ("show tips again", format!("{} seen", p.tips.len()))
                    }
                    SettingsItem::Back => ("back", String::new()),
                };
                MenuRow {
                    label,
                    detail,
                    selected: i == self.settings_row,
                }
            })
            .collect()
    }

    /// The rows of the pause menu, with the current value of each setting.
    pub fn pause_rows(&self) -> Vec<MenuRow> {
        let settings = self.settings_rows();
        let setting = |item: SettingsItem| {
            let at = SETTINGS_ITEMS.iter().position(|i| *i == item).unwrap_or(0);
            settings[at].detail.clone()
        };
        PAUSE_ITEMS
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let (label, detail) = match item {
                    PauseItem::Resume => ("resume", String::new()),
                    PauseItem::Help => ("keys", String::new()),
                    PauseItem::Status => ("status", String::new()),
                    PauseItem::Sound => ("sound", setting(SettingsItem::Sound)),
                    PauseItem::Music => ("music", setting(SettingsItem::Music)),
                    PauseItem::Theme => ("theme", setting(SettingsItem::Theme)),
                    PauseItem::Walk => ("walk speed", setting(SettingsItem::Walk)),
                    PauseItem::Tips => ("tips", setting(SettingsItem::Tips)),
                    PauseItem::Abandon => ("abandon run", "back to the title".to_string()),
                    PauseItem::Exit => ("quit", "leave the game".to_string()),
                };
                MenuRow {
                    label,
                    detail,
                    selected: i == self.pause_row,
                }
            })
            .collect()
    }

    /// Finished runs, newest first, from the scroll position on.
    pub fn history_rows(&self) -> impl Iterator<Item = &RunRecord> {
        self.profile.history.iter().rev().skip(self.history_scroll)
    }

    // ---- play --------------------------------------------------------------

    /// Short labels for everything currently affecting the player.
    pub fn status_tags(&self) -> Vec<Tag> {
        let g = &self.game;
        let tag = |text: String, tone: Tone| Tag {
            text,
            tone,
            alarm: false,
        };
        let mut tags = Vec::new();
        if g.deadlocked() {
            tags.push(Tag {
                text: "DEADLOCK".to_string(),
                tone: Tone::Bad,
                alarm: true,
            });
        }
        if g.spinning() {
            tags.push(Tag {
                text: "SPINNING".to_string(),
                tone: Tone::Bad,
                alarm: true,
            });
        }
        if let Some(left) = g.panic_in() {
            tags.push(Tag {
                text: format!("PANIC in {left}t"),
                tone: Tone::Bad,
                alarm: true,
            });
        }
        if g.slow > 0 {
            tags.push(tag(format!("reniced {}t", g.slow), Tone::Bad));
        }
        if g.boost > 0 {
            tags.push(tag(format!("nice {}t", g.boost), Tone::Good));
        }
        if g.handlers > 0 {
            tags.push(tag(format!("handlers {}", g.handlers), Tone::Good));
        }
        if g.sigkill > 0 {
            tags.push(tag(format!("kill -9 x{}", g.sigkill), Tone::Warn));
        }
        if g.swapped > 0 {
            tags.push(tag(format!("swap {}M", g.swapped), Tone::Info));
        }
        if !g.dead_children.is_empty() {
            tags.push(tag(
                format!("defunct {}", g.dead_children.len()),
                Tone::Warn,
            ));
        }
        if g.still > 0
            && g.boss()
                .is_some_and(|b| b.awake && b.kind == Kind::Watchdog)
        {
            tags.push(tag(format!("still {}", g.still), Tone::Bad));
        }
        tags
    }

    /// How an entity is named: "you", or `comm[pid]`.
    pub fn who(&self, e: &Entity) -> String {
        if e.is_player() {
            "you".to_string()
        } else {
            format!("{}[{}]", self.game.comm(e), e.pid)
        }
    }

    /// Who the OOM killer is after, or would be, and whether it is already
    /// hunting. `None` while memory is plentiful and there is nothing worth
    /// saying.
    pub fn oom_note(&self) -> Option<(String, bool, bool)> {
        let g = &self.game;
        if !g.rules.pressure {
            return None;
        }
        let target = g.oom_target()?;
        let hunting = g.oom_killer().is_some();
        let forecast = g.ticks_to_oom();
        if !hunting && forecast.is_none() && g.pressure() < KSWAPD_ON {
            return None;
        }
        let text = match (hunting, forecast) {
            (true, _) => format!("K hunting {}", self.who(target)),
            // How long is left, if nothing changes.
            (false, Some(ticks)) => format!("oom> {} ~{ticks}t", self.who(target)),
            (false, None) => format!("oom> {}", self.who(target)),
        };
        Some((text, hunting, target.is_player()))
    }

    /// Processes in view. The OOM killer first, then highest OOM score.
    pub fn top_rows(&self) -> Vec<&Entity> {
        let g = &self.game;
        let mut rows: Vec<&Entity> = g.visible_entities().collect();
        rows.sort_by_key(|e| (!e.is_kernel(), std::cmp::Reverse(g.oom_score(e)), e.pid));
        rows
    }

    pub fn uptime(&self) -> String {
        let t = self.game.tick;
        format!("{:02}:{:02}", t / 60, t % 60)
    }

    /// The log, oldest line first.
    pub fn log_lines(&self) -> impl DoubleEndedIterator<Item = &LogLine> + ExactSizeIterator {
        self.log.iter()
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }

    /// Numbers and words drifting up from where something happened.
    pub fn floaters(&self) -> &[Floater] {
        &self.floaters
    }

    /// What is being aimed, where the cursor is, and the sensible targets.
    pub fn aim(&self) -> Option<(Aim, Pos, Vec<Pos>)> {
        match self.mode {
            Mode::Target { aim, cursor } => Some((aim, cursor, self.aim_targets(aim))),
            Mode::Normal => None,
        }
    }

    /// The name of whatever is being aimed.
    pub fn aim_label(&self, aim: Aim) -> &'static str {
        self.aim_name(aim)
    }

    /// Whether a syscall could be made right now at some target.
    pub fn can_call(&self, sys: Syscall) -> bool {
        self.usable(sys)
    }

    /// Performs a game action directly, as the replay viewer and automated
    /// play do. Returns whether it took any game time.
    pub fn perform(&mut self, action: notsyncing_core::Action) -> bool {
        self.act(action)
    }

    pub fn replay_status(&self) -> Option<ReplayStatus> {
        let v = self.viewer.as_ref()?;
        Some(ReplayStatus {
            index: v.index,
            len: v.replay.actions.len(),
            paused: v.paused,
            step_ms: crate::app::REPLAY_SPEEDS[v.speed],
        })
    }

    /// Classes the run that just ended unlocked.
    pub fn unlocked_now(&self) -> &[Class] {
        &self.unlocked_now
    }

    pub fn next_seed(&self) -> u64 {
        self.next_seed
    }

    pub fn today(&self) -> u32 {
        self.today
    }

    pub fn theme_id(&self) -> crate::theme::ThemeId {
        self.profile.theme
    }
}
