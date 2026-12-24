//! The run: all mutable state, and the one function that advances it.

use crate::ai;
use crate::content::{self, FINAL_DEPTH, Kind, Region};
use crate::entity::{Entity, PLAYER_PID, Pickup, Pid};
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

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Action {
    Move(Dir),
    Wait,
    /// Take the exit. Only valid while standing on it.
    Descend,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RunState {
    Playing,
    Dead { by: Kind },
    Won,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub kills: u32,
    pub peak_rss: i32,
    pub pages_mapped: i32,
    pub damage_taken: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub seed: u64,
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
        let region = Region::for_depth(1);
        let map = mapgen::generate(region, &mut floor_rng(seed, 1, 0));
        let player = Entity::spawn(PLAYER_PID, Kind::Player, map.entry, 0);
        let mut game = Game {
            seed,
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
            state: RunState::Playing,
        };
        game.populate();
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

    /// Entities standing in the player's field of view, the player included.
    pub fn visible_entities(&self) -> impl Iterator<Item = &Entity> {
        self.entities.iter().filter(|e| self.map.is_visible(e.pos))
    }

    pub fn hostile_visible(&self) -> bool {
        self.visible_entities().any(|e| !e.is_player())
    }

    /// The fake memory address of a cell, for flavour.
    pub fn addr(&self, pos: Pos) -> u32 {
        let page = (pos.y * self.map.w() + pos.x).max(0) as u32;
        self.region
            .base_addr()
            .wrapping_add(page.wrapping_mul(0x1000))
    }

    // ---- the step --------------------------------------------------------

    /// Applies the player's action, then runs every other process until it
    /// is the player's turn again. An action that is not possible (walking
    /// into a wall, descending away from the exit) costs no time.
    pub fn step(&mut self, action: Action) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.is_over() {
            return ev;
        }
        let Some(cost) = self.player_act(action, &mut ev) else {
            return ev;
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
        match action {
            Action::Wait => Some(ACTION_COST),
            Action::Move(dir) => {
                let to = from.step(dir);
                if let Some(target) = self.entity_at(to).map(|e| e.pid) {
                    self.attack(self.player, target, ev);
                    Some(ACTION_COST)
                } else if self.map.passable(to) {
                    let pid = self.player;
                    self.entity_mut(pid)?.pos = to;
                    ev.push(Event::Moved { pid, from, to });
                    self.collect_pickup(to, ev);
                    Some(ACTION_COST)
                } else {
                    ev.push(Event::Bump { pos: to });
                    None
                }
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
        }
    }

    fn run_others(&mut self, ev: &mut Vec<Event>) {
        let player_pos = self.player_pos();
        let flow = path::flow_map(self.map.w(), self.map.h(), &[player_pos], |p| {
            self.map.passable(p)
        });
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
                    let cost = ai::act(self, pid, &flow, ev);
                    self.charge(pid, cost);
                }
            }
        }
        debug_assert!(false, "scheduler did not return to the player");
    }

    /// Lowest virtual runtime goes next. On a tie the timer goes first, then
    /// the lowest pid, which puts the player ahead of anything spawned later.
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

    fn world_tick(&mut self, _ev: &mut Vec<Event>) {
        self.tick += 1;
    }

    // ---- combat and items ------------------------------------------------

    pub(crate) fn attack(&mut self, attacker: Pid, target: Pid, ev: &mut Vec<Event>) {
        let Some(a) = self.entity(attacker) else {
            return;
        };
        let attacker_kind = a.kind;
        let (lo, hi) = a.kind.proto().atk;
        let dmg = self.rng.range(lo, hi);

        let Some(t) = self.entity_mut(target) else {
            return;
        };
        t.rss -= dmg;
        let (target_kind, pos, rss_max, dead) = (t.kind, t.pos, t.rss_max, t.rss <= 0);
        ev.push(Event::Hit {
            attacker,
            attacker_kind,
            target,
            target_kind,
            dmg,
            pos,
        });

        if target == self.player {
            self.stats.damage_taken += dmg;
            if dead {
                self.state = RunState::Dead { by: attacker_kind };
                ev.push(Event::PlayerDied {
                    by: attacker_kind,
                    by_pid: attacker,
                });
            }
        } else if dead {
            self.entities.retain(|e| e.pid != target);
            if attacker == self.player {
                self.stats.kills += 1;
            }
            // A dead process's memory goes back to the free list.
            let freed = (rss_max / 4).max(1);
            self.drop_pages(pos, freed);
            ev.push(Event::Died {
                pid: target,
                kind: target_kind,
                pos,
                freed,
            });
        }
    }

    fn drop_pages(&mut self, pos: Pos, pages: i32) {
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
        self.entities.retain(|e| e.pid == pid);
        self.pickups.clear();
        let entry = self.map.entry;
        if let Some(p) = self.entity_mut(pid) {
            p.pos = entry;
        }
        self.populate();
        self.update_fov();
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
        for s in self.rng.state() {
            h.u64(s);
        }
        h.u64(u64::from(self.depth));
        h.u64(u64::from(self.tick));
        h.u64(self.timer_vruntime);
        h.u64(u64::from(self.next_pid));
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
mod tests {
    use super::*;
    use crate::content::LEAK_CAP;

    /// Checks everything that must hold after any step.
    fn check_invariants(g: &Game) {
        let player_count = g.entities.iter().filter(|e| e.is_player()).count();
        assert_eq!(player_count, 1);
        for (i, e) in g.entities.iter().enumerate() {
            assert!(g.map.passable(e.pos), "{} stands on a solid cell", e.comm());
            assert!(e.rss <= e.rss_max);
            assert!(e.rss > 0 || (e.is_player() && g.is_over()));
            if e.kind == Kind::Leak {
                assert!(e.rss_max <= LEAK_CAP);
            }
            for other in &g.entities[i + 1..] {
                assert_ne!(e.pos, other.pos, "two entities share a cell");
                assert_ne!(e.pid, other.pid, "duplicate pid");
            }
        }
        for p in &g.pickups {
            assert!(g.map.passable(p.pos));
            assert!(p.pages > 0);
        }
        if !g.is_over() {
            // It is the player's turn: nobody is behind them in virtual time.
            let me = g.player();
            for e in &g.entities {
                assert!((me.vruntime, me.pid) <= (e.vruntime, e.pid));
            }
            assert!(g.timer_vruntime > me.vruntime);
            assert!(g.map.is_visible(me.pos));
        }
    }

    /// A game whose player cannot realistically be killed, for tests that
    /// need to reach a particular situation.
    fn sturdy_game(seed: u64) -> Game {
        let mut g = Game::new(seed);
        let pid = g.player;
        let p = g.entity_mut(pid).unwrap();
        p.rss = 100_000;
        p.rss_max = 100_000;
        g
    }

    fn random_action(rng: &mut Rng) -> Action {
        match rng.below(12) {
            0 => Action::Wait,
            1 => Action::Descend,
            _ => Action::Move(Dir::ALL[rng.below(8) as usize]),
        }
    }

    /// An action that makes progress: fight what is adjacent, otherwise walk
    /// to the exit and take it.
    fn sensible_action(g: &Game) -> Action {
        let me = g.player_pos();
        if let Some(foe) = g
            .entities
            .iter()
            .find(|e| !e.is_player() && e.pos.cheb(me) == 1)
        {
            return Action::Move(me.dir_to(foe.pos).unwrap());
        }
        if g.on_exit() {
            return Action::Descend;
        }
        let flow = path::flow_map(g.map.w(), g.map.h(), &[g.map.exit], |p| g.map.passable(p));
        match path::downhill(&flow, me, |p| g.entity_at(p).is_none()) {
            Some(next) => Action::Move(me.dir_to(next).unwrap()),
            None => Action::Wait,
        }
    }

    #[test]
    fn new_game_is_sane() {
        let g = Game::new(1);
        check_invariants(&g);
        assert_eq!(g.player_pos(), g.map.entry);
        assert_eq!(g.entities.len(), 1 + content::spawn_count(1));
        assert!(!g.pickups.is_empty());
        assert!(g.entities.iter().all(|e| e.is_player() || !e.awake));
    }

    #[test]
    fn same_seed_and_actions_give_same_state() {
        let mut inputs = Rng::new(99);
        let actions: Vec<Action> = (0..600).map(|_| random_action(&mut inputs)).collect();
        let run = |seed: u64| {
            let mut g = Game::new(seed);
            let mut events = Vec::new();
            for a in &actions {
                events.extend(g.step(*a));
            }
            (g.state_hash(), events, g)
        };
        let (h1, e1, g1) = run(5);
        let (h2, e2, g2) = run(5);
        assert_eq!(h1, h2);
        assert_eq!(e1, e2);
        assert_eq!(g1, g2);
        let (h3, _, _) = run(6);
        assert_ne!(h1, h3);
    }

    #[test]
    fn floors_do_not_depend_on_earlier_play() {
        // Two different routes to depth 2 must find the same floor there.
        let reach_depth_2 = |dawdle: u32| {
            let mut g = sturdy_game(11);
            for _ in 0..dawdle {
                g.step(Action::Wait);
            }
            for _ in 0..5000 {
                if g.depth > 1 {
                    break;
                }
                let a = sensible_action(&g);
                g.step(a);
            }
            assert_eq!(g.depth, 2);
            g
        };
        let (a, b) = (reach_depth_2(0), reach_depth_2(25));
        assert_ne!(a.tick, b.tick, "the two routes should differ");
        assert_eq!(a.map.tiles, b.map.tiles);
        let spawn = |g: &Game| -> Vec<(Kind, Pos)> {
            g.entities
                .iter()
                .filter(|e| !e.is_player())
                .map(|e| (e.kind, e.pos))
                .collect()
        };
        // Compare against a fresh look at the floor, before anything moved.
        assert_eq!(spawn(&a).len(), content::spawn_count(2));
        assert_eq!(a.pickups, b.pickups);
        assert_eq!(
            spawn(&a).iter().map(|s| s.0).collect::<Vec<_>>(),
            spawn(&b).iter().map(|s| s.0).collect::<Vec<_>>()
        );
    }

    #[test]
    fn walking_into_a_wall_costs_no_time() {
        // Use the first seed whose entry cell touches a wall.
        let (mut g, dir) = (0..200u64)
            .find_map(|seed| {
                let g = Game::new(seed);
                let me = g.player_pos();
                let dir = Dir::ALL
                    .into_iter()
                    .find(|d| !g.map.passable(me.step(*d)))?;
                Some((g, dir))
            })
            .expect("some seed starts next to a wall");
        let me = g.player_pos();
        let before = g.state_hash();
        let ev = g.step(Action::Move(dir));
        assert_eq!(ev, vec![Event::Bump { pos: me.step(dir) }]);
        assert_eq!(g.state_hash(), before);
        assert_eq!(g.tick, 0);

        // Descending away from the exit is likewise free.
        assert!(!g.on_exit());
        assert!(g.step(Action::Descend).is_empty());
        assert_eq!(g.state_hash(), before);
    }

    #[test]
    fn waiting_advances_one_tick() {
        let mut g = Game::new(4);
        for expected in 1..=5 {
            g.step(Action::Wait);
            assert_eq!(g.tick, expected);
        }
    }

    #[test]
    fn fuzz_random_play_keeps_invariants() {
        for seed in 0..60u64 {
            let mut g = Game::new(seed);
            let mut inputs = Rng::new(seed ^ 0xABCD);
            for _ in 0..800 {
                let a = random_action(&mut inputs);
                g.step(a);
                check_invariants(&g);
                if g.is_over() {
                    // A finished game ignores further input.
                    let h = g.state_hash();
                    assert!(g.step(Action::Wait).is_empty());
                    assert_eq!(g.state_hash(), h);
                    break;
                }
            }
        }
    }

    #[test]
    fn every_run_ends_and_unprotected_bots_can_die() {
        let mut deaths = 0;
        let mut deepest = 1;
        for seed in 0..80u64 {
            let mut g = Game::new(seed);
            for _ in 0..6000 {
                if g.is_over() {
                    break;
                }
                let a = sensible_action(&g);
                g.step(a);
                check_invariants(&g);
            }
            deepest = deepest.max(g.depth);
            match g.state {
                RunState::Won => assert_eq!(g.depth, FINAL_DEPTH),
                RunState::Dead { .. } => {
                    deaths += 1;
                    assert!(g.player().rss <= 0);
                }
                RunState::Playing => panic!("seed {seed} never finished"),
            }
        }
        assert!(
            deaths > 0,
            "a bot that walks into everything should die sometimes"
        );
        assert!(deepest > 1, "no run got past the first floor");
    }

    #[test]
    fn taking_the_last_exit_wins() {
        let mut g = sturdy_game(8);
        let mut descents = 0;
        for _ in 0..20_000 {
            if g.is_over() {
                break;
            }
            let a = sensible_action(&g);
            let ev = g.step(a);
            descents += ev
                .iter()
                .filter(|e| matches!(e, Event::Descended { .. }))
                .count();
            check_invariants(&g);
        }
        assert_eq!(g.state, RunState::Won);
        assert_eq!(g.depth, FINAL_DEPTH);
        assert_eq!(descents as u32, FINAL_DEPTH - 1);
        assert!(g.stats.kills > 0);
    }

    #[test]
    fn killing_a_hostile_frees_pages_where_it_stood() {
        let mut g = sturdy_game(2);
        for _ in 0..6000 {
            let a = sensible_action(&g);
            let ev = g.step(a);
            if let Some(Event::Died {
                pos, freed, pid, ..
            }) = ev.iter().find(|e| matches!(e, Event::Died { .. }))
            {
                let pile = g.pickup_at(*pos).expect("pages dropped at the corpse");
                assert!(pile.pages >= *freed);
                assert!(*freed >= 1);
                assert_eq!(g.stats.kills, 1);
                assert!(g.entity(*pid).is_none());
                return;
            }
            assert!(!g.is_over(), "run ended before the first kill");
        }
        panic!("no kill in 6000 steps");
    }

    #[test]
    fn pickups_heal_then_grow_the_address_space() {
        let mut g = Game::new(1);
        let pid = g.player;
        let here = g.player_pos();
        let mut ev = Vec::new();

        g.entity_mut(pid).unwrap().rss = 20;
        g.pickups.push(Pickup {
            pos: here,
            pages: 10,
        });
        g.collect_pickup(here, &mut ev);
        assert_eq!((g.player().rss, g.player().rss_max), (30, 48));

        // 26 pages into an 18-page hole: full heal, and a quarter of the
        // 8 surplus pages becomes new capacity.
        g.pickups.push(Pickup {
            pos: here,
            pages: 26,
        });
        g.collect_pickup(here, &mut ev);
        assert_eq!((g.player().rss, g.player().rss_max), (50, 50));
        assert_eq!(g.stats.pages_mapped, 36);
        assert!(g.pickup_at(here).is_none());
        assert_eq!(ev.len(), 2);
    }
}
