use super::*;
use crate::content::{Faction, LEAK_CAP, OOM_OFF};

// ---- helpers ---------------------------------------------------------------

/// Checks everything that must hold after any step.
fn check_invariants(g: &Game) {
    assert_eq!(g.entities.iter().filter(|e| e.is_player()).count(), 1);
    assert!(g.entities.iter().filter(|e| e.is_kernel()).count() <= 1);
    assert!(g.children().count() <= MAX_CHILDREN);
    assert!((0..=CPU_MAX).contains(&g.cpu), "cpu {}", g.cpu);
    assert!((0..=1000).contains(&g.pressure()));
    assert_eq!(
        g.map.tiles[g.map.exit],
        Tile::Exit,
        "the exit was destroyed"
    );

    for (i, e) in g.entities.iter().enumerate() {
        if e.is_kernel() {
            assert!(g.map.in_bounds(e.pos));
        } else {
            assert!(g.map.passable(e.pos), "{} stands on a solid cell", e.comm());
            assert!(
                e.rss <= e.rss_max,
                "{} rss {} > max {}",
                e.comm(),
                e.rss,
                e.rss_max
            );
            assert!(e.rss > 0 || (e.is_player() && g.is_over()));
        }
        if e.kind == Kind::Leak {
            assert!(e.rss_max <= LEAK_CAP);
        }
        for other in &g.entities[i + 1..] {
            assert_ne!(e.pos, other.pos, "two entities share a cell");
            assert_ne!(e.pid, other.pid, "duplicate pid");
        }
    }
    for p in &g.pickups {
        assert!(g.map.passable(p.pos), "pages on a solid cell");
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

/// No memory pressure, and a player who cannot realistically be killed.
/// For tests that need to reach a particular situation.
fn sturdy_game(seed: u64) -> Game {
    let mut g = Game::with_rules(seed, Rules { pressure: false });
    let pid = g.player;
    let p = g.entity_mut(pid).unwrap();
    p.rss = 100_000;
    p.rss_max = 100_000;
    g
}

/// No memory pressure and an ordinary player.
fn calm_game(seed: u64) -> Game {
    Game::with_rules(seed, Rules { pressure: false })
}

/// Normal rules, but the player is the only process on the floor.
fn lonely_game(seed: u64) -> Game {
    let mut g = Game::new(seed);
    g.entities.retain(|e| e.is_player());
    g.reset_pressure();
    g
}

/// Forces pressure to at least `permille` by adjusting the kernel's share.
fn set_pressure(g: &mut Game, permille: i32) {
    let target_mb = (permille * FLOOR_RAM + 999) / 1000;
    g.kmem_q = (target_mb - g.process_rss()) * 4;
    g.kmem_floor_q = g.kmem_q - RECLAIM_CREDIT_MB * 4;
    assert!(g.pressure() >= permille);
    assert!(g.pressure() <= permille + 4);
}

fn spawn_at(g: &mut Game, kind: Kind, pos: Pos) -> Pid {
    assert!(g.entity_at(pos).is_none());
    g.next_pid += 1;
    let pid = if kind == Kind::OomKiller {
        OOM_KILLER_PID
    } else {
        g.next_pid
    };
    let mut e = Entity::spawn(pid, kind, pos, g.player().vruntime);
    e.awake = true;
    g.entities.push(e);
    pid
}

/// Visible, walkable, empty cells, nearest to the player first.
fn open_cells(g: &Game) -> Vec<Pos> {
    let me = g.player_pos();
    let mut cells: Vec<Pos> = g
        .map
        .tiles
        .positions()
        .filter(|p| {
            g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && g.entity_at(*p).is_none()
        })
        .collect();
    cells.sort_by_key(|p| (me.dist2(*p), p.y, p.x));
    cells
}

/// The walkable cell furthest from the player.
fn far_cell(g: &Game) -> Pos {
    let flow = path::flow_map(g.map.w(), g.map.h(), &[g.player_pos()], |p| {
        g.map.passable(p)
    });
    g.map
        .tiles
        .positions()
        .filter(|p| {
            g.map.tiles[*p] == Tile::Floor && flow[*p] != UNREACHABLE && g.entity_at(*p).is_none()
        })
        .max_by_key(|p| flow[*p])
        .unwrap()
}

fn random_action(g: &Game, rng: &mut Rng) -> Action {
    let me = g.player_pos();
    let near = |rng: &mut Rng, r: i32| Pos::new(me.x + rng.range(-r, r), me.y + rng.range(-r, r));
    match rng.below(20) {
        0 => Action::Wait,
        1 => Action::Descend,
        2 => Action::Fork,
        3 => Action::Madvise,
        4 | 5 => Action::Kill(near(rng, 8)),
        6 | 7 => Action::Mmap(near(rng, 3)),
        _ => Action::Move(Dir::ALL[rng.below(8) as usize]),
    }
}

/// An action that makes progress: fight what is adjacent, otherwise walk to
/// the exit and take it, bridging reclaimed ground if the way is cut.
fn sensible_action(g: &Game) -> Action {
    let me = g.player_pos();
    if let Some(foe) = g
        .entities
        .iter()
        .find(|e| e.is_hostile() && e.pos.cheb(me) == 1)
    {
        return Action::Move(me.dir_to(foe.pos).unwrap());
    }
    if g.on_exit() {
        return Action::Descend;
    }
    let (w, h) = (g.map.w(), g.map.h());
    let flow = path::flow_map(w, h, &[g.map.exit], |p| g.map.passable(p));
    if let Some(next) = path::downhill(&flow, me, |p| g.entity_at(p).is_none()) {
        return Action::Move(me.dir_to(next).unwrap());
    }
    if flow[me] == UNREACHABLE {
        let through_void = path::flow_map(w, h, &[g.map.exit], |p| {
            g.map.passable(p) || g.map.tiles[p] == Tile::Void
        });
        if let Some(next) = path::downhill(&through_void, me, |p| g.entity_at(p).is_none()) {
            if g.map.passable(next) {
                return Action::Move(me.dir_to(next).unwrap());
            }
            if g.check(Syscall::Mmap, Some(next)).is_ok() {
                return Action::Mmap(next);
            }
        }
    }
    Action::Wait
}

fn find(ev: &[Event], pred: impl Fn(&Event) -> bool) -> Option<&Event> {
    ev.iter().find(|e| pred(e))
}

/// Steps with `Wait` until an event matches, returning it.
fn wait_for(g: &mut Game, limit: usize, pred: impl Fn(&Event) -> bool) -> Event {
    for _ in 0..limit {
        let ev = g.step(Action::Wait);
        check_invariants(g);
        if let Some(e) = find(&ev, &pred) {
            return e.clone();
        }
        assert!(!g.is_over(), "run ended while waiting");
    }
    panic!("no matching event in {limit} steps");
}

// ---- the basics ------------------------------------------------------------

#[test]
fn new_game_is_sane() {
    let g = Game::new(1);
    check_invariants(&g);
    assert_eq!(g.player_pos(), g.map.entry);
    assert_eq!(g.entities.len(), 1 + content::spawn_count(1));
    assert!(!g.pickups.is_empty());
    assert!(g.entities.iter().all(|e| e.is_player() || !e.awake));
    assert_eq!(g.cpu, CPU_MAX);
    let start = content::start_pressure(1);
    assert!(
        (start - 4..=start).contains(&g.pressure()),
        "{}",
        g.pressure()
    );
    assert!(g.oom_killer().is_none());
}

#[test]
fn same_seed_and_actions_give_same_state() {
    let run = |seed: u64| {
        let mut g = Game::new(seed);
        let mut inputs = Rng::new(99);
        let mut events = Vec::new();
        for _ in 0..800 {
            let a = random_action(&g, &mut inputs);
            events.extend(g.step(a));
        }
        (g.state_hash(), events, g)
    };
    let (h1, e1, g1) = run(5);
    let (h2, e2, g2) = run(5);
    assert_eq!(h1, h2);
    assert_eq!(e1, e2);
    assert_eq!(g1, g2);
    assert_ne!(h1, run(6).0);
    // The script should have exercised more than walking.
    assert!(e1.iter().any(|e| matches!(e, Event::Errno { .. })));
    assert!(
        e1.iter()
            .any(|e| matches!(e, Event::Forked { .. } | Event::Madvised { .. }))
    );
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
    assert_eq!(a.pickups, b.pickups);
    let kinds = |g: &Game| -> Vec<Kind> {
        g.entities
            .iter()
            .filter(|e| e.is_hostile())
            .map(|e| e.kind)
            .collect()
    };
    assert_eq!(kinds(&a).len(), content::spawn_count(2));
    assert_eq!(kinds(&a), kinds(&b));
}

#[test]
fn impossible_actions_cost_no_time() {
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

    assert_eq!(
        g.step(Action::Move(dir)),
        vec![Event::Bump { pos: me.step(dir) }]
    );
    assert!(!g.on_exit());
    assert!(g.step(Action::Descend).is_empty());
    // A refused syscall reports why and changes nothing.
    let empty = open_cells(&g)[0];
    assert_eq!(
        g.step(Action::Kill(empty)),
        vec![Event::Errno {
            sys: Syscall::Kill,
            errno: Errno::Esrch
        }]
    );
    assert_eq!(g.state_hash(), before);
    assert_eq!(g.tick, 0);
}

#[test]
fn waiting_advances_one_tick_and_refills_cpu() {
    let mut g = calm_game(4);
    g.cpu = 3;
    for expected in 1..=12u32 {
        g.step(Action::Wait);
        assert_eq!(g.tick, expected);
        assert_eq!(g.cpu, 3 + (expected / CPU_REGEN_PERIOD) as i32);
    }
    for _ in 0..60 {
        g.step(Action::Wait);
    }
    assert_eq!(g.cpu, CPU_MAX);
}

#[test]
fn fuzz_random_play_keeps_invariants() {
    for seed in 0..60u64 {
        let mut g = Game::new(seed);
        let mut inputs = Rng::new(seed ^ 0xABCD);
        for _ in 0..800 {
            let a = random_action(&g, &mut inputs);
            let visible_before: Vec<Pos> = g
                .map
                .tiles
                .positions()
                .filter(|p| g.map.is_visible(*p))
                .collect();
            let ev = g.step(a);
            check_invariants(&g);
            for e in &ev {
                if let Event::Reclaimed { cells } = e {
                    for c in cells {
                        assert_eq!(g.map.tiles[*c], Tile::Void);
                        assert!(g.map.is_seen(*c), "reclaimed an unexplored cell");
                        // Waiting does not change what is in view.
                        if a == Action::Wait {
                            assert!(!visible_before.contains(c), "reclaimed a visible cell");
                        }
                    }
                }
            }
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
fn every_run_ends_and_careless_bots_die() {
    let mut deaths = 0;
    let mut deepest = 1;
    for seed in 0..80u64 {
        let mut g = Game::new(seed);
        for _ in 0..8000 {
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
            RunState::Dead { .. } => deaths += 1,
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
        }) = find(&ev, |e| matches!(e, Event::Died { .. }))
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

    // 26 pages into an 18-page hole: full heal, and a quarter of the 8
    // surplus pages becomes new capacity.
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

// ---- memory pressure -------------------------------------------------------

#[test]
fn pressure_counts_processes_and_creeps_up() {
    let mut g = lonely_game(3);
    let p0 = g.pressure();
    for _ in 0..40 {
        g.step(Action::Wait);
    }
    // Forty ticks of kernel leak at depth 1.
    let leaked_mb = 40 * content::kernel_leak_rate(1) / 4;
    let expected = p0 + leaked_mb * 1000 / FLOOR_RAM;
    assert!(
        (expected - 4..=expected + 4).contains(&g.pressure()),
        "{} vs {expected}",
        g.pressure()
    );

    // A process's memory is part of it, and leaves with the process.
    let (used, before) = (g.mem_used(), g.pressure());
    let cell = open_cells(&g)[3];
    let pid = spawn_at(&mut g, Kind::Leak, cell);
    g.entity_mut(pid).unwrap().rss = 51;
    assert_eq!(g.mem_used(), used + 51);
    assert_eq!(g.pressure(), (used + 51) * 1000 / FLOOR_RAM);
    g.entities.retain(|e| e.pid != pid);
    assert_eq!((g.mem_used(), g.pressure()), (used, before));

    // With the rule off there is no pressure at all.
    let mut calm = calm_game(3);
    for _ in 0..200 {
        calm.step(Action::Wait);
    }
    assert_eq!(calm.pressure(), 0);
    assert_eq!(calm.stats.reclaimed, 0);
}

#[test]
fn kswapd_sleeps_below_its_watermark() {
    let mut g = lonely_game(3);
    // Walk a while so that there is something out of view to reclaim.
    for _ in 0..15 {
        let a = sensible_action(&g);
        g.step(a);
    }
    assert!(g.pressure() < KSWAPD_ON);
    assert_eq!(g.stats.reclaimed, 0);
    assert!(g.map.tiles.cells().iter().all(|t| *t != Tile::Void));
}

#[test]
fn kswapd_reclaims_least_recently_seen_cells_first() {
    let mut g = lonely_game(3);
    let eligible = |g: &Game| -> Vec<Pos> {
        g.map
            .tiles
            .positions()
            .filter(|p| {
                g.map.tiles[*p] == Tile::Floor && g.map.is_seen(*p) && !g.map.is_visible(*p)
            })
            .collect()
    };
    for _ in 0..400 {
        if eligible(&g).len() >= 40 {
            break;
        }
        let a = sensible_action(&g);
        g.step(a);
    }
    let before = eligible(&g);
    assert!(
        before.len() >= 40,
        "only {} cells out of view",
        before.len()
    );

    set_pressure(&mut g, 700);
    let rate = content::reclaim_rate(g.pressure());
    assert_eq!(rate, 3);
    let pressure_before = g.pressure();
    let ev = g.step(Action::Wait);
    let Some(Event::Reclaimed { cells }) = find(&ev, |e| matches!(e, Event::Reclaimed { .. }))
    else {
        panic!("nothing reclaimed: {ev:?}");
    };
    assert_eq!(cells.len(), rate);
    assert_eq!(g.stats.reclaimed as usize, rate);
    let newest_taken = cells.iter().map(|c| g.map.last_used[*c]).max().unwrap();
    for c in cells {
        assert!(before.contains(c));
        assert_eq!(g.map.tiles[*c], Tile::Void);
        assert!(!g.map.passable(*c) && !g.map.opaque(*c));
    }
    for kept in before.iter().filter(|c| !cells.contains(c)) {
        assert!(
            g.map.last_used[*kept] >= newest_taken,
            "a fresher cell went before an older one"
        );
    }
    // Reclaim gave back as much as the kernel leaked this tick, so pressure
    // did not rise.
    assert!(g.pressure() <= pressure_before);
    assert!(find(&ev, |e| matches!(e, Event::Pressure { stage: 1, .. })).is_some());
}

#[test]
fn kswapd_cannot_touch_what_is_in_view_or_unexplored() {
    let mut g = lonely_game(3);
    // At the start everything the player has seen is still in view.
    set_pressure(&mut g, 850);
    let tiles_before = g.map.tiles.clone();
    for _ in 0..5 {
        let ev = g.step(Action::Wait);
        assert!(find(&ev, |e| matches!(e, Event::Reclaimed { .. })).is_none());
    }
    assert_eq!(g.map.tiles, tiles_before);
    assert_eq!(g.stats.reclaimed, 0);
}

#[test]
fn reclaimed_ground_takes_its_free_pages_with_it() {
    let mut g = lonely_game(3);
    for _ in 0..400 {
        let out_of_view = g
            .map
            .tiles
            .positions()
            .filter(|p| {
                g.map.tiles[*p] == Tile::Floor && g.map.is_seen(*p) && !g.map.is_visible(*p)
            })
            .count();
        if out_of_view >= 10 {
            break;
        }
        let a = sensible_action(&g);
        g.step(a);
    }
    // Put pages on every out-of-view cell, then let kswapd eat some.
    g.pickups.clear();
    for p in g.map.tiles.positions().collect::<Vec<_>>() {
        if g.map.tiles[p] == Tile::Floor && g.map.is_seen(p) && !g.map.is_visible(p) {
            g.pickups.push(Pickup { pos: p, pages: 5 });
        }
    }
    let piles = g.pickups.len();
    set_pressure(&mut g, 700);
    g.step(Action::Wait);
    assert_eq!(g.pickups.len(), piles - 3);
    check_invariants(&g);
}

// ---- the OOM killer --------------------------------------------------------

#[test]
fn oom_target_is_the_biggest_process_and_ties_go_to_the_newest() {
    let mut g = lonely_game(5);
    assert_eq!(g.oom_target().unwrap().pid, g.player);

    let cell = open_cells(&g)[4];
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    g.entity_mut(leak).unwrap().rss = 50;
    g.entity_mut(leak).unwrap().rss_max = 50;
    assert_eq!(
        g.oom_target().unwrap().pid,
        leak,
        "50M beats the player's 48M"
    );

    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 50;
    g.entity_mut(pid).unwrap().rss_max = 60;
    assert_eq!(
        g.oom_target().unwrap().pid,
        leak,
        "a tie goes to the newer process"
    );

    g.entity_mut(pid).unwrap().rss = 60;
    assert_eq!(g.oom_target().unwrap().pid, pid);
}

#[test]
fn oom_killer_takes_the_fattest_process_then_leaves() {
    let mut g = lonely_game(5);
    let cell = far_cell(&g);
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    {
        let e = g.entity_mut(leak).unwrap();
        e.rss = 60;
        e.rss_max = 60;
        e.awake = false;
    }
    set_pressure(&mut g, OOM_ON + 10);

    let ev = g.step(Action::Wait);
    let Some(Event::OomInvoked {
        target,
        target_kind,
        pos,
        score,
    }) = find(&ev, |e| matches!(e, Event::OomInvoked { .. }))
    else {
        panic!("oom killer not invoked: {ev:?}");
    };
    assert_eq!((*target, *target_kind), (leak, Kind::Leak));
    assert!(*score >= 60 * 1000 / FLOOR_RAM);
    assert!(
        OOM_SPAWN_RING.contains(&pos.cheb(cell)),
        "spawned {} away",
        pos.cheb(cell)
    );
    assert_eq!(g.oom_killer().unwrap().faction(), Faction::Kernel);
    assert!(find(&ev, |e| matches!(e, Event::Pressure { stage: 2, .. })).is_some());

    let killed = wait_for(&mut g, 60, |e| matches!(e, Event::OomKill { .. }));
    let Event::OomKill { pid, kind, rss, .. } = killed else {
        unreachable!()
    };
    assert_eq!((pid, kind), (leak, Kind::Leak));
    assert!(rss >= 60, "a sleeping leak still grows: {rss}");
    assert!(g.entity(leak).is_none());
    assert_eq!(g.stats.oom_kills, 1);
    assert_eq!(g.stats.kills, 0, "the kernel's kills are not yours");
    assert!(
        g.pickups.iter().all(|p| p.pos != cell),
        "an OOM kill drops nothing"
    );
    assert!(
        g.pressure() < OOM_OFF,
        "pressure {} after the kill",
        g.pressure()
    );

    let done = wait_for(&mut g, 5, |e| matches!(e, Event::OomDone { .. }));
    assert!(matches!(done, Event::OomDone { permille } if permille < OOM_OFF));
    assert!(g.oom_killer().is_none());
    assert_eq!(g.state, RunState::Playing);
}

#[test]
fn oom_killer_kills_the_player_when_they_are_the_biggest() {
    let mut g = lonely_game(5);
    set_pressure(&mut g, OOM_ON + 30);
    let mut last = Vec::new();
    for _ in 0..80 {
        if g.is_over() {
            break;
        }
        last = g.step(Action::Wait);
        check_invariants(&g);
    }
    assert_eq!(
        g.state,
        RunState::Dead {
            by: Kind::OomKiller
        }
    );
    let died = find(&last, |e| matches!(e, Event::PlayerDied { .. })).unwrap();
    assert_eq!(
        died.describe().unwrap().1,
        "Out of memory: Killed process 4242 (sh)"
    );
    assert!(
        g.player().rss > 0,
        "it does not wear you down; it just kills you"
    );
}

#[test]
fn madvise_can_hand_the_oom_killer_someone_else() {
    let mut g = lonely_game(5);
    let cell = far_cell(&g);
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    {
        let e = g.entity_mut(leak).unwrap();
        e.rss = 44;
        e.rss_max = 44;
        e.awake = false;
    }
    assert_eq!(g.oom_target().unwrap().pid, g.player, "48M against 44M");

    let ev = g.step(Action::Madvise);
    assert_eq!(
        ev[0],
        Event::Madvised {
            dropped: 12,
            rss: 36
        }
    );
    assert_eq!(g.player().rss, 36);
    assert_eq!(
        g.player().rss_max,
        48,
        "capacity is kept; only what is resident goes"
    );
    assert_eq!(g.oom_target().unwrap().pid, leak);

    // And with too little left there is nothing to give back.
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = MADVISE_MIN_RSS - 1;
    assert_eq!(
        g.step(Action::Madvise),
        vec![Event::Errno {
            sys: Syscall::Madvise,
            errno: Errno::Enomem
        }]
    );
}

#[test]
fn oom_killer_leaves_when_pressure_eases_before_it_arrives() {
    let mut g = lonely_game(5);
    set_pressure(&mut g, OOM_ON + 10);
    g.step(Action::Wait);
    assert!(g.oom_killer().is_some());
    set_pressure(&mut g, 500);
    wait_for(&mut g, 5, |e| matches!(e, Event::OomDone { .. }));
    assert!(g.oom_killer().is_none());
    assert_eq!(g.state, RunState::Playing);
}

#[test]
fn the_oom_killer_cannot_be_fought() {
    let mut g = calm_game(5);
    let cells = open_cells(&g);
    let me = g.player_pos();
    let next_to_me = *cells.iter().find(|c| c.cheb(me) == 1).unwrap();
    spawn_at(&mut g, Kind::OomKiller, next_to_me);
    let before = g.state_hash();

    assert_eq!(
        g.step(Action::Kill(next_to_me)),
        vec![Event::Errno {
            sys: Syscall::Kill,
            errno: Errno::Eperm
        }]
    );
    let dir = me.dir_to(next_to_me).unwrap();
    assert_eq!(
        g.step(Action::Move(dir)),
        vec![Event::Bump { pos: next_to_me }]
    );
    assert_eq!(g.state_hash(), before);
    assert_eq!(g.oom_killer().unwrap().oom_score(), None);
}

// ---- syscalls --------------------------------------------------------------

#[test]
fn fork_splits_memory_and_is_limited() {
    let mut g = calm_game(6);
    let me = g.player_pos();

    let ev = g.step(Action::Fork);
    let Some(Event::Forked { child, pos, rss }) = find(&ev, |e| matches!(e, Event::Forked { .. }))
    else {
        panic!("{ev:?}");
    };
    assert_eq!(*rss, 12, "a quarter of 48M");
    assert_eq!(g.player().rss, 36);
    assert_eq!(pos.cheb(me), 1);
    let c = g.entity(*child).unwrap();
    assert_eq!(
        (c.kind, c.ppid, c.rss, c.rss_max),
        (Kind::Child, g.player, 12, 12)
    );
    assert_eq!(g.cpu, CPU_MAX - Syscall::Fork.cost());
    assert_eq!(g.stats.syscalls, 1);

    // Not enough quantum for a second one yet.
    g.cpu = Syscall::Fork.cost() - 1;
    assert_eq!(
        g.step(Action::Fork),
        vec![Event::Errno {
            sys: Syscall::Fork,
            errno: Errno::Eagain
        }]
    );
    g.cpu = CPU_MAX;
    assert!(matches!(
        g.step(Action::Fork)[0],
        Event::Forked { rss: 9, .. }
    ));
    assert_eq!(g.children().count(), 2);
    assert_eq!(g.player().rss, 27);

    // The process limit, then the memory floor.
    g.cpu = CPU_MAX;
    assert_eq!(g.check(Syscall::Fork, None), Err(Errno::Eagain));
    g.entities.retain(|e| e.kind != Kind::Child);
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = FORK_MIN_RSS - 1;
    assert_eq!(g.check(Syscall::Fork, None), Err(Errno::Enomem));
}

#[test]
fn a_child_fights_follows_and_swaps_places() {
    let mut g = calm_game(6);
    g.entities.retain(|e| e.is_player());
    let ev = g.step(Action::Fork);
    let Event::Forked {
        child,
        pos: child_pos,
        ..
    } = ev[0]
    else {
        panic!("{ev:?}")
    };

    // Walking into your fork changes places with it.
    let me = g.player_pos();
    let ev = g.step(Action::Move(me.dir_to(child_pos).unwrap()));
    assert_eq!(g.player_pos(), child_pos);
    assert!(
        ev.iter()
            .filter(|e| matches!(e, Event::Moved { .. }))
            .count()
            >= 2
    );
    check_invariants(&g);

    // It keeps up when you walk away.
    for _ in 0..12 {
        let a = sensible_action(&g);
        g.step(a);
        check_invariants(&g);
    }
    let c = g.entity(child).unwrap();
    assert!(
        c.pos.cheb(g.player_pos()) <= 3,
        "child fell {} behind",
        c.pos.cheb(g.player_pos())
    );

    // And it attacks a hostile that comes next to it.
    let c_pos = g.entity(child).unwrap().pos;
    let spot = open_cells(&g)
        .into_iter()
        .find(|p| p.cheb(c_pos) == 1)
        .unwrap();
    let foe = spawn_at(&mut g, Kind::Leak, spot);
    let mut child_hit = false;
    for _ in 0..6 {
        let ev = g.step(Action::Wait);
        child_hit |= ev.iter().any(|e| {
            matches!(e, Event::Hit { attacker, target, .. } if *attacker == child && *target == foe)
        });
    }
    assert!(child_hit, "the child never attacked");
}

#[test]
fn kill_signals_a_visible_process_in_range() {
    let mut g = calm_game(7);
    g.entities.retain(|e| e.is_player());
    let me = g.player_pos();
    let cells = open_cells(&g);
    let near = *cells
        .iter()
        .find(|c| (3..=Syscall::Kill.range()).contains(&c.cheb(me)))
        .unwrap();
    let foe = spawn_at(&mut g, Kind::Leak, near);
    g.entity_mut(foe).unwrap().rss = 40;
    g.entity_mut(foe).unwrap().rss_max = 40;

    let ev = g.step(Action::Kill(near));
    let Event::Signalled { target, dmg, .. } = ev[0] else {
        panic!("{ev:?}")
    };
    assert_eq!(target, foe);
    assert!((KILL_DAMAGE.0..=KILL_DAMAGE.1).contains(&dmg));
    assert_eq!(g.cpu, CPU_MAX - Syscall::Kill.cost());

    // Enough signals finish it, and that counts as your kill.
    for _ in 0..10 {
        if g.entity(foe).is_none() {
            break;
        }
        g.cpu = CPU_MAX;
        g.step(Action::Kill(g.entity(foe).unwrap().pos));
    }
    assert!(g.entity(foe).is_none());
    assert_eq!(g.stats.kills, 1);

    // Refusals.
    g.cpu = CPU_MAX;
    assert_eq!(
        g.check(Syscall::Kill, Some(g.player_pos())),
        Err(Errno::Einval)
    );
    assert_eq!(g.check(Syscall::Kill, None), Err(Errno::Einval));
    let me = g.player_pos();
    if let Some(far) = open_cells(&g)
        .into_iter()
        .find(|c| c.cheb(me) > Syscall::Kill.range())
    {
        spawn_at(&mut g, Kind::Orphan, far);
        assert_eq!(
            g.check(Syscall::Kill, Some(far)),
            Err(Errno::Esrch),
            "out of range"
        );
    }
    let hidden = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.passable(*p) && !g.map.is_visible(*p) && g.entity_at(*p).is_none())
        .unwrap();
    spawn_at(&mut g, Kind::Orphan, hidden);
    assert_eq!(
        g.check(Syscall::Kill, Some(hidden)),
        Err(Errno::Esrch),
        "out of sight"
    );
}

#[test]
fn mmap_turns_void_and_wall_into_floor() {
    let mut g = calm_game(7);
    let me = g.player_pos();
    let targets = g.targets(Syscall::Mmap);
    let wall = *targets
        .iter()
        .find(|p| g.map.tiles[**p] == Tile::Wall)
        .expect("a wall in reach");
    assert!(wall.cheb(me) <= Syscall::Mmap.range());

    assert_eq!(g.check(Syscall::Mmap, Some(wall)), Ok(MMAP_WALL_COST));
    let ev = g.step(Action::Mmap(wall));
    assert!(matches!(ev[0], Event::Mapped { pos, was_wall: true, .. } if pos == wall));
    assert_eq!(g.map.tiles[wall], Tile::Floor);
    assert!(g.map.is_seen(wall));
    assert_eq!(g.cpu, CPU_MAX - MMAP_WALL_COST);

    // Void is cheaper to map than unmapped address space.
    let floor = open_cells(&g)
        .into_iter()
        .find(|p| p.cheb(me) == 2)
        .unwrap();
    g.map.tiles[floor] = Tile::Void;
    assert_eq!(
        g.check(Syscall::Mmap, Some(floor)),
        Ok(Syscall::Mmap.cost())
    );
    let ev = g.step(Action::Mmap(floor));
    assert!(matches!(
        ev[0],
        Event::Mapped {
            was_wall: false,
            ..
        }
    ));
    assert_eq!(g.map.tiles[floor], Tile::Floor);

    // Refusals: existing floor, out of reach, the map border, no quantum.
    g.cpu = CPU_MAX;
    assert_eq!(g.check(Syscall::Mmap, Some(floor)), Err(Errno::Einval));
    assert_eq!(
        g.check(Syscall::Mmap, Some(Pos::new(me.x + 3, me.y))),
        Err(Errno::Einval)
    );
    assert_eq!(
        g.check(Syscall::Mmap, Some(Pos::new(0, me.y))),
        Err(Errno::Einval)
    );
    assert_eq!(g.check(Syscall::Mmap, Some(g.map.exit)), Err(Errno::Einval));
    if let Some(another) = g.targets(Syscall::Mmap).first().copied() {
        g.cpu = 0;
        assert_eq!(g.check(Syscall::Mmap, Some(another)), Err(Errno::Eagain));
        assert!(
            g.targets(Syscall::Mmap).contains(&another),
            "still offered as a target"
        );
    }
    check_invariants(&g);
}

#[test]
fn the_border_can_never_be_mapped_away() {
    let mut g = calm_game(7);
    let (w, h) = (g.map.w(), g.map.h());
    // Teleport the player next to each edge in turn and try to dig out.
    for p in g.map.tiles.positions().collect::<Vec<_>>() {
        if !g.map.passable(p) || g.entity_at(p).is_some() {
            continue;
        }
        let pid = g.player;
        g.entity_mut(pid).unwrap().pos = p;
        for t in g.targets(Syscall::Mmap) {
            assert!(
                t.x > 0 && t.y > 0 && t.x < w - 1 && t.y < h - 1,
                "{t:?} is on the border"
            );
        }
    }
}

#[test]
fn bridging_reclaimed_ground_keeps_the_exit_reachable() {
    // With the way cut by void, the sensible bot maps its way across.
    let mut g = sturdy_game(9);
    g.entities.retain(|e| e.is_player());
    g.pickups.clear();
    // Evict every floor cell that is not in view right now.
    for p in g.map.tiles.positions().collect::<Vec<_>>() {
        if g.map.tiles[p] == Tile::Floor && !g.map.is_visible(p) {
            g.map.tiles[p] = Tile::Void;
        }
    }
    let flow = path::flow_map(g.map.w(), g.map.h(), &[g.map.exit], |p| g.map.passable(p));
    assert_eq!(
        flow[g.player_pos()],
        UNREACHABLE,
        "the exit should be cut off"
    );

    let mut mapped = 0;
    for _ in 0..3000 {
        if g.depth > 1 {
            break;
        }
        let a = sensible_action(&g);
        mapped += usize::from(matches!(a, Action::Mmap(_)));
        g.step(a);
        check_invariants(&g);
    }
    assert_eq!(g.depth, 2, "never reached the exit");
    assert!(mapped > 5, "only {mapped} cells mapped");
}
