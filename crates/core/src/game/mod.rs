//! The run: all mutable state, and the one function that advances it.

pub(crate) mod combat;
mod floors;
mod memory;
mod syscalls;

#[cfg(test)]
mod tests;

use crate::ai::{self, Flows};
use crate::content::{
    self, CPU_MAX, CPU_REGEN_PERIOD, Class, FD_SLOTS, FINAL_DEPTH, Faction, FdItem, Kind, Perk,
    Region, Syscall,
};
use crate::entity::{Entity, PLAYER_PID, Pickup, Pid};
use crate::event::{Denial, Event};
use crate::fov;
use crate::grid::{Dir, Pos};
use crate::map::{Map, Tile};
use crate::path;
use crate::rng::Rng;
use crate::sched;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Virtual time charged for an ordinary action at nice 0.
pub const ACTION_COST: u32 = 100;
/// Virtual time between world ticks.
pub const TICK: u64 = 100;
pub const FOV_RADIUS: i32 = 9;

/// Hard cap on scheduler iterations per step, as a guard against a bug
/// turning into a hang.
const MAX_SCHED_ITERATIONS: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Action {
    Move(Dir),
    Wait,
    /// Take the exit. Only valid while standing on it.
    Descend,
    /// Make a syscall, at a target cell if it needs one.
    Sys(Syscall, Option<Pos>),
    /// Use the item in a file descriptor slot (0-based), at a target cell
    /// if it needs one.
    UseFd(u8, Option<Pos>),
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
    /// Hostiles and loot are placed on each floor.
    pub populate: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            pressure: true,
            populate: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Actions the player has taken that cost time.
    pub turns: u32,
    pub kills: u32,
    pub bosses: u32,
    pub peak_rss: i32,
    pub pages_mapped: i32,
    pub damage_taken: i32,
    pub syscalls: u32,
    pub items_used: u32,
    /// Cells lost to kswapd.
    pub reclaimed: u32,
    /// Processes the OOM killer took instead of you.
    pub oom_kills: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub seed: u64,
    pub class: Class,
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
    /// Cells kswapd may still reclaim on this floor. Each one frees a
    /// quarter-megabyte; when none are left it stops.
    reclaim_left: i32,
    /// Ticks spent on this floor. The kernel leaks faster the longer you stay.
    pub floor_ticks: u32,
    /// Ticks spent with memory exhausted and nothing the OOM killer may
    /// take. The machine panics when this runs out.
    panic_ticks: u32,
    pressure_stage: u8,

    /// Syscalls the player can make, in the order they were learned.
    pub learned: Vec<Syscall>,
    /// Which syscall each floor's man page teaches, fixed for the run.
    man_order: Vec<Syscall>,
    /// The order in which shared objects turn up, fixed for the run.
    perk_order: Vec<Perk>,
    /// The file descriptor table: slot 0 is fd 3.
    pub fds: [Option<FdItem>; FD_SLOTS],
    pub perks: Vec<Perk>,

    /// Ticks left of the `nice` boost.
    pub boost: u16,
    /// Ticks left of the scheduler's renice.
    pub slow: u16,
    /// Signal handlers installed: each swallows one hit.
    pub handlers: u8,
    /// Memory paged out to swap, on its way back.
    pub swapped: i32,
    /// `kill` calls left that send SIGKILL.
    pub sigkill: u8,
    /// Consecutive turns spent on the same cell.
    pub still: u8,
    /// Memory of each dead fork that has not been reaped.
    pub dead_children: Vec<i32>,
    /// `exec` has been used on this floor.
    pub execed: bool,

    /// Every kind of process the player has laid eyes on this run.
    pub met: BTreeSet<Kind>,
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
pub(crate) fn floor_rng(seed: u64, depth: u32, stream: u64) -> Rng {
    Rng::new(
        seed ^ u64::from(depth).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ stream.wrapping_mul(0xD1B5_4A32_D192_ED03),
    )
}

impl Game {
    pub fn new(seed: u64, class: Class) -> Self {
        Self::with_rules(seed, class, Rules::default())
    }

    pub fn with_rules(seed: u64, class: Class, rules: Rules) -> Self {
        let spec = class.spec();
        let region = Region::for_depth(1);
        let map = crate::mapgen::generate(region, &mut floor_rng(seed, 1, 0));
        let mut player = Entity::spawn(PLAYER_PID, Kind::Player, map.entry, 0);
        player.rss = spec.rss;
        player.rss_max = spec.rss;
        player.nice = spec.nice;

        // What the run's man pages and shared objects will be, in order.
        let mut order_rng = floor_rng(seed, 0, 7);
        let mut man_order: Vec<Syscall> = Syscall::ALL
            .into_iter()
            .filter(|s| !spec.kit.contains(s))
            .filter(|s| *s != Syscall::Fork || class.can_fork())
            .filter(|s| *s != Syscall::Wait || class.can_fork())
            .collect();
        order_rng.shuffle(&mut man_order);
        let mut perk_order = Perk::ALL.to_vec();
        order_rng.shuffle(&mut perk_order);

        let mut game = Game {
            seed,
            class,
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
            next_pid: PLAYER_PID,
            tick: 0,
            timer_vruntime: TICK,
            cpu: CPU_MAX,
            kmem_q: 0,
            reclaim_left: 0,
            floor_ticks: 0,
            panic_ticks: 0,
            pressure_stage: 0,
            learned: spec.kit.to_vec(),
            man_order,
            perk_order,
            fds: {
                let mut fds = [None; FD_SLOTS];
                fds[0] = class.start_fd();
                fds
            },
            perks: Vec::new(),
            boost: 0,
            slow: 0,
            handlers: 0,
            swapped: 0,
            sigkill: 0,
            still: 0,
            dead_children: Vec::new(),
            execed: false,
            met: BTreeSet::new(),
            state: RunState::Playing,
        };
        game.arrive();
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

    /// True if the run ended with the whole machine going down: memory ran
    /// out and there was nothing left that the OOM killer could take.
    pub fn panicked(&self) -> bool {
        self.class.oom_immune()
            && self.state
                == RunState::Dead {
                    by: Kind::OomKiller,
                }
    }

    /// Ticks left before the machine panics, while that clock is running.
    pub fn panic_in(&self) -> Option<u32> {
        (self.panic_ticks > 0).then(|| content::PANIC_GRACE.saturating_sub(self.panic_ticks))
    }

    /// True if a hostile that has noticed the player is in view.
    pub fn hostile_awake_visible(&self) -> bool {
        self.entities
            .iter()
            .any(|e| e.is_hostile() && e.awake && self.map.is_visible(e.pos))
    }

    /// The player's living forks.
    pub fn children(&self) -> impl Iterator<Item = &Entity> {
        self.entities.iter().filter(|e| e.kind == Kind::Child)
    }

    /// The floor's boss, while it lives.
    pub fn boss(&self) -> Option<&Entity> {
        self.entities.iter().find(|e| e.kind.is_boss())
    }

    pub fn has_perk(&self, perk: Perk) -> bool {
        self.perks.contains(&perk)
    }

    pub fn knows(&self, sys: Syscall) -> bool {
        self.learned.contains(&sys)
    }

    /// How many forks, living or unreaped, the player may have.
    pub fn max_children(&self) -> usize {
        content::MAX_CHILDREN
            + self.class.extra_children()
            + usize::from(self.has_perk(Perk::Libpthread))
    }

    /// The process name `top` shows for an entity.
    pub fn comm(&self, e: &Entity) -> &'static str {
        match e.kind {
            Kind::Player | Kind::Child => self.class.comm(),
            kind => kind.comm(),
        }
    }

    /// Damage range of an entity's attack. The player and their forks hit
    /// harder the more memory they hold and can hold.
    pub fn attack_of(&self, e: &Entity) -> (i32, i32) {
        // Half what it holds now and half what it could hold, so that being
        // hurt blunts the blow without turning a bad fight into a hopeless one.
        let weight = (e.rss.max(0) + e.rss_max) / 2 / content::MELEE_RSS_PER_POINT;
        match e.kind {
            Kind::Player => {
                let (lo, hi) = self.class.spec().atk;
                (lo + weight, hi + weight)
            }
            Kind::Child => {
                let (lo, hi) = e.kind.proto().atk;
                let bonus = weight
                    + if self.has_perk(Perk::Libpthread) {
                        2
                    } else {
                        0
                    };
                (lo + bonus, hi + bonus)
            }
            kind => kind.proto().atk,
        }
    }

    /// The fake memory address of a cell, for flavour.
    pub fn addr(&self, pos: Pos) -> u32 {
        let page = (pos.y * self.map.w() + pos.x).max(0) as u32;
        self.region
            .base_addr()
            .wrapping_add(page.wrapping_mul(0x1000))
    }

    /// Both halves of a mutex pair are next to the player.
    pub fn deadlocked(&self) -> bool {
        let me = self.player_pos();
        let holds = |e: &Entity| e.kind == Kind::Mutex && e.is_hostile() && e.pos.cheb(me) <= 1;
        self.entities
            .iter()
            .any(|a| holds(a) && self.entity(a.link).is_some_and(holds))
    }

    /// A spinlock next to the player is making everything take twice as long.
    pub fn spinning(&self) -> bool {
        if self.class.unslowable() {
            return false;
        }
        let me = self.player_pos();
        self.entities
            .iter()
            .any(|e| e.kind == Kind::Spinlock && e.is_hostile() && e.pos.cheb(me) <= 1)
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
        let before = self.player_pos();
        let Some(mut cost) = self.player_act(action, &mut ev) else {
            return ev;
        };
        if self.is_over() {
            return ev;
        }
        if self.spinning() {
            cost *= 2;
        }
        self.stats.turns += 1;
        self.still = if self.player_pos() == before {
            self.still.saturating_add(1)
        } else {
            0
        };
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
            Action::Wait => {
                if self.region.no_wait() {
                    ev.push(Event::Denied {
                        why: Denial::Atomic,
                    });
                    return None;
                }
                Some(ACTION_COST)
            }
            Action::Move(dir) => {
                let to = from.step(dir);
                match self.entity_at(to).map(|e| (e.pid, e.faction())) {
                    Some((target, Faction::Hostile)) => {
                        self.attack(pid, target, ev);
                    }
                    Some((ally, Faction::Ally)) => {
                        if self.deadlocked() {
                            ev.push(Event::Denied {
                                why: Denial::Deadlocked,
                            });
                            return None;
                        }
                        // Change places with your own fork.
                        self.entity_mut(ally)?.pos = from;
                        self.entity_mut(pid)?.pos = to;
                        ev.push(Event::Moved { pid, from, to });
                        ev.push(Event::Moved {
                            pid: ally,
                            from: to,
                            to: from,
                        });
                        self.arrive_on(to, ev);
                    }
                    Some(_) => {
                        ev.push(Event::Bump { pos: to });
                        return None;
                    }
                    None if self.map.passable(to) => {
                        if self.deadlocked() {
                            ev.push(Event::Denied {
                                why: Denial::Deadlocked,
                            });
                            return None;
                        }
                        self.entity_mut(pid)?.pos = to;
                        ev.push(Event::Moved { pid, from, to });
                        self.arrive_on(to, ev);
                    }
                    None => {
                        let why = (self.map.tiles.get(to) == Some(&Tile::Gate)).then_some(
                            Event::Denied {
                                why: Denial::GateShut,
                            },
                        );
                        ev.push(why.unwrap_or(Event::Bump { pos: to }));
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
            Action::Sys(sys, target) => self.syscall(sys, target, ev),
            Action::UseFd(slot, target) => self.use_fd(slot, target, ev),
        }
    }

    /// What happens when the player lands on a cell by walking: pick up
    /// whatever is there, then take the jump slot if it is one.
    fn arrive_on(&mut self, pos: Pos, ev: &mut Vec<Event>) {
        self.collect(pos, ev);
        if self.map.tiles[pos] == Tile::Plt
            && let Some(to) = self.map.link_of(pos)
            && self.entity_at(to).is_none()
        {
            let pid = self.player;
            if let Some(p) = self.entity_mut(pid) {
                p.pos = to;
            }
            ev.push(Event::Jumped { from: pos, to });
            self.collect(to, ev);
        }
    }

    fn run_others(&mut self, ev: &mut Vec<Event>) {
        let flows = self.flows();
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

    fn flows(&self) -> Flows {
        let (w, h) = (self.map.w(), self.map.h());
        let friends: Vec<Pos> = self
            .entities
            .iter()
            .filter(|e| e.is_friend())
            .map(|e| e.pos)
            .collect();
        Flows {
            friends: path::flow_map(w, h, &friends, |p| self.map.passable(p)),
            player: path::flow_map(w, h, &[self.player_pos()], |p| self.map.passable(p)),
        }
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

    /// Recomputes the player's nice value from class, perks and effects.
    pub(crate) fn refresh_nice(&mut self) {
        let mut nice = i32::from(self.class.spec().nice);
        if self.has_perk(Perk::Libfast) {
            nice -= 2;
        }
        if self.boost > 0 {
            nice += i32::from(content::NICE_BOOST);
        }
        if self.slow > 0 && !self.class.unslowable() {
            nice += i32::from(content::SCHED_RENICE);
        }
        let pid = self.player;
        if let Some(p) = self.entity_mut(pid) {
            p.nice = nice.clamp(i32::from(sched::NICE_MIN), i32::from(sched::NICE_MAX)) as i8;
        }
    }

    fn world_tick(&mut self, ev: &mut Vec<Event>) {
        self.tick += 1;
        let pid = self.player;

        let regen = if self.has_perk(Perk::Librt) {
            2
        } else {
            CPU_REGEN_PERIOD
        };
        if self.tick.is_multiple_of(regen) {
            self.cpu = (self.cpu + 1).min(CPU_MAX);
        }
        if self.class == Class::Cron && self.tick.is_multiple_of(content::CRON_REFILL_PERIOD) {
            self.cpu = CPU_MAX;
        }
        if let Some(period) = self.class.regen_period()
            && self.tick.is_multiple_of(period)
            && let Some(p) = self.entity_mut(pid)
        {
            p.rss = (p.rss + 1).min(p.rss_max);
        }

        // Effects on the player wear off.
        if self.boost > 0 || self.slow > 0 {
            self.boost = self.boost.saturating_sub(1);
            self.slow = self.slow.saturating_sub(1);
            self.refresh_nice();
        }
        if self.swapped > 0
            && self.tick.is_multiple_of(content::SWAP_IN_PERIOD)
            && let Some(p) = self.entity_mut(pid)
            && p.rss < p.rss_max
        {
            p.rss += 1;
            self.swapped -= 1;
        }

        self.fire_cron(ev);
        self.irq_storm(ev);
        self.watchdog_check(ev);
        if self.is_over() {
            return;
        }
        self.memory_tick(ev);
    }

    /// On the schedule, every dormant cron job on the floor wakes at once.
    fn fire_cron(&mut self, ev: &mut Vec<Event>) {
        if !self.tick.is_multiple_of(content::CRON_PERIOD) {
            return;
        }
        let mut count = 0;
        for e in &mut self.entities {
            if e.kind == Kind::Cron && e.puppet == 0 {
                e.awake = true;
                e.timer = content::CRON_ACTIVE;
                count += 1;
            }
        }
        if count > 0 {
            ev.push(Event::CronFired { count });
        }
    }

    /// In interrupt context, interrupts keep arriving.
    fn irq_storm(&mut self, ev: &mut Vec<Event>) {
        if self.region != Region::Irq
            || !self.rules.populate
            || !self.tick.is_multiple_of(content::IRQ_STORM_PERIOD)
            || self.entities.len() >= content::PROCESS_LIMIT
        {
            return;
        }
        let me = self.player_pos();
        let spots: Vec<Pos> = self
            .map
            .tiles
            .positions()
            .filter(|p| {
                (6..=10).contains(&p.cheb(me))
                    && self.map.tiles[*p] == Tile::Floor
                    && self.entity_at(*p).is_none()
            })
            .collect();
        let Some(&pos) = self.rng.pick(&spots) else {
            return;
        };
        let irq = self.spawn(Kind::Irq, pos, self.timer_vruntime);
        if let Some(e) = self.entity_mut(irq) {
            e.awake = true;
        }
        ev.push(Event::IrqRaised { pid: irq, pos });
    }

    /// The watchdog bites a player who has stopped moving.
    fn watchdog_check(&mut self, ev: &mut Vec<Event>) {
        if self.still < content::WATCHDOG_PATIENCE {
            return;
        }
        let Some(dog) = self
            .entities
            .iter()
            .find(|e| e.kind == Kind::Watchdog && e.awake && e.is_hostile())
            .map(|e| e.pid)
        else {
            return;
        };
        self.still = 0;
        self.bite(dog, ev);
    }

    /// Adds a process to the floor and returns its pid.
    pub(crate) fn spawn(&mut self, kind: Kind, pos: Pos, now: u64) -> Pid {
        // Pids rise by irregular steps, as they do on a busy machine.
        self.next_pid += 1 + self.next_pid % 7;
        let pid = self.next_pid;
        self.entities.push(Entity::spawn(pid, kind, pos, now));
        pid
    }

    /// A direction in which an entity at `pos` could step right now.
    pub fn free_step(&self, pos: Pos) -> Option<Dir> {
        Dir::ALL
            .into_iter()
            .find(|d| self.map.passable(pos.step(*d)) && self.entity_at(pos.step(*d)).is_none())
    }

    pub(crate) fn free_neighbour(&self, pos: Pos) -> Option<Pos> {
        Dir::ALL
            .into_iter()
            .map(|d| pos.step(d))
            .find(|p| self.map.passable(*p) && self.entity_at(*p).is_none())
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
        let in_view: Vec<Kind> = self.visible_entities().map(|e| e.kind).collect();
        self.met.extend(in_view);
    }

    // ---- determinism -----------------------------------------------------

    /// A 64-bit FNV-1a digest of everything that affects future play. Two
    /// games with equal hashes will respond identically to the same actions.
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        h.u64(self.seed);
        h.u64(self.class as u64);
        h.u64(u64::from(self.rules.pressure) | (u64::from(self.rules.populate) << 1));
        for s in self.rng.state() {
            h.u64(s);
        }
        h.u64(u64::from(self.depth));
        h.u64(u64::from(self.tick));
        h.u64(self.timer_vruntime);
        h.u64(u64::from(self.next_pid));
        h.u64(u64::from(self.floor_ticks));
        h.u64(u64::from(self.panic_ticks));
        for v in [self.cpu, self.kmem_q, self.reclaim_left, self.swapped] {
            h.i64(i64::from(v));
        }
        for v in [
            u64::from(self.pressure_stage),
            u64::from(self.boost),
            u64::from(self.slow),
            u64::from(self.handlers),
            u64::from(self.sigkill),
            u64::from(self.still),
            u64::from(self.execed),
        ] {
            h.u64(v);
        }
        for s in &self.learned {
            h.u64(*s as u64);
        }
        for fd in &self.fds {
            h.u64(fd.map_or(0, |f| 1 + f as u64));
        }
        for p in &self.perks {
            h.u64(*p as u64);
        }
        for d in &self.dead_children {
            h.i64(i64::from(*d));
        }
        h.u64(match self.state {
            RunState::Playing => 0,
            RunState::Dead { by } => 1 + by as u64,
            RunState::Won => 1000,
        });
        for t in self.map.tiles.cells() {
            h.u64(*t as u64);
        }
        let map = &self.map;
        for ((s, u), l) in map
            .seen
            .cells()
            .iter()
            .zip(map.last_used.cells())
            .zip(map.locked.cells())
        {
            h.u64(u64::from(*s) | (u64::from(*l) << 1) | (u64::from(*u) << 2));
        }
        for e in &self.entities {
            h.u64(u64::from(e.pid));
            h.u64(u64::from(e.ppid));
            h.u64(e.kind as u64);
            for v in [
                e.pos.x,
                e.pos.y,
                e.rss,
                e.rss_max,
                i32::from(e.nice),
                e.home.x,
                e.home.y,
            ] {
                h.i64(i64::from(v));
            }
            h.u64(e.vruntime);
            h.u64(u64::from(e.awake));
            h.u64(u64::from(e.age));
            h.u64(u64::from(e.puppet));
            h.u64(u64::from(e.timer));
            h.u64(u64::from(e.link));
        }
        for p in &self.pickups {
            h.i64(i64::from(p.pos.x));
            h.i64(i64::from(p.pos.y));
            h.u64(match p.loot {
                content::Loot::Pages(n) => n as u64,
                content::Loot::ManPage(s) => 1_000 + s as u64,
                content::Loot::Fd(f) => 2_000 + f as u64,
                content::Loot::Perk(k) => 3_000 + k as u64,
            });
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
