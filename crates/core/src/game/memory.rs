//! Memory pressure, kswapd, and the OOM killer.

use super::Game;
use super::combat::Removal;
use crate::RunState;
use crate::content::{self, FLOOR_RAM, KSWAPD_ON, Kind, OOM_ON, PRESSURE_CRITICAL};
use crate::entity::{Entity, OOM_KILLER_PID, Pid};
use crate::event::Event;
use crate::grid::Pos;
use crate::map::Tile;

/// A pressure stage is only left once pressure is this far below its
/// threshold, so the log does not flap around a boundary.
const STAGE_HYSTERESIS: i32 = 50;
/// The OOM killer appears this far from its first target.
pub(super) const OOM_SPAWN_RING: std::ops::RangeInclusive<i32> = 10..=14;

impl Game {
    /// Memory in use on this floor, in megabytes: every process's resident
    /// memory plus what the kernel holds.
    pub fn mem_used(&self) -> i32 {
        (self.process_rss() + self.kmem_q.div_euclid(4)).max(0)
    }

    pub(super) fn process_rss(&self) -> i32 {
        self.entities
            .iter()
            .filter(|e| !e.is_kernel())
            .map(|e| e.rss.max(0))
            .sum()
    }

    /// Memory pressure in permille of the floor's RAM.
    pub fn pressure(&self) -> i32 {
        if !self.rules.pressure {
            return 0;
        }
        (self.mem_used() * 1000 / FLOOR_RAM).clamp(0, 1000)
    }

    /// An entity's OOM score: its share of memory, plus a penalty while the
    /// player is running at raised priority. `None` if the OOM killer would
    /// never pick it.
    pub fn oom_score(&self, e: &Entity) -> Option<i32> {
        if e.is_player() {
            if self.class.oom_immune() {
                return None;
            }
            let penalty = if self.boost > 0 {
                content::NICE_OOM_PENALTY
            } else {
                0
            };
            return e.base_oom_score().map(|s| (s + penalty).min(1000));
        }
        e.base_oom_score()
    }

    /// Who the OOM killer would take right now: the highest score, and on a
    /// tie the newest process.
    pub fn oom_target(&self) -> Option<&Entity> {
        self.entities
            .iter()
            .filter_map(|e| self.oom_score(e).map(|s| (s, e)))
            .max_by_key(|(score, e)| (*score, e.pid))
            .map(|(_, e)| e)
    }

    pub fn oom_killer(&self) -> Option<&Entity> {
        self.entity(OOM_KILLER_PID)
    }

    pub(super) fn memory_tick(&mut self, ev: &mut Vec<Event>) {
        if !self.rules.pressure {
            return;
        }
        self.floor_ticks += 1;
        self.kmem_q += self.leak_rate();
        // kswapd works only while there is something left for it to free.
        // After that the map stops going, and nothing holds pressure back.
        let wanted = content::reclaim_rate(self.pressure()) * self.region.reclaim_mult();
        if wanted > 0 && self.reclaim_left > 0 {
            self.reclaim(wanted.min(self.reclaim_left as usize), ev);
            if self.reclaim_left == 0 {
                ev.push(Event::ReclaimSpent);
            }
        }

        let permille = self.pressure();
        let stage = Self::stage_for(permille);
        if stage > self.pressure_stage {
            self.pressure_stage = stage;
            ev.push(Event::Pressure { permille, stage });
        } else if Self::stage_for(permille + STAGE_HYSTERESIS) < self.pressure_stage {
            self.pressure_stage = stage;
        }

        if permille >= OOM_ON && self.oom_killer().is_none() {
            self.invoke_oom(ev);
        }

        // Out of memory with nobody to kill is how a machine really ends. It
        // can only happen to a player the OOM killer will not touch.
        if permille >= 1000 && self.oom_target().is_none() {
            self.panic_ticks += 1;
            let left = content::PANIC_GRACE.saturating_sub(self.panic_ticks);
            if left == 0 {
                self.state = RunState::Dead {
                    by: Kind::OomKiller,
                };
                ev.push(Event::Panic);
            } else if self.panic_ticks == 1 || left.is_multiple_of(10) || left == 5 {
                ev.push(Event::PanicSoon { left });
            }
        } else {
            self.panic_ticks = 0;
        }
    }

    /// What the kernel leaks this tick, in quarter-megabytes: the region's
    /// rate, plus more the longer the floor has been running. Nothing here
    /// can be held for ever.
    pub fn leak_rate(&self) -> i32 {
        let base = self.region.kernel_leak_rate();
        match self.region.kernel_leak_ramp() {
            0 => base,
            ramp => base + (self.floor_ticks / ramp) as i32,
        }
    }

    /// Ticks until the OOM killer is called if nothing else changes: nobody
    /// dies, nothing is shed, and kswapd frees nothing more. `None` if it is
    /// already here, or further off than is worth saying.
    pub fn ticks_to_oom(&self) -> Option<u32> {
        if !self.rules.pressure || self.oom_killer().is_some() {
            return None;
        }
        let rss = self.process_rss();
        let pressure = |kmem_q: i32| (rss + kmem_q.div_euclid(4)).max(0) * 1000 / FLOOR_RAM;
        let base = self.region.kernel_leak_rate();
        let ramp = self.region.kernel_leak_ramp();
        let mut kmem_q = self.kmem_q;
        for t in 1..=content::OOM_FORECAST {
            let floor_ticks = self.floor_ticks + t;
            kmem_q += base
                + if ramp == 0 {
                    0
                } else {
                    (floor_ticks / ramp) as i32
                };
            if pressure(kmem_q) >= OOM_ON {
                return Some(t);
            }
        }
        None
    }

    fn stage_for(permille: i32) -> u8 {
        if permille >= PRESSURE_CRITICAL {
            2
        } else if permille >= KSWAPD_ON {
            1
        } else {
            0
        }
    }

    /// Cells kswapd may take: floor the player has seen, is not looking at,
    /// has not pinned, and nobody is standing on. Unexplored cells were
    /// never faulted in, so there is nothing there to reclaim.
    pub fn reclaimable(&self, p: Pos) -> bool {
        self.map.tiles[p] == Tile::Floor
            && self.map.seen[p]
            && !self.map.visible[p]
            && !self.map.locked[p]
            && self.entity_at(p).is_none()
    }

    /// kswapd: evicts up to `wanted` cells, least recently seen first.
    fn reclaim(&mut self, wanted: usize, ev: &mut Vec<Event>) {
        let mut candidates: Vec<(u32, i32, i32)> = self
            .map
            .tiles
            .positions()
            .filter(|&p| self.reclaimable(p))
            .map(|p| (self.map.last_used[p], p.y, p.x))
            .collect();
        if candidates.is_empty() {
            return;
        }
        candidates.sort_unstable();
        candidates.truncate(wanted);
        let cells: Vec<Pos> = candidates.iter().map(|&(_, y, x)| Pos::new(x, y)).collect();
        for &p in &cells {
            self.map.tiles[p] = Tile::Void;
            self.kmem_q -= 1;
            self.reclaim_left -= 1;
        }
        self.pickups.retain(|k| !cells.contains(&k.pos));
        self.stats.reclaimed += cells.len() as u32;
        ev.push(Event::Reclaimed { cells });
    }

    fn invoke_oom(&mut self, ev: &mut Vec<Event>) {
        let Some(target) = self.oom_target() else {
            return;
        };
        let (target_pid, target_kind, target_pos) = (target.pid, target.kind, target.pos);
        let score = self.oom_score(target).unwrap_or(0);

        let free = |p: &Pos| self.entity_at(*p).is_none();
        let mut ring: Vec<Pos> = self
            .map
            .tiles
            .positions()
            .filter(|p| OOM_SPAWN_RING.contains(&p.cheb(target_pos)) && free(p))
            .collect();
        if ring.is_empty() {
            // A tiny map: take the furthest free cell instead.
            let far = self
                .map
                .tiles
                .positions()
                .filter(free)
                .max_by_key(|p| (p.cheb(target_pos), p.y, p.x));
            ring.extend(far);
        }
        let Some(&pos) = self.rng.pick(&ring) else {
            return;
        };
        let killer = Entity::spawn(OOM_KILLER_PID, Kind::OomKiller, pos, self.timer_vruntime);
        self.entities.push(killer);
        ev.push(Event::OomInvoked {
            target: target_pid,
            target_kind,
            score,
            pos,
        });
    }

    /// The OOM killer reaches its target. There is no saving throw: SIGKILL
    /// cannot be caught, and it leaves no core.
    pub(crate) fn oom_kill(&mut self, victim: Pid, ev: &mut Vec<Event>) {
        if victim == self.player {
            self.state = RunState::Dead {
                by: Kind::OomKiller,
            };
            ev.push(Event::PlayerDied {
                by: Kind::OomKiller,
                by_pid: OOM_KILLER_PID,
            });
            return;
        }
        let Some(v) = self.entity(victim) else { return };
        let (kind, rss, pos) = (v.kind, v.rss, v.pos);
        self.stats.oom_kills += 1;
        ev.push(Event::OomKill {
            pid: victim,
            kind,
            rss,
            pos,
        });
        // Its memory goes straight back to the system: nothing is dropped.
        self.remove(victim, Removal::Oom, ev);
    }

    /// Sets the kernel's share so that the floor starts at its intended
    /// pressure for a player of nominal size, whatever the floor's other
    /// processes happen to weigh. A player carrying more memory than that
    /// starts the floor under more pressure.
    pub(super) fn reset_pressure(&mut self) {
        let target_mb = self.region.start_pressure() * FLOOR_RAM / 1000;
        let others = self.process_rss() - self.player().rss.max(0);
        self.kmem_q = (target_mb - others - content::NOMINAL_PLAYER_RSS) * 4;
        self.reclaim_left = self.region.reclaim_credit_mb() * 4;
        self.pressure_stage = 0;
        self.floor_ticks = 0;
        self.panic_ticks = 0;
    }
}
