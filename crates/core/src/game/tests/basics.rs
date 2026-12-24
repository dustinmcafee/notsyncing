use super::*;

#[test]
fn new_game_is_sane() {
    let g = Game::new(1, Class::Sh);
    check_invariants(&g);
    assert_eq!(g.player_pos(), g.map.entry);
    assert_eq!((g.depth, g.region), (1, Region::Heap));
    assert_eq!(g.entities.len(), 1 + Region::Heap.spawn_budget());
    assert!(g.entities.iter().all(|e| e.is_player() || !e.awake));
    assert_eq!(g.cpu, CPU_MAX);
    assert_eq!(g.learned, Class::Sh.spec().kit);
    assert_eq!(g.fds, [None; FD_SLOTS]);
    let start = Region::Heap.start_pressure();
    assert!(
        (start - 4..=start).contains(&g.pressure()),
        "{}",
        g.pressure()
    );
    assert!(g.oom_killer().is_none());
    assert_eq!(g.met.iter().copied().collect::<Vec<_>>(), [Kind::Player]);
}

#[test]
fn same_seed_class_and_actions_give_the_same_game() {
    let run = |seed: u64, class: Class| {
        let mut g = Game::new(seed, class);
        learn_all(&mut g);
        let mut inputs = Rng::new(99);
        let mut events = Vec::new();
        for _ in 0..900 {
            let a = random_action(&g, &mut inputs);
            events.extend(g.step(a));
        }
        (g.state_hash(), events, g)
    };
    let (h1, e1, g1) = run(5, Class::Sh);
    let (h2, e2, g2) = run(5, Class::Sh);
    assert_eq!(h1, h2);
    assert_eq!(e1, e2);
    assert_eq!(g1, g2);
    assert_ne!(h1, run(6, Class::Sh).0);
    assert_ne!(h1, run(5, Class::Rust).0);
    // The script should have exercised more than walking.
    assert!(any(&e1, |e| matches!(e, Event::Errno { .. })));
    assert!(any(&e1, |e| matches!(
        e,
        Event::Forked { .. } | Event::Madvised { .. } | Event::Boosted { .. }
    )));
}

#[test]
fn impossible_actions_cost_no_time() {
    // Use the first seed whose entry cell touches a wall.
    let (mut g, dir) = (0..200u64)
        .find_map(|seed| {
            let g = Game::new(seed, Class::Sh);
            let me = g.player_pos();
            let dir = Dir::ALL
                .into_iter()
                .find(|d| g.map.tiles[me.step(*d)] == Tile::Wall)?;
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
        g.step(sys_at(Syscall::Kill, empty)),
        errno("kill", Errno::Esrch)
    );
    assert_eq!(g.step(sys(Syscall::Pipe)), errno("pipe", Errno::Enosys));
    assert_eq!(g.step(Action::UseFd(0, None)), errno("read", Errno::Ebadf));
    assert_eq!(g.step(Action::UseFd(9, None)), errno("read", Errno::Ebadf));
    assert_eq!(g.state_hash(), before);
    assert_eq!((g.tick, g.stats.turns), (0, 0));
}

#[test]
fn waiting_advances_one_tick_and_refills_cpu() {
    let mut g = bare_game(4);
    g.cpu = 3;
    for expected in 1..=12u32 {
        g.step(Action::Wait);
        assert_eq!((g.tick, g.stats.turns), (expected, expected));
        assert_eq!(g.cpu, 3 + (expected / CPU_REGEN_PERIOD) as i32);
    }
    wait(&mut g, 60);
    assert_eq!(g.cpu, CPU_MAX);
}

#[test]
fn fuzz_random_play_keeps_invariants_in_every_region() {
    for seed in 0..48u64 {
        let class = Class::ALL[(seed % 6) as usize];
        let mut g = Game::new(seed, class);
        learn_all(&mut g);
        // Start half of the runs somewhere deeper, so every region is covered.
        let depth = 1 + (seed % u64::from(FINAL_DEPTH)) as u32;
        if depth > 1 {
            g.enter_depth(depth);
        }
        check_invariants(&g);
        let mut inputs = Rng::new(seed ^ 0xABCD);
        for _ in 0..700 {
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
    for seed in 0..60u64 {
        let mut g = Game::new(seed, Class::Sh);
        for _ in 0..12_000 {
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
fn killing_a_hostile_frees_pages_where_it_stood() {
    let mut g = sturdy_game(2);
    for _ in 0..6000 {
        let a = sensible_action(&g);
        let ev = g.step(a);
        if let Some(Event::Died {
            pos, freed, pid, ..
        }) = find(&ev, |e| matches!(e, Event::Died { .. }))
        {
            let near = |p: &Pickup| {
                p.pos.cheb(*pos) <= 1 && matches!(p.loot, Loot::Pages(n) if n >= *freed)
            };
            assert!(g.pickups.iter().any(near), "pages dropped at the corpse");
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
fn free_pages_heal_then_grow_the_address_space() {
    let mut g = bare_game(1);
    let pid = g.player;
    let here = g.player_pos();
    let mut ev = Vec::new();

    g.entity_mut(pid).unwrap().rss = 20;
    g.pickups.push(Pickup {
        pos: here,
        loot: Loot::Pages(10),
    });
    g.collect(here, &mut ev);
    assert_eq!((g.player().rss, g.player().rss_max), (30, 48));

    // 26 pages into an 18-page hole: full heal, and a quarter of the 8
    // surplus pages becomes new capacity.
    g.pickups.push(Pickup {
        pos: here,
        loot: Loot::Pages(26),
    });
    g.collect(here, &mut ev);
    assert_eq!((g.player().rss, g.player().rss_max), (50, 50));
    assert_eq!(g.stats.pages_mapped, 36);
    assert!(g.pickup_at(here).is_none());
    assert_eq!(ev.len(), 2);
}

#[test]
fn dropped_loot_piles_or_spills_onto_a_neighbour() {
    let mut g = bare_game(1);
    let spot = cell_at_distance(&g, 2);
    g.drop_loot(spot, Loot::Pages(3));
    g.drop_loot(spot, Loot::Pages(4));
    assert_eq!(g.pickup_at(spot).unwrap().loot, Loot::Pages(7));
    // Something that is not pages cannot share the cell.
    g.drop_loot(spot, Loot::Perk(Perk::Libfast));
    assert_eq!(g.pickups.len(), 2);
    let perk = g
        .pickups
        .iter()
        .find(|p| matches!(p.loot, Loot::Perk(_)))
        .unwrap();
    assert_eq!(perk.pos.cheb(spot), 1);
    check_invariants(&g);
}

#[test]
fn the_player_remembers_every_kind_it_has_seen() {
    let mut g = bare_game(1);
    let spot = cell_at_distance(&g, 3);
    spawn_at(&mut g, Kind::Leak, spot);
    g.step(Action::Wait);
    assert!(g.met.contains(&Kind::Leak));
    assert!(!g.met.contains(&Kind::Orphan));
}
