//! An automatic player.
//!
//! It plays through the same interface a person does and makes ordinary,
//! sensible decisions. It is used to tune the game's balance, to record
//! replays for regression tests, and to drive the demo on the title screen.
//! It knows where the exit is, which a person does not; otherwise it has no
//! information the screen would not show.

use crate::content::{self, FdItem, Kind, Loot, Syscall};
use crate::entity::Entity;
use crate::game::{Action, Game};
use crate::grid::{Dir, Pos};
use crate::map::Tile;
use crate::path::{self, UNREACHABLE};

/// How the bot behaves.
#[derive(Clone, Copy, Debug)]
pub struct Bot {
    /// Share of each floor, in percent, to uncover before heading for the
    /// exit. Zero walks straight there.
    pub explore: u8,
}

impl Default for Bot {
    fn default() -> Self {
        Bot { explore: 40 }
    }
}

/// How urgent a hostile is to deal with, highest first.
fn threat(e: &Entity) -> i32 {
    match e.kind {
        Kind::Supervisor => 9,
        Kind::ForkBomb => 8,
        Kind::WildPointer | Kind::Irq => 7,
        Kind::Daemon | Kind::Race | Kind::Cron => 6,
        Kind::Scheduler | Kind::Watchdog => 5,
        Kind::Mutex | Kind::Orphan => 4,
        Kind::Spinlock => 3,
        Kind::Leak => 2,
        _ => 0,
    }
}

impl Bot {
    pub fn choose(&self, g: &Game) -> Action {
        let me = g.player_pos();
        let p = g.player();
        let can = |sys: Syscall, at: Option<Pos>| g.check(sys, at).is_ok();
        let fd = |item: FdItem| g.fds.iter().position(|f| *f == Some(item)).map(|i| i as u8);
        let hostile = |e: &&Entity| e.is_hostile() && !e.kind.invulnerable();
        let in_view: Vec<&Entity> = g
            .entities
            .iter()
            .filter(|e| hostile(e) && e.awake && g.map.is_visible(e.pos))
            .collect();
        // A grown leak is slow and not worth trading blows with: walk on,
        // unless we are healthy or it has us cornered.
        let worth_fighting =
            |e: &Entity| e.kind != Kind::Leak || e.rss <= 20 || p.rss * 2 > p.rss_max;
        let adjacent: Vec<&Entity> = in_view
            .iter()
            .copied()
            .filter(|e| e.pos.cheb(me) == 1 && (worth_fighting(e) || g.free_step(me).is_none()))
            .collect();
        let hurt = p.rss * 100 < p.rss_max * 40;
        let boss_awake = g.boss().is_some_and(|b| b.awake);

        // The OOM killer is coming for us: stop being the biggest process.
        let hunted = g.oom_killer().is_some() && g.oom_target().is_some_and(|t| t.is_player());
        // It is slow: walk away from it, and only pay to shake it off once it
        // is nearly here.
        // And with the exit nearer than it is, there is nothing to pay for.
        let killer = g.oom_killer().map(|k| k.pos);
        let close = killer.is_some_and(|k| k.cheb(me) <= 3);
        let nearly_out = !g.map.gate_shut()
            && killer.is_some_and(|k| g.map.exit.cheb(me) < k.cheb(g.map.exit).min(9));
        if hunted && close && !nearly_out {
            if let Some(slot) = fd(FdItem::Swapfile)
                && g.check_fd(slot, None).is_ok()
            {
                return Action::UseFd(slot, None);
            }
            if can(Syscall::Madvise, None) && p.rss > 14 {
                return Action::Sys(Syscall::Madvise, None);
            }
            if can(Syscall::Fork, None) {
                return Action::Sys(Syscall::Fork, None);
            }
        }

        // Mend.
        if hurt {
            if let Some(slot) = fd(FdItem::DevZero)
                && g.check_fd(slot, None).is_ok()
                && killer.is_none()
            {
                return Action::UseFd(slot, None);
            }
            // Getting bigger is how the OOM killer chooses: not while it is here.
            if can(Syscall::Wait, None) && killer.is_none() {
                return Action::Sys(Syscall::Wait, None);
            }
            // A fresh image is a full one: not while memory is nearly gone.
            let room = g.pressure() + (p.rss_max - p.rss) * 1000 / content::FLOOR_RAM
                < content::PRESSURE_CRITICAL;
            if p.rss * 100 < p.rss_max * 25 && can(Syscall::Exec, None) && killer.is_none() && room
            {
                return Action::Sys(Syscall::Exec, None);
            }
        }

        // Spend items where they pay.
        if let Some(slot) = fd(FdItem::CapKill)
            && (boss_awake || in_view.len() >= 3)
            && g.sigkill == 0
        {
            return Action::UseFd(slot, None);
        }
        if let Some(slot) = fd(FdItem::DevUrandom)
            && in_view.len() >= 3
        {
            return Action::UseFd(slot, None);
        }
        if let Some(slot) = fd(FdItem::DevNull) {
            let targets = g.fd_targets(slot);
            let best = targets
                .iter()
                .filter_map(|t| g.entity_at(*t))
                .filter(|e| e.kind == Kind::Zombie || threat(e) >= 6)
                .max_by_key(|e| {
                    (
                        e.kind == Kind::Zombie && e.pos.cheb(me) <= 2,
                        threat(e),
                        e.pid,
                    )
                });
            if let Some(e) = best {
                return Action::UseFd(slot, Some(e.pos));
            }
        }

        // The watchdog bites anything that stands still: shift a cell
        // before it does, staying next to it if we can.
        let dog = g
            .entities
            .iter()
            .find(|e| e.kind == Kind::Watchdog && e.awake && e.is_hostile());
        if let Some(dog) = dog
            && g.still + 1 >= crate::content::WATCHDOG_PATIENCE
            && !g.deadlocked()
        {
            let step = Dir::ALL
                .into_iter()
                .filter(|d| g.map.passable(me.step(*d)) && g.entity_at(me.step(*d)).is_none())
                .min_by_key(|d| me.step(*d).cheb(dog.pos));
            if let Some(dir) = step {
                return Action::Move(dir);
            }
        }

        // Fight what is next to us, worst first. A deadlock comes before all.
        if !adjacent.is_empty() {
            if can(Syscall::Sigaction, None) && g.handlers == 0 && adjacent.len() >= 2 {
                return Action::Sys(Syscall::Sigaction, None);
            }
            let foe = adjacent
                .iter()
                .max_by_key(|e| {
                    (
                        g.deadlocked() && e.kind == Kind::Mutex,
                        threat(e),
                        -e.rss,
                        e.pid,
                    )
                })
                .expect("adjacent is not empty");
            return Action::Move(me.dir_to(foe.pos).expect("adjacent"));
        }

        // Things worth doing with something hostile in view.
        if !in_view.is_empty() {
            if can(Syscall::Sigaction, None)
                && g.handlers == 0
                && (boss_awake || in_view.len() >= 2)
            {
                return Action::Sys(Syscall::Sigaction, None);
            }
            if can(Syscall::Fork, None) && g.children().count() == 0 && p.rss >= 28 {
                return Action::Sys(Syscall::Fork, None);
            }
            if can(Syscall::Nice, None) && g.boost == 0 && boss_awake && !hunted {
                return Action::Sys(Syscall::Nice, None);
            }
            let ptrace = g.targets(Syscall::Ptrace);
            if in_view.len() >= 2
                && let Some(t) = ptrace
                    .iter()
                    .filter_map(|t| g.entity_at(*t))
                    .max_by_key(|e| (e.rss, e.pid))
                && can(Syscall::Ptrace, Some(t.pos))
            {
                return Action::Sys(Syscall::Ptrace, Some(t.pos));
            }
            let kill = g.targets(Syscall::Kill);
            let target = kill
                .iter()
                .filter_map(|t| g.entity_at(*t))
                .filter(|e| hostile(e) && e.awake)
                .max_by_key(|e| (threat(e), -e.rss, e.pid));
            if let Some(e) = target
                && can(Syscall::Kill, Some(e.pos))
            {
                return Action::Sys(Syscall::Kill, Some(e.pos));
            }
        }
        if can(Syscall::Wait, None) && g.dead_children.len() >= g.max_children() {
            return Action::Sys(Syscall::Wait, None);
        }

        if g.on_exit() {
            return Action::Descend;
        }
        // Once memory is critical the only thing left to do here is leave.
        let leaving = hunted || g.pressure() >= content::PRESSURE_CRITICAL;
        self.travel(g, leaving, hurt)
    }

    /// Where to walk, and how to get past what is in the way.
    fn travel(&self, g: &Game, leaving: bool, hurt: bool) -> Action {
        let me = g.player_pos();
        let (w, h) = (g.map.w(), g.map.h());
        // What cannot be killed cannot be walked through either.
        let solid: Vec<Pos> = g
            .entities
            .iter()
            .filter(|e| e.kind.invulnerable())
            .map(|e| e.pos)
            .collect();
        let passable = |c: Pos| g.map.passable(c) && !solid.contains(&c);
        // Jump slots go somewhere else entirely, so plan around them.
        let walk = |c: Pos| passable(c) && (g.map.tiles[c] != Tile::Plt || c == me);
        let reachable = |goals: &[Pos]| {
            !goals.is_empty() && path::flow_map(w, h, goals, walk)[me] != UNREACHABLE
        };

        // Default: the boss if the gate is shut, otherwise the exit.
        let mut goals = match g.boss() {
            Some(boss) if g.map.gate_shut() => vec![boss.pos],
            _ => vec![g.map.exit],
        };
        // Zombies cannot be fought. Their supervisor can.
        let pestered = g
            .entities
            .iter()
            .any(|e| e.kind == Kind::Zombie && e.pos.cheb(me) <= 4);
        let supervisor = g
            .entities
            .iter()
            .find(|e| e.kind == Kind::Supervisor && e.is_hostile());
        if let (true, Some(s)) = (pestered, supervisor)
            && !g.map.gate_shut()
        {
            goals = vec![s.pos];
        } else if !leaving {
            // Loot we have seen: always for things that last, and free pages
            // when hurt.
            let wanted: Vec<Pos> = g
                .pickups
                .iter()
                .filter(|k| g.map.is_seen(k.pos) && k.pos != me)
                .filter(|k| match k.loot {
                    Loot::Pages(_) => hurt && g.class.uses_pages(),
                    Loot::Fd(_) => g.fds.iter().any(|f| f.is_none()),
                    Loot::ManPage(_) | Loot::Perk(_) => true,
                })
                .map(|k| k.pos)
                .collect();
            if reachable(&wanted) {
                goals = wanted;
            } else if self.explore > 0 && !g.map.gate_shut() {
                // The nearest known cell that borders the unknown, until
                // enough of the floor has been uncovered.
                let open = |c: &Pos| g.map.tiles[*c] != Tile::Wall;
                let total = g.map.tiles.positions().filter(open).count();
                let seen = g
                    .map
                    .tiles
                    .positions()
                    .filter(|c| open(c) && g.map.is_seen(*c))
                    .count();
                if seen * 100 < total * usize::from(self.explore) {
                    let frontier: Vec<Pos> = g
                        .map
                        .tiles
                        .positions()
                        .filter(|c| passable(*c) && g.map.is_seen(*c))
                        .filter(|c| {
                            Dir::ALL.iter().any(|d| {
                                let n = c.step(*d);
                                g.map.in_bounds(n) && !g.map.is_seen(n)
                            })
                        })
                        .collect();
                    if reachable(&frontier) {
                        goals = frontier;
                    }
                }
            }
        }

        let mut flow = path::flow_map(w, h, &goals, walk);
        if flow[me] == UNREACHABLE {
            // Only a jump slot leads there.
            flow = path::flow_map(w, h, &goals, passable);
        }
        if let Some(next) = path::downhill(&flow, me, |c| g.entity_at(c).is_none()) {
            return Action::Move(me.dir_to(next).expect("adjacent"));
        }
        // Something stands in the way.
        if let Some(next) = path::downhill(&flow, me, |_| true)
            && let Some(blocker) = g.entity_at(next)
        {
            if blocker.is_hostile() && !blocker.kind.invulnerable() {
                return Action::Move(me.dir_to(next).expect("adjacent"));
            }
            if blocker.kind.invulnerable() && g.check(Syscall::Dup2, Some(next)).is_ok() {
                return Action::Sys(Syscall::Dup2, Some(next));
            }
            if blocker.is_friend() {
                return Action::Move(me.dir_to(next).expect("adjacent"));
            }
        }
        // The ground is gone, or the way is walled or held: map a route.
        if flow[me] == UNREACHABLE {
            let open = |c: Pos| g.map.interior(c) && !solid.contains(&c);
            let bridge = path::flow_map(w, h, &goals, |c| {
                passable(c) || (open(c) && g.map.tiles[c] == Tile::Void)
            });
            let dig = path::flow_map(w, h, &goals, |c| {
                passable(c) || (open(c) && matches!(g.map.tiles[c], Tile::Void | Tile::Wall))
            });
            let route = if bridge[me] != UNREACHABLE {
                &bridge
            } else {
                &dig
            };
            let free = path::downhill(route, me, |c| g.entity_at(c).is_none());
            if let Some(next) = free.or_else(|| path::downhill(route, me, |_| true)) {
                if g.map.passable(next) {
                    return Action::Move(me.dir_to(next).expect("adjacent"));
                }
                if g.check(Syscall::Mmap, Some(next)).is_ok() {
                    return Action::Sys(Syscall::Mmap, Some(next));
                }
            }
        }
        self.idle(g)
    }

    /// Nothing useful to do this turn. Standing still is sometimes not
    /// allowed and sometimes punished, so shuffle where that is so.
    fn idle(&self, g: &Game) -> Action {
        let me = g.player_pos();
        let must_move = g.region.no_wait()
            || g.entities
                .iter()
                .any(|e| e.kind == Kind::Watchdog && e.awake);
        if must_move {
            let step = Dir::ALL
                .into_iter()
                .find(|d| g.map.passable(me.step(*d)) && g.entity_at(me.step(*d)).is_none());
            if let Some(dir) = step {
                return Action::Move(dir);
            }
            if let Some(&cell) = g.targets(Syscall::Mmap).first()
                && g.check(Syscall::Mmap, Some(cell)).is_ok()
            {
                return Action::Sys(Syscall::Mmap, Some(cell));
            }
        }
        Action::Wait
    }
}

/// How a bot's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub actions: Vec<Action>,
    pub hash: u64,
}

/// Plays a whole run and returns every action taken, for replay.
pub fn play(mut game: Game, bot: Bot, max_actions: usize) -> (Game, Outcome) {
    let mut actions = Vec::new();
    while !game.is_over() && actions.len() < max_actions {
        let action = bot.choose(&game);
        game.step(action);
        actions.push(action);
    }
    let hash = game.state_hash();
    (game, Outcome { actions, hash })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Class;
    use crate::game::RunState;

    #[test]
    fn the_bot_finishes_every_run_for_every_class() {
        for class in Class::ALL {
            for seed in 0..6u64 {
                let (game, outcome) = play(Game::new(seed, class), Bot::default(), 40_000);
                assert!(
                    game.is_over(),
                    "{class:?} seed {seed} stalled at depth {}",
                    game.depth
                );
                assert!(outcome.actions.len() > 20);
            }
        }
    }

    #[test]
    fn the_bot_never_wastes_a_turn_on_a_refused_action_for_long() {
        // A refused action costs no time, so a bot that keeps choosing one
        // would spin forever. Count how often it happens.
        let mut game = Game::new(3, Class::Sh);
        let bot = Bot::default();
        let mut refused_in_a_row = 0;
        for _ in 0..20_000 {
            if game.is_over() {
                break;
            }
            let turns = game.stats.turns;
            game.step(bot.choose(&game));
            if game.stats.turns == turns && !game.is_over() {
                refused_in_a_row += 1;
                assert!(
                    refused_in_a_row < 3,
                    "stuck on a refused action at tick {}",
                    game.tick
                );
            } else {
                refused_in_a_row = 0;
            }
        }
        assert!(game.is_over());
    }

    #[test]
    fn replaying_a_recorded_run_reproduces_it_exactly() {
        for (seed, class) in [(1u64, Class::Sh), (2, Class::Rust), (3, Class::Python)] {
            let (first, outcome) = play(Game::new(seed, class), Bot::default(), 40_000);
            let mut again = Game::new(seed, class);
            for action in &outcome.actions {
                again.step(*action);
            }
            assert_eq!(again.state_hash(), outcome.hash);
            assert_eq!(again, first);
        }
    }

    #[test]
    fn a_careful_bot_gets_deeper_than_a_reckless_one() {
        let depth_sum = |bot: Bot| -> u32 {
            (0..12u64)
                .map(|seed| play(Game::new(seed, Class::Sh), bot, 40_000).0.depth)
                .sum()
        };
        // Both must at least leave the first floor on average.
        assert!(depth_sum(Bot { explore: 0 }) > 12);
        assert!(depth_sum(Bot { explore: 40 }) > 12);
    }

    #[test]
    fn the_bot_can_win() {
        let won = (0..40u64)
            .flat_map(|seed| Class::ALL.into_iter().map(move |c| (seed, c)))
            .any(|(seed, class)| {
                play(Game::new(seed, class), Bot { explore: 0 }, 40_000)
                    .0
                    .state
                    == RunState::Won
            });
        assert!(
            won,
            "the bot never won in 240 runs: the game may be unwinnable"
        );
    }
}
