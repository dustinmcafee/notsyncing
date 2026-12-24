//! The run: all mutable state, and the one function that advances it.

use crate::ai::{self, Flows};
use crate::content::{
    self, CPU_MAX, CPU_REGEN_PERIOD, Errno, FINAL_DEPTH, FLOOR_RAM, FORK_MIN_RSS, KILL_DAMAGE,
    KSWAPD_ON, Kind, MADVISE_MIN_RSS, MAX_CHILDREN, MMAP_WALL_COST, OOM_ON, PRESSURE_CRITICAL,
    Region, Syscall,
};
use crate::entity::{Entity, OOM_KILLER_PID, PLAYER_PID, Pickup, Pid};
use crate::event::Event;
use crate::fov;
use crate::grid::{Dir, Pos};
use crate::map::{Map, Tile};
use crate::mapgen;
use crate::path::{self, UNREACHABLE};
use crate::rng::Rng;
use crate::sched;
use serde::{Deserialize, Serialize};

/// Virtual time charged for an ordinary action at nice 0.
pub const ACTION_COST: u32 = 100;
/// Virtual time between world ticks.
pub const TICK: u64 = 100;
pub const FOV_RADIUS: i32 = 9;

/// Hostiles are not placed closer than this many steps to the entry.
const SAFE_SPAWN_DISTANCE: u16 = 10;
/// Hard cap on scheduler iterations per step, as a guard against a bug
/// turning into a hang.
const MAX_SCHED_ITERATIONS: usize = 100_000;
/// Reclaiming the map can relieve at most this much memory per floor.
const RECLAIM_CREDIT_MB: i32 = 40;
/// A pressure stage is only left once pressure is this far below its
/// threshold, so the log does not flap around a boundary.
const STAGE_HYSTERESIS: i32 = 50;
/// The OOM killer appears this far from its first target.
const OOM_SPAWN_RING: std::ops::RangeInclusive<i32> = 10..=14;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Action {
    Move(Dir),
    Wait,
    /// Take the exit. Only valid while standing on it.
    Descend,
    Fork,
    /// Signal the process standing on this cell.
    Kill(Pos),
    /// Turn this void or wall cell into floor.
    Mmap(Pos),
    Madvise,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RunState {
    Playing,
    Dead { by: Kind },
    Won,
}

/// Switches for whole mechanics, for tutorials and tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Rules {
    /// Memory pressure, kswapd and the OOM killer.
    pub pressure: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { pressure: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Actions the player has taken that cost time.
    pub turns: u32,
    pub kills: u32,
    pub peak_rss: i32,
    pub pages_mapped: i32,
    pub damage_taken: i32,
    pub syscalls: u32,
    /// Cells lost to kswapd.
    pub reclaimed: u32,
    /// Processes the OOM killer took instead of you.
    pub oom_kills: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub seed: u64,
    pub rules: Rules,
    pub(crate) rng: Rng,
    pub depth: u32,
    pub region: Region,
    pub map: Map,
    /// Every live process, the player included, in spawn order.
    pub entities: Vec<Entity>,
    pub pickups: Vec<Pickup>,
    pub player: Pid,
    next_pid: Pid,
    /// World ticks elapsed. One tick is one nice-0 action.
    pub tick: u32,
    timer_vruntime: u64,
    /// CPU quantum available for syscalls.
    pub cpu: i32,
    /// Memory held by the kernel itself, in quarter-megabytes. Grows every
    /// tick; shrinks when kswapd reclaims a cell.
    kmem_q: i32,
    kmem_floor_q: i32,
    pressure_stage: u8,
    pub state: RunState,
    pub stats: Stats,
}

enum Actor {
    Timer,
    Entity(Pid),
}

/// An independent random stream for one aspect of one floor. Floors depend
/// only on the run seed and depth, never on what the player did earlier, so
/// everyone playing the same seed sees the same floors.
fn floor_rng(seed: u64, depth: u32, stream: u64) -> Rng {
    Rng::new(
        seed ^ u64::from(depth).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ stream.wrapping_mul(0xD1B5_4A32_D192_ED03),
    )
}

impl Game {
    pub fn new(seed: u64) -> Self {
        Self::with_rules(seed, Rules::default())
    }

    pub fn with_rules(seed: u64, rules: Rules) -> Self {
        let region = Region::for_depth(1);
        let map = mapgen::generate(region, &mut floor_rng(seed, 1, 0));
        let player = Entity::spawn(PLAYER_PID, Kind::Player, map.entry, 0);
        let mut game = Game {
            seed,
            rules,
            rng: Rng::new(seed),
            depth: 1,
            region,
            map,
            stats: Stats {
                peak_rss: player.rss,
                ..Stats::default()
            },
            entities: vec![player],
            pickups: Vec::new(),
            player: PLAYER_PID,
            next_pid: PLAYER_PID + 1,
            tick: 0,
            timer_vruntime: TICK,
            cpu: CPU_MAX,
            kmem_q: 0,
            kmem_floor_q: 0,
            pressure_stage: 0,
            state: RunState::Playing,
        };
        game.populate();
        game.reset_pressure();
        game.update_fov();
        game
    }

    // ---- queries ---------------------------------------------------------

    pub fn entity(&self, pid: Pid) -> Option<&Entity> {
        self.entities.iter().find(|e| e.pid == pid)
    }

    pub(crate) fn entity_mut(&mut self, pid: Pid) -> Option<&mut Entity> {
        self.entities.iter_mut().find(|e| e.pid == pid)
    }

    pub fn entity_at(&self, pos: Pos) -> Option<&Entity> {
        self.entities.iter().find(|e| e.pos == pos)
    }

    pub fn pickup_at(&self, pos: Pos) -> Option<&Pickup> {
        self.pickups.iter().find(|p| p.pos == pos)
    }

    /// The player's entity. The player is never removed from `entities`,
    /// even when dead, so this always succeeds.
    pub fn player(&self) -> &Entity {
        self.entity(self.player)
            .expect("the player entity is never removed")
    }

    pub fn player_pos(&self) -> Pos {
        self.player().pos
    }

    pub fn is_over(&self) -> bool {
        self.state != RunState::Playing
    }

    pub fn on_exit(&self) -> bool {
        self.map.tiles.get(self.player_pos()) == Some(&Tile::Exit)
    }

    /// Entities the player can see, the player included. The OOM killer is
    /// always known, wherever it is.
    pub fn visible_entities(&self) -> impl Iterator<Item = &Entity> {
        self.entities
            .iter()
            .filter(|e| e.is_kernel() || self.map.is_visible(e.pos))
    }

    pub fn hostile_visible(&self) -> bool {
        self.entities
            .iter()
            .any(|e| e.is_hostile() && self.map.is_visible(e.pos))
    }

    pub fn children(&self) -> impl Iterator<Item = &Entity> {
        self.entities.iter().filter(|e| e.kind == Kind::Child)
    }

    /// The fake memory address of a cell, for flavour.
    pub fn addr(&self, pos: Pos) -> u32 {
        let page = (pos.y * self.map.w() + pos.x).max(0) as u32;
        self.region
            .base_addr()
            .wrapping_add(page.wrapping_mul(0x1000))
    }

    // ---- memory ----------------------------------------------------------

    /// Memory in use on this floor, in megabytes: every process's resident
    /// memory plus what the kernel holds.
    pub fn mem_used(&self) -> i32 {
        let procs: i32 = self.process_rss();
        (procs + self.kmem_q.div_euclid(4)).max(0)
    }

    fn process_rss(&self) -> i32 {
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

    /// Who the OOM killer would take right now: the highest score, and on a
    /// tie the newest process.
    pub fn oom_target(&self) -> Option<&Entity> {
        self.entities
            .iter()
            .filter_map(|e| e.oom_score().map(|s| (s, e)))
            .max_by_key(|(score, e)| (*score, e.pid))
            .map(|(_, e)| e)
    }

    pub fn oom_killer(&self) -> Option<&Entity> {
        self.entity(OOM_KILLER_PID)
    }

    // ---- syscalls --------------------------------------------------------

    /// Whether the player could make this syscall right now, and what it
    /// would cost in CPU quantum.
    pub fn check(&self, sys: Syscall, target: Option<Pos>) -> Result<i32, Errno> {
        let me = self.player();
        let cost = match sys {
            Syscall::Fork => {
                if self.children().count() >= MAX_CHILDREN {
                    return Err(Errno::Eagain);
                }
                if me.rss < FORK_MIN_RSS {
                    return Err(Errno::Enomem);
                }
                if self.free_neighbour(me.pos).is_none() {
                    return Err(Errno::Enospc);
                }
                sys.cost()
            }
            Syscall::Kill => {
                let pos = target.ok_or(Errno::Einval)?;
                let victim = self.entity_at(pos).ok_or(Errno::Esrch)?;
                if victim.is_kernel() {
                    return Err(Errno::Eperm);
                }
                if victim.is_player() {
                    return Err(Errno::Einval);
                }
                if !self.map.is_visible(pos) || me.pos.cheb(pos) > sys.range() {
                    return Err(Errno::Esrch);
                }
                sys.cost()
            }
            Syscall::Mmap => {
                let pos = target.ok_or(Errno::Einval)?;
                let interior =
                    pos.x > 0 && pos.y > 0 && pos.x < self.map.w() - 1 && pos.y < self.map.h() - 1;
                if !interior || me.pos.cheb(pos) > sys.range() || self.entity_at(pos).is_some() {
                    return Err(Errno::Einval);
                }
                match self.map.tiles[pos] {
                    Tile::Void => sys.cost(),
                    Tile::Wall => MMAP_WALL_COST,
                    Tile::Floor | Tile::Exit => return Err(Errno::Einval),
                }
            }
            Syscall::Madvise => {
                if me.rss < MADVISE_MIN_RSS {
                    return Err(Errno::Enomem);
                }
                sys.cost()
            }
        };
        if self.cpu < cost {
            return Err(Errno::Eagain);
        }
        Ok(cost)
    }

    /// Cells that are a sensible target for `sys`, nearest first. A cell
    /// still counts if the only obstacle is not having the CPU for it.
    pub fn targets(&self, sys: Syscall) -> Vec<Pos> {
        if !sys.targeted() {
            return Vec::new();
        }
        let me = self.player_pos();
        let r = sys.range();
        let mut cells: Vec<Pos> = (-r..=r)
            .flat_map(|dy| (-r..=r).map(move |dx| Pos::new(me.x + dx, me.y + dy)))
            .filter(|p| self.map.in_bounds(*p))
            .filter(|p| !matches!(self.check(sys, Some(*p)), Err(e) if e != Errno::Eagain))
            .collect();
        cells.sort_by_key(|p| (me.dist2(*p), p.y, p.x));
        cells
    }

    fn free_neighbour(&self, pos: Pos) -> Option<Pos> {
        Dir::ALL
            .into_iter()
            .map(|d| pos.step(d))
            .find(|p| self.map.passable(*p) && self.entity_at(*p).is_none())
    }

    fn syscall(&mut self, sys: Syscall, target: Option<Pos>, ev: &mut Vec<Event>) -> Option<u32> {
        let cost = match self.check(sys, target) {
            Ok(cost) => cost,
            Err(errno) => {
                ev.push(Event::Errno { sys, errno });
                return None;
            }
        };
        self.cpu -= cost;
        self.stats.syscalls += 1;
        let pid = self.player;
        match (sys, target) {
            (Syscall::Fork, _) => {
                let pos = self.free_neighbour(self.player_pos())?;
                let me = self.entity_mut(pid)?;
                let give = me.rss / 4;
                me.rss -= give;
                let now = me.vruntime;
                self.next_pid += 1 + self.rng.below(7);
                let mut child = Entity::spawn(self.next_pid, Kind::Child, pos, now);
                child.ppid = pid;
                child.rss = give;
                child.rss_max = give;
                ev.push(Event::Forked {
                    child: child.pid,
                    pos,
                    rss: give,
                });
                self.entities.push(child);
            }
            (Syscall::Kill, Some(pos)) => {
                let victim = self.entity_at(pos)?;
                let (target, target_kind) = (victim.pid, victim.kind);
                let dmg = self.rng.range(KILL_DAMAGE.0, KILL_DAMAGE.1);
                ev.push(Event::Signalled {
                    target,
                    target_kind,
                    dmg,
                    pos,
                });
                self.damage(target, dmg, pid, Kind::Player, ev);
            }
            (Syscall::Mmap, Some(pos)) => {
                let was_wall = self.map.tiles[pos] == Tile::Wall;
                self.map.tiles[pos] = Tile::Floor;
                self.map.seen[pos] = true;
                self.map.last_used[pos] = self.tick;
                // A freshly mapped page is memory in use.
                self.kmem_q += 1;
                let addr = self.addr(pos);
                ev.push(Event::Mapped {
                    pos,
                    addr,
                    was_wall,
                });
            }
            (Syscall::Madvise, _) => {
                let me = self.entity_mut(pid)?;
                let dropped = (me.rss / 4).max(4).min(me.rss - 1);
                me.rss -= dropped;
                let rss = me.rss;
                ev.push(Event::Madvised { dropped, rss });
            }
            (Syscall::Kill | Syscall::Mmap, None) => return None,
        }
        Some(ACTION_COST)
    }

    // ---- the step --------------------------------------------------------

    /// Applies the player's action, then runs every other process until it
    /// is the player's turn again. An action that is not possible (walking
    /// into a wall, a refused syscall) costs no time.
    pub fn step(&mut self, action: Action) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.is_over() {
            return ev;
        }
        let Some(cost) = self.player_act(action, &mut ev) else {
            return ev;
        };
        self.stats.turns += 1;
        self.charge(self.player, cost);
        self.update_fov();
        self.run_others(&mut ev);
        self.update_fov();
        let rss = self.player().rss;
        self.stats.peak_rss = self.stats.peak_rss.max(rss);
        ev
    }

    fn player_act(&mut self, action: Action, ev: &mut Vec<Event>) -> Option<u32> {
        let from = self.player_pos();
        let pid = self.player;
        match action {
            Action::Wait => Some(ACTION_COST),
            Action::Move(dir) => {
                let to = from.step(dir);
                match self.entity_at(to).map(|e| (e.pid, e.faction())) {
                    Some((target, content::Faction::Hostile)) => {
                        self.attack(pid, target, ev);
                    }
                    Some((ally, content::Faction::Ally)) => {
                        // Change places with your own fork.
                        self.entity_mut(ally)?.pos = from;
                        self.entity_mut(pid)?.pos = to;
                        ev.push(Event::Moved { pid, from, to });
                        ev.push(Event::Moved {
                            pid: ally,
                            from: to,
                            to: from,
                        });
                        self.collect_pickup(to, ev);
                    }
                    Some(_) => {
                        ev.push(Event::Bump { pos: to });
                        return None;
                    }
                    None if self.map.passable(to) => {
                        self.entity_mut(pid)?.pos = to;
                        ev.push(Event::Moved { pid, from, to });
                        self.collect_pickup(to, ev);
                    }
                    None => {
                        ev.push(Event::Bump { pos: to });
                        return None;
                    }
                }
                Some(ACTION_COST)
            }
            Action::Descend => {
                if !self.on_exit() {
                    return None;
                }
                if self.depth >= FINAL_DEPTH {
                    self.state = RunState::Won;
                    ev.push(Event::Won);
                } else {
                    self.enter_depth(self.depth + 1);
                    ev.push(Event::Descended {
                        depth: self.depth,
                        region: self.region,
                    });
                }
                Some(ACTION_COST)
            }
            Action::Fork => self.syscall(Syscall::Fork, None, ev),
            Action::Kill(pos) => self.syscall(Syscall::Kill, Some(pos), ev),
            Action::Mmap(pos) => self.syscall(Syscall::Mmap, Some(pos), ev),
            Action::Madvise => self.syscall(Syscall::Madvise, None, ev),
        }
    }

    fn run_others(&mut self, ev: &mut Vec<Event>) {
        let (w, h) = (self.map.w(), self.map.h());
        let friends: Vec<Pos> = self
            .entities
            .iter()
            .filter(|e| e.is_friend())
            .map(|e| e.pos)
            .collect();
        let flows = Flows {
            friends: path::flow_map(w, h, &friends, |p| self.map.passable(p)),
            player: path::flow_map(w, h, &[self.player_pos()], |p| self.map.passable(p)),
        };
        for _ in 0..MAX_SCHED_ITERATIONS {
            if self.is_over() {
                return;
            }
            match self.next_actor() {
                Actor::Timer => {
                    self.world_tick(ev);
                    self.timer_vruntime += TICK;
                }
                Actor::Entity(pid) if pid == self.player => return,
                Actor::Entity(pid) => {
                    let cost = ai::act(self, pid, &flows, ev);
                    self.charge(pid, cost);
                }
            }
        }
        debug_assert!(false, "scheduler did not return to the player");
    }

    /// Lowest virtual runtime goes next. On a tie the timer goes first, then
    /// the lowest pid.
    fn next_actor(&self) -> Actor {
        let mut best_key = (self.timer_vruntime, 0);
        let mut best = Actor::Timer;
        for e in &self.entities {
            let key = (e.vruntime, e.pid);
            if key < best_key {
                best_key = key;
                best = Actor::Entity(e.pid);
            }
        }
        best
    }

    fn charge(&mut self, pid: Pid, cost: u32) {
        if let Some(e) = self.entity_mut(pid) {
            e.vruntime += sched::charge(cost, e.nice);
        }
    }

    fn world_tick(&mut self, ev: &mut Vec<Event>) {
        self.tick += 1;
        if self.tick.is_multiple_of(CPU_REGEN_PERIOD) {
            self.cpu = (self.cpu + 1).min(CPU_MAX);
        }
        if !self.rules.pressure {
            return;
        }
        self.kmem_q += content::kernel_leak_rate(self.depth);
        let wanted = content::reclaim_rate(self.pressure());
        if wanted > 0 {
            self.reclaim(wanted, ev);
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

    /// kswapd: evicts up to `wanted` cells, least recently seen first. Only
    /// floor the player has seen, is not looking at, and nobody is standing
    /// on can go. Unexplored cells were never faulted in, so there is
    /// nothing there to reclaim.
    fn reclaim(&mut self, wanted: usize, ev: &mut Vec<Event>) {
        let mut candidates: Vec<(u32, i32, i32)> = self
            .map
            .tiles
            .positions()
            .filter(|&p| {
                self.map.tiles[p] == Tile::Floor
                    && self.map.seen[p]
                    && !self.map.visible[p]
                    && self.entity_at(p).is_none()
            })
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
            self.kmem_q = (self.kmem_q - 1).max(self.kmem_floor_q);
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
        let score = target.oom_score().unwrap_or(0);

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

    /// The OOM killer reaches its target. There is no saving throw.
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
        // Its memory goes straight back to the system: nothing is dropped.
        self.entities.retain(|e| e.pid != victim);
        self.stats.oom_kills += 1;
        ev.push(Event::OomKill {
            pid: victim,
            kind,
            rss,
            pos,
        });
    }

    // ---- combat and items ------------------------------------------------

    pub(crate) fn attack(&mut self, attacker: Pid, target: Pid, ev: &mut Vec<Event>) {
        let Some(a) = self.entity(attacker) else {
            return;
        };
        let attacker_kind = a.kind;
        let (lo, hi) = a.kind.proto().atk;
        let Some(t) = self.entity(target) else { return };
        if t.is_kernel() {
            return;
        }
        let (target_kind, pos) = (t.kind, t.pos);
        let dmg = self.rng.range(lo, hi);
        ev.push(Event::Hit {
            attacker,
            attacker_kind,
            target,
            target_kind,
            dmg,
            pos,
        });
        self.damage(target, dmg, attacker, attacker_kind, ev);
    }

    fn damage(&mut self, target: Pid, dmg: i32, by: Pid, by_kind: Kind, ev: &mut Vec<Event>) {
        let Some(t) = self.entity_mut(target) else {
            return;
        };
        t.rss -= dmg;
        t.awake = true;
        let (kind, pos, rss_max, dead) = (t.kind, t.pos, t.rss_max, t.rss <= 0);

        if target == self.player {
            self.stats.damage_taken += dmg;
            if dead {
                self.state = RunState::Dead { by: by_kind };
                ev.push(Event::PlayerDied {
                    by: by_kind,
                    by_pid: by,
                });
            }
        } else if dead {
            self.entities.retain(|e| e.pid != target);
            if kind.faction() == content::Faction::Hostile {
                self.stats.kills += 1;
            }
            // A dead process's memory goes back to the free list.
            let freed = (rss_max / 4).max(1);
            self.drop_pages(pos, freed);
            ev.push(Event::Died {
                pid: target,
                kind,
                pos,
                freed,
            });
        }
    }

    fn drop_pages(&mut self, pos: Pos, pages: i32) {
        if !self.map.passable(pos) {
            return;
        }
        match self.pickups.iter_mut().find(|p| p.pos == pos) {
            Some(existing) => existing.pages += pages,
            None => self.pickups.push(Pickup { pos, pages }),
        }
    }

    fn collect_pickup(&mut self, pos: Pos, ev: &mut Vec<Event>) {
        let Some(i) = self.pickups.iter().position(|p| p.pos == pos) else {
            return;
        };
        let pages = self.pickups.remove(i).pages;
        let pid = self.player;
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

    // ---- floors ----------------------------------------------------------

    fn enter_depth(&mut self, depth: u32) {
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
        self.populate();
        self.reset_pressure();
        self.update_fov();
    }

    /// Sets the kernel's share so that the floor starts at its intended
    /// pressure whatever the processes on it happen to weigh.
    fn reset_pressure(&mut self) {
        let target_mb = content::start_pressure(self.depth) * FLOOR_RAM / 1000;
        self.kmem_q = (target_mb - self.process_rss()) * 4;
        self.kmem_floor_q = self.kmem_q - RECLAIM_CREDIT_MB * 4;
        self.pressure_stage = 0;
    }

    /// Places this floor's hostiles and free pages.
    fn populate(&mut self) {
        let mut rng = floor_rng(self.seed, self.depth, 1);
        let entry = self.map.entry;
        let flow = path::flow_map(self.map.w(), self.map.h(), &[entry], |p| {
            self.map.passable(p)
        });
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
        let table = content::spawn_table(self.depth);
        for _ in 0..content::spawn_count(self.depth) {
            let (Some(pos), Some(kind)) = (spots.pop(), rng.weighted(&table)) else {
                break;
            };
            self.next_pid += 1 + rng.below(7);
            self.entities
                .push(Entity::spawn(self.next_pid, kind, pos, now));
        }

        let piles = 4 + rng.below(3);
        for _ in 0..piles {
            let Some(pos) = spots.pop() else { break };
            let pages = rng.range(4, 10);
            self.pickups.push(Pickup { pos, pages });
        }
    }

    fn update_fov(&mut self) {
        let origin = self.player_pos();
        let tick = self.tick;
        let Map {
            tiles,
            seen,
            visible,
            last_used,
            ..
        } = &mut self.map;
        visible.fill(false);
        fov::compute(
            origin,
            FOV_RADIUS,
            |p| tiles.get(p).is_none_or(|t| t.opaque()),
            |p| {
                if let Some(v) = visible.get_mut(p) {
                    *v = true;
                    seen[p] = true;
                    last_used[p] = tick;
                }
            },
        );
    }

    // ---- determinism -----------------------------------------------------

    /// A 64-bit FNV-1a digest of everything that affects future play. Two
    /// games with equal hashes will respond identically to the same actions.
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        h.u64(self.seed);
        h.u64(u64::from(self.rules.pressure));
        for s in self.rng.state() {
            h.u64(s);
        }
        h.u64(u64::from(self.depth));
        h.u64(u64::from(self.tick));
        h.u64(self.timer_vruntime);
        h.u64(u64::from(self.next_pid));
        h.i64(i64::from(self.cpu));
        h.i64(i64::from(self.kmem_q));
        h.i64(i64::from(self.kmem_floor_q));
        h.u64(u64::from(self.pressure_stage));
        h.u64(match self.state {
            RunState::Playing => 0,
            RunState::Dead { by } => 1 + by as u64,
            RunState::Won => 1000,
        });
        for t in self.map.tiles.cells() {
            h.u64(*t as u64);
        }
        for (s, u) in self.map.seen.cells().iter().zip(self.map.last_used.cells()) {
            h.u64(u64::from(*s) | (u64::from(*u) << 1));
        }
        for e in &self.entities {
            h.u64(u64::from(e.pid));
            h.u64(u64::from(e.ppid));
            h.u64(e.kind as u64);
            h.i64(i64::from(e.pos.x));
            h.i64(i64::from(e.pos.y));
            h.i64(i64::from(e.rss));
            h.i64(i64::from(e.rss_max));
            h.i64(i64::from(e.nice));
            h.u64(e.vruntime);
            h.u64(u64::from(e.awake));
            h.u64(u64::from(e.age));
        }
        for p in &self.pickups {
            h.i64(i64::from(p.pos.x));
            h.i64(i64::from(p.pos.y));
            h.i64(i64::from(p.pages));
        }
        h.finish()
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xCBF2_9CE4_8422_2325)
    }

    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }

    fn i64(&mut self, v: i64) {
        self.u64(v as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests;
