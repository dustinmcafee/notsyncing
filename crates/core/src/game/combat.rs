//! Damage, death and what a death sets in motion; and picking things up.

use super::Game;
use crate::RunState;
use crate::content::{self, FdItem, Kind, Loot, Perk};
use crate::entity::{Pickup, Pid};
use crate::event::Event;
use crate::grid::{Dir, Pos};
use crate::map::Tile;

/// How a process left the floor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Removal {
    /// Its memory ran out. It drops free pages.
    Killed,
    /// The OOM killer took it. Its memory goes back to the system.
    Oom,
    /// Written to /dev/null. Nothing is left.
    Deleted,
}

/// Which shared object each source hands out, as an index into the run's
/// shuffled order. Fixed per depth so that floors do not depend on play.
const PERK_SLOT_STACK: usize = 0;
const PERK_SLOT_PAGE_CACHE: usize = 1;
const PERK_SLOT_SCHEDULER: usize = 2;
const PERK_SLOT_SLAB: usize = 3;

impl Game {
    pub(super) fn floor_perk(&self) -> Option<Perk> {
        let slot = match self.region {
            content::Region::Stack => PERK_SLOT_STACK,
            content::Region::PageCache => PERK_SLOT_PAGE_CACHE,
            content::Region::Slab => PERK_SLOT_SLAB,
            _ => return None,
        };
        self.perk_order.get(slot).copied()
    }

    /// What gets through to the target. Hits on the player can be caught by
    /// a signal handler or blunted by a perk.
    fn mitigate(&mut self, target: Pid, dmg: i32, ev: &mut Vec<Event>) -> Option<i32> {
        if target != self.player {
            return Some(dmg);
        }
        if self.handlers > 0 {
            self.handlers -= 1;
            ev.push(Event::Caught {
                left: self.handlers,
            });
            return None;
        }
        Some(if self.has_perk(Perk::Libasan) {
            (dmg - 1).max(1)
        } else {
            dmg
        })
    }

    pub(crate) fn attack(&mut self, attacker: Pid, target: Pid, ev: &mut Vec<Event>) {
        let Some(a) = self.entity(attacker) else {
            return;
        };
        let attacker_kind = a.kind;
        let (lo, hi) = self.attack_of(a);
        let Some(t) = self.entity(target) else { return };
        if t.is_kernel() {
            return;
        }
        let (target_kind, pos) = (t.kind, t.pos);
        let rolled = self.rng.range(lo, hi);
        let Some(dmg) = self.mitigate(target, rolled, ev) else {
            return;
        };
        ev.push(Event::Hit {
            attacker,
            attacker_kind,
            target,
            target_kind,
            dmg,
            pos,
        });
        self.apply(target, dmg, attacker, attacker_kind, ev);
    }

    /// A ranged attack, such as a daemon's signal.
    pub(crate) fn shoot(&mut self, attacker: Pid, target: Pid, ev: &mut Vec<Event>) {
        let Some(a) = self.entity(attacker) else {
            return;
        };
        let (attacker_kind, from) = (a.kind, a.pos);
        let (lo, hi) = self.attack_of(a);
        let Some(t) = self.entity(target) else { return };
        let (target_kind, to) = (t.kind, t.pos);
        let rolled = self.rng.range(lo, hi);
        let Some(dmg) = self.mitigate(target, rolled, ev) else {
            return;
        };
        ev.push(Event::Shot {
            attacker,
            attacker_kind,
            target,
            target_kind,
            dmg,
            from,
            to,
        });
        self.apply(target, dmg, attacker, attacker_kind, ev);
    }

    /// The watchdog's remote bite.
    pub(super) fn bite(&mut self, dog: Pid, ev: &mut Vec<Event>) {
        let (lo, hi) = content::WATCHDOG_BITE;
        let rolled = self.rng.range(lo, hi);
        let Some(dmg) = self.mitigate(self.player, rolled, ev) else {
            return;
        };
        ev.push(Event::Lockup { dmg });
        self.apply(self.player, dmg, dog, Kind::Watchdog, ev);
    }

    /// Takes `dmg` off a process and handles its death.
    pub(crate) fn apply(
        &mut self,
        target: Pid,
        dmg: i32,
        by: Pid,
        by_kind: Kind,
        ev: &mut Vec<Event>,
    ) {
        let Some(t) = self.entity_mut(target) else {
            return;
        };
        // Being hit wakes anything, a dormant cron job included.
        if !t.awake {
            t.awake = true;
            if t.kind == Kind::Cron {
                t.timer = content::CRON_ACTIVE;
            }
        }
        if t.kind.invulnerable() {
            return;
        }
        t.rss -= dmg;
        let dead = t.rss <= 0;

        if target == self.player {
            self.stats.damage_taken += dmg;
            if dead {
                self.player_down(by, by_kind, ev);
            }
        } else if dead {
            self.remove(target, Removal::Killed, ev);
        }
    }

    fn player_down(&mut self, by: Pid, by_kind: Kind, ev: &mut Vec<Event>) {
        if let Some(slot) = self.fds.iter().position(|f| *f == Some(FdItem::CoreDump)) {
            self.fds[slot] = None;
            let pid = self.player;
            if let Some(p) = self.entity_mut(pid) {
                p.rss = content::CORE_RESTORE_RSS.min(p.rss_max);
                let rss = p.rss;
                ev.push(Event::CoreRestored { rss });
            }
            return;
        }
        self.state = RunState::Dead { by: by_kind };
        ev.push(Event::PlayerDied {
            by: by_kind,
            by_pid: by,
        });
    }

    /// Takes a process off the floor and deals with everything that follows
    /// from its going.
    pub(crate) fn remove(&mut self, pid: Pid, how: Removal, ev: &mut Vec<Event>) {
        let Some(i) = self.entities.iter().position(|e| e.pid == pid) else {
            return;
        };
        if pid == self.player {
            return;
        }
        let e = self.entities.remove(i);
        for other in &mut self.entities {
            if other.link == pid {
                other.link = 0;
            }
        }
        let was_hostile = e.kind.faction() == content::Faction::Hostile;

        if how == Removal::Killed {
            if was_hostile {
                self.stats.kills += 1;
            }
            if e.kind != Kind::Child {
                // A dead process's memory goes back to the free list.
                let freed = (e.rss_max / 4).max(1);
                self.drop_loot(e.pos, Loot::Pages(freed));
                ev.push(Event::Died {
                    pid,
                    kind: e.kind,
                    pos: e.pos,
                    freed,
                });
            }
        }

        match e.kind {
            Kind::Child => {
                // It stays in the process table until its parent waits.
                let rss = e.rss_max.max(1);
                self.dead_children.push(rss);
                ev.push(Event::ChildDied { pid, rss });
            }
            Kind::Daemon if how != Removal::Deleted => {
                let supervised = self
                    .entity(e.ppid)
                    .is_some_and(|s| s.kind == Kind::Supervisor);
                if supervised && self.entities.len() < content::PROCESS_LIMIT {
                    let zombie = self.spawn(Kind::Zombie, e.pos, e.vruntime);
                    if let Some(z) = self.entity_mut(zombie) {
                        z.ppid = e.ppid;
                        z.home = e.home;
                        z.awake = true;
                    }
                    ev.push(Event::Zombified {
                        pid: zombie,
                        pos: e.pos,
                    });
                }
            }
            Kind::Supervisor => {
                let before = self.entities.len();
                self.entities
                    .retain(|z| !(z.kind == Kind::Zombie && z.ppid == pid));
                let count = (before - self.entities.len()) as u32;
                if count > 0 {
                    ev.push(Event::Reaped { count });
                }
            }
            kind if kind.is_boss() => {
                self.stats.bosses += 1;
                let exit = self.map.exit;
                if self.map.tiles[exit] == Tile::Gate {
                    self.map.tiles[exit] = Tile::Exit;
                    self.map.seen[exit] = true;
                    ev.push(Event::GateOpened { pos: exit });
                }
                if kind == Kind::Scheduler
                    && let Some(perk) = self.perk_order.get(PERK_SLOT_SCHEDULER).copied()
                {
                    self.drop_loot(e.pos, Loot::Perk(perk));
                }
                // The scheduler's renice dies with it.
                self.slow = 0;
                self.refresh_nice();
            }
            _ => {}
        }
    }

    /// Leaves loot at `pos`, or on a neighbouring cell if `pos` already
    /// holds something else. Free pages pile onto free pages.
    pub(super) fn drop_loot(&mut self, pos: Pos, loot: Loot) {
        if let Loot::Pages(n) = loot
            && let Some(Pickup {
                loot: Loot::Pages(have),
                ..
            }) = self.pickups.iter_mut().find(|p| p.pos == pos)
        {
            *have += n;
            return;
        }
        let spot = std::iter::once(pos)
            .chain(Dir::ALL.into_iter().map(|d| pos.step(d)))
            .find(|p| self.map.tiles.get(*p) == Some(&Tile::Floor) && self.pickup_at(*p).is_none());
        if let Some(pos) = spot {
            self.pickups.push(Pickup { pos, loot });
        }
    }

    /// Picks up whatever lies at `pos`.
    pub(super) fn collect(&mut self, pos: Pos, ev: &mut Vec<Event>) {
        let Some(i) = self.pickups.iter().position(|p| p.pos == pos) else {
            return;
        };
        let pid = self.player;
        match self.pickups[i].loot {
            Loot::Pages(pages) => {
                if !self.class.uses_pages() {
                    return;
                }
                let pages = if self.has_perk(Perk::Libjemalloc) {
                    pages * 3 / 2
                } else {
                    pages
                };
                let Some(p) = self.entity_mut(pid) else {
                    return;
                };
                let missing = p.rss_max - p.rss;
                if pages <= missing {
                    p.rss += pages;
                } else {
                    // Surplus beyond a full heal grows the address space a little.
                    p.rss_max += (pages - missing) / 4;
                    p.rss = p.rss_max;
                }
                let (rss, rss_max) = (p.rss, p.rss_max);
                self.stats.pages_mapped += pages;
                ev.push(Event::Picked {
                    pos,
                    pages,
                    rss,
                    rss_max,
                });
            }
            Loot::ManPage(sys) => {
                if self.knows(sys) {
                    let cpu = content::MAN_PAGE_REFUND.min(content::CPU_MAX - self.cpu);
                    self.cpu += cpu;
                    ev.push(Event::Refund { sys, cpu });
                } else {
                    self.learned.push(sys);
                    ev.push(Event::Learned { sys });
                }
            }
            Loot::Fd(item) => {
                let Some(slot) = self.fds.iter().position(|f| f.is_none()) else {
                    ev.push(Event::FdFull { item });
                    return;
                };
                self.fds[slot] = Some(item);
                ev.push(Event::GotFd {
                    item,
                    fd: slot + content::FD_BASE,
                });
            }
            Loot::Perk(perk) => {
                if !self.has_perk(perk) {
                    self.perks.push(perk);
                }
                ev.push(Event::GotPerk { perk });
                match perk {
                    Perk::Libfast => self.refresh_nice(),
                    Perk::Libunwind => {
                        let exit = self.map.exit;
                        self.map.seen[exit] = true;
                    }
                    _ => {}
                }
            }
        }
        self.pickups.remove(i);
    }
}
