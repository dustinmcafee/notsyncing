//! Moving between floors and filling a new one.

use super::{Game, floor_rng};
use crate::content::{self, Class, FdItem, Kind, Loot, Perk, Region, Spawn};
use crate::entity::Pickup;
use crate::grid::Pos;
use crate::map::Tile;
use crate::mapgen;
use crate::path::{self, UNREACHABLE};
use crate::rng::Rng;

/// Hostiles are not placed closer than this many steps to the entry.
const SAFE_SPAWN_DISTANCE: u16 = 10;

impl Game {
    pub(super) fn enter_depth(&mut self, depth: u32) {
        self.depth = depth;
        self.region = Region::for_depth(depth);
        self.map = mapgen::generate(self.region, &mut floor_rng(self.seed, depth, 0));
        let pid = self.player;
        // Forks, hostiles and the OOM killer all stay behind.
        self.entities.retain(|e| e.pid == pid);
        self.pickups.clear();
        let entry = self.map.entry;
        if let Some(p) = self.entity_mut(pid) {
            p.pos = entry;
        }
        self.arrive();
    }

    /// Sets up the floor the player has just reached.
    pub(super) fn arrive(&mut self) {
        if self.rules.populate {
            self.populate();
        }
        // A gate with no guardian has nothing to wait for.
        if self.map.gate_shut() && self.boss().is_none() {
            let exit = self.map.exit;
            self.map.tiles[exit] = Tile::Exit;
        }
        self.reset_pressure();
        if self.class == Class::Daemon {
            self.handlers = self.handlers.max(content::DAEMON_START_HANDLERS);
        }
        self.still = 0;
        self.execed = false;
        self.refresh_nice();
        self.update_fov();
        if self.has_perk(Perk::Libunwind) {
            let exit = self.map.exit;
            self.map.seen[exit] = true;
        }
    }

    /// Places this floor's hostiles and loot. Everything here is drawn from
    /// the floor's own random stream, so it does not depend on earlier play.
    fn populate(&mut self) {
        let mut rng = floor_rng(self.seed, self.depth, 1);
        let (w, h) = (self.map.w(), self.map.h());
        let entry = self.map.entry;
        let flow = path::flow_map(w, h, &[entry], |p| self.map.passable(p));
        let mut spots: Vec<Pos> = self
            .map
            .tiles
            .positions()
            .filter(|&p| {
                self.map.tiles[p] == Tile::Floor
                    && flow[p] != UNREACHABLE
                    && flow[p] >= SAFE_SPAWN_DISTANCE
            })
            .collect();
        rng.shuffle(&mut spots);
        let now = self.player().vruntime;

        // The boss stands guard a few steps from the way out.
        if let Some(boss) = self.region.boss() {
            let exit = self.map.exit;
            let to_exit = path::flow_map(w, h, &[exit], |p| self.map.passable(p));
            let best = (0..spots.len())
                .filter(|&i| (3..UNREACHABLE).contains(&to_exit[spots[i]]))
                .min_by_key(|&i| (to_exit[spots[i]], spots[i].y, spots[i].x));
            if let Some(i) = best {
                let pos = spots.swap_remove(i);
                self.spawn(boss, pos, now);
            }
        }

        let table = self.region.spawn_table();
        let picks: Vec<Spawn> = self
            .region
            .guaranteed()
            .iter()
            .copied()
            .chain((0..self.region.spawn_budget()).filter_map(|_| rng.weighted(table)))
            .collect();
        for spawn in picks {
            self.place(spawn, &mut spots, now);
        }

        // Loot.
        let (lo, hi) = self.region.page_piles();
        for _ in 0..rng.range(lo, hi) {
            let Some(pos) = spots.pop() else { break };
            self.pickups.push(Pickup {
                pos,
                loot: Loot::Pages(rng.range(4, 10)),
            });
        }
        let man = self
            .region
            .has_man_page()
            .then(|| self.man_order.get(self.depth as usize - 1).copied())
            .flatten();
        if let (Some(sys), Some(pos)) = (man, spots.pop()) {
            self.pickups.push(Pickup {
                pos,
                loot: Loot::ManPage(sys),
            });
        }
        for _ in 0..1 + rng.below(2) {
            let Some(pos) = spots.pop() else { break };
            self.pickups.push(Pickup {
                pos,
                loot: Loot::Fd(random_fd(&mut rng)),
            });
        }
        if let (Some(perk), Some(pos)) = (self.floor_perk(), spots.pop()) {
            self.pickups.push(Pickup {
                pos,
                loot: Loot::Perk(perk),
            });
        }
    }

    fn place(&mut self, spawn: Spawn, spots: &mut Vec<Pos>, now: u64) {
        match spawn {
            Spawn::One(kind) => {
                if let Some(pos) = spots.pop() {
                    self.spawn(kind, pos, now);
                }
            }
            Spawn::MutexPair => {
                let Some(a_pos) = spots.pop() else { return };
                let Some(b_pos) = take_nearest(spots, a_pos, 2, 8) else {
                    return;
                };
                let a = self.spawn(Kind::Mutex, a_pos, now);
                let b = self.spawn(Kind::Mutex, b_pos, now);
                if let Some(e) = self.entity_mut(a) {
                    e.link = b;
                }
                if let Some(e) = self.entity_mut(b) {
                    e.link = a;
                }
            }
            Spawn::Service => {
                let Some(pos) = spots.pop() else { return };
                let supervisor = self.spawn(Kind::Supervisor, pos, now);
                for _ in 0..2 {
                    let Some(post) = take_nearest(spots, pos, 3, 12) else {
                        break;
                    };
                    let daemon = self.spawn(Kind::Daemon, post, now);
                    if let Some(e) = self.entity_mut(daemon) {
                        e.ppid = supervisor;
                        e.home = post;
                    }
                }
            }
        }
    }
}

/// Removes and returns the spot nearest to `near` whose distance from it is
/// within `min..=max`, falling back to any spot at all.
fn take_nearest(spots: &mut Vec<Pos>, near: Pos, min: i32, max: i32) -> Option<Pos> {
    let best = (0..spots.len())
        .filter(|&i| (min..=max).contains(&spots[i].cheb(near)))
        .min_by_key(|&i| (spots[i].cheb(near), spots[i].y, spots[i].x));
    match best {
        Some(i) => Some(spots.swap_remove(i)),
        None => spots.pop(),
    }
}

fn random_fd(rng: &mut Rng) -> FdItem {
    const WEIGHTS: [(FdItem, u32); 6] = [
        (FdItem::DevNull, 3),
        (FdItem::DevZero, 4),
        (FdItem::DevUrandom, 2),
        (FdItem::Swapfile, 3),
        (FdItem::CoreDump, 1),
        (FdItem::CapKill, 2),
    ];
    rng.weighted(&WEIGHTS).unwrap_or(FdItem::DevZero)
}
