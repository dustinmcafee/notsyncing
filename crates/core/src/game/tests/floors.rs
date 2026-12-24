use super::*;

#[test]
fn every_depth_can_be_entered_and_is_set_up_properly() {
    for seed in [1u64, 2, 3] {
        let mut g = Game::new(seed, Class::Sh);
        for depth in 1..=FINAL_DEPTH {
            if depth > 1 {
                g.enter_depth(depth);
            }
            check_invariants(&g);
            let region = Region::for_depth(depth);
            assert_eq!((g.depth, g.region), (depth, region));
            assert_eq!(g.player_pos(), g.map.entry);
            assert!(
                g.entities.iter().all(|e| e.is_player() || !e.awake),
                "{region:?}"
            );
            assert_eq!(g.boss().map(|b| b.kind), region.boss());
            assert_eq!(g.map.gate_shut(), region.boss().is_some());
            let start = region.start_pressure();
            assert!(
                (start - 4..=start).contains(&g.pressure()),
                "{region:?}: {}",
                g.pressure()
            );

            // Nothing hostile starts within sight of the way in.
            assert!(
                !g.hostile_visible() || region.boss().is_some(),
                "{region:?}"
            );
            let man_pages = g
                .pickups
                .iter()
                .filter(|p| matches!(p.loot, Loot::ManPage(_)))
                .count();
            assert_eq!(man_pages, usize::from(region.has_man_page()), "{region:?}");
            let perks = g
                .pickups
                .iter()
                .filter(|p| matches!(p.loot, Loot::Perk(_)))
                .count();
            assert_eq!(perks, usize::from(region.has_perk()), "{region:?}");
            let fds = g
                .pickups
                .iter()
                .filter(|p| matches!(p.loot, Loot::Fd(_)))
                .count();
            assert!((1..=2).contains(&fds), "{region:?}: {fds} fd items");
        }
    }
}

#[test]
fn a_run_teaches_seven_new_syscalls_and_hands_out_distinct_perks() {
    for class in Class::ALL {
        let mut g = Game::new(9, class);
        let mut taught = Vec::new();
        let mut perks = Vec::new();
        for depth in 1..=FINAL_DEPTH {
            if depth > 1 {
                g.enter_depth(depth);
            }
            for p in &g.pickups {
                match p.loot {
                    Loot::ManPage(s) => taught.push(s),
                    Loot::Perk(k) => perks.push(k),
                    _ => {}
                }
            }
        }
        // sh and friends have 8 unknown calls and 7 pages; classes that
        // cannot fork have fewer calls to learn, and get every one.
        let unknown = if class.can_fork() { 8 } else { 6 };
        assert_eq!(taught.len(), unknown.min(7), "{class:?}");
        for s in &taught {
            assert!(
                !class.spec().kit.contains(s),
                "{class:?} is taught {s:?}, which it knows"
            );
            assert!(class.can_fork() || !matches!(s, Syscall::Fork | Syscall::Wait));
        }
        let mut distinct = taught.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            taught.len(),
            "{class:?}: a man page repeats"
        );
        perks.sort();
        let before = perks.len();
        perks.dedup();
        assert_eq!((perks.len(), before), (3, 3), "{class:?}");
    }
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
    let hostiles = |g: &Game| -> Vec<(Kind, Pos)> {
        g.entities
            .iter()
            .filter(|e| e.is_hostile())
            .map(|e| (e.kind, e.home))
            .collect()
    };
    assert_eq!(hostiles(&a), hostiles(&b));
    assert!(!hostiles(&a).is_empty());
}

#[test]
fn a_sturdy_player_can_walk_the_whole_machine_and_win() {
    for seed in [8u64, 21] {
        let mut g = sturdy_game(seed);
        let mut regions = vec![g.region];
        let mut gates = 0;
        for _ in 0..60_000 {
            if g.is_over() {
                break;
            }
            let a = sensible_action(&g);
            let ev = g.step(a);
            gates += ev
                .iter()
                .filter(|e| matches!(e, Event::GateOpened { .. }))
                .count();
            if let Some(Event::Descended { region, .. }) =
                find(&ev, |e| matches!(e, Event::Descended { .. }))
            {
                regions.push(*region);
            }
            check_invariants(&g);
        }
        assert_eq!(
            g.state,
            RunState::Won,
            "seed {seed} stopped at depth {}",
            g.depth
        );
        assert_eq!(regions, Region::ALL);
        assert_eq!((gates, g.stats.bosses), (2, 2));
        assert!(g.stats.kills > 10);
    }
}

#[test]
fn walking_into_a_shut_gate_says_why() {
    let mut g = sturdy_game(3);
    g.enter_depth(Region::Gate.depth());
    assert!(g.map.gate_shut());
    // Stand next to the gate.
    let gate = g.map.exit;
    let beside = Dir::ALL
        .into_iter()
        .map(|d| gate.step(d))
        .find(|p| g.map.passable(*p))
        .unwrap();
    let pid = g.player;
    g.entities.retain(|e| e.is_player() || e.kind.is_boss());
    if g.entity_at(beside).is_some() {
        let boss = g.boss().unwrap().pid;
        g.entity_mut(boss).unwrap().pos = far_cell(&g);
    }
    g.entity_mut(pid).unwrap().pos = beside;
    let before = g.state_hash();
    let ev = g.step(Action::Move(beside.dir_to(gate).unwrap()));
    assert_eq!(
        ev,
        vec![Event::Denied {
            why: Denial::GateShut
        }]
    );
    assert_eq!(g.state_hash(), before);
    assert!(!g.on_exit());
}

#[test]
fn a_boss_floor_without_a_boss_has_an_open_gate() {
    let mut g = bare_game(3);
    g.enter_depth(Region::Gate.depth());
    assert!(g.boss().is_none());
    assert_eq!(g.map.tiles[g.map.exit], Tile::Exit);
    check_invariants(&g);
}

#[test]
fn jump_slots_carry_the_player_to_their_partner() {
    let mut g = (0..50u64)
        .map(|seed| {
            let mut g = bare_game(seed);
            g.enter_depth(Region::Libs.depth());
            g
        })
        .find(|g| !g.map.links.is_empty())
        .expect("some library floor has jump slots");
    let (a, b) = g.map.links[0];
    // Stand next to one end and step onto it.
    let beside = Dir::ALL
        .into_iter()
        .map(|d| a.step(d))
        .find(|p| g.map.tiles[*p] == Tile::Floor)
        .unwrap();
    let pid = g.player;
    g.entity_mut(pid).unwrap().pos = beside;
    g.pickups.push(Pickup {
        pos: b,
        loot: Loot::Pages(5),
    });
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 30;

    let ev = g.step(Action::Move(beside.dir_to(a).unwrap()));
    assert_eq!(g.player_pos(), b);
    assert!(any(&ev, |e| *e == Event::Jumped { from: a, to: b }));
    assert!(
        any(&ev, |e| matches!(e, Event::Picked { pages: 5, .. })),
        "loot at the far end is picked up"
    );
    assert_eq!(g.tick, 1, "the jump is part of the step");

    // Stepping off and back on goes the other way.
    let off = Dir::ALL
        .into_iter()
        .map(|d| b.step(d))
        .find(|p| g.map.tiles[*p] == Tile::Floor)
        .unwrap();
    g.step(Action::Move(b.dir_to(off).unwrap()));
    g.step(Action::Move(off.dir_to(b).unwrap()));
    assert_eq!(g.player_pos(), a);

    // A slot whose far end is occupied is just floor.
    spawn_at(&mut g, Kind::Spinlock, b);
    let off = Dir::ALL
        .into_iter()
        .map(|d| a.step(d))
        .find(|p| g.map.tiles[*p] == Tile::Floor)
        .unwrap();
    g.step(Action::Move(a.dir_to(off).unwrap()));
    g.step(Action::Move(off.dir_to(a).unwrap()));
    assert_eq!(g.player_pos(), a);
    check_invariants(&g);
}

#[test]
fn nothing_may_wait_in_interrupt_context() {
    let mut g = bare_game(3);
    g.enter_depth(Region::Irq.depth());
    let before = g.state_hash();
    assert_eq!(
        g.step(Action::Wait),
        vec![Event::Denied {
            why: Denial::Atomic
        }]
    );
    assert_eq!(g.state_hash(), before);
    // Anything else is fine.
    let dir = Dir::ALL
        .into_iter()
        .find(|d| g.map.passable(g.player_pos().step(*d)))
        .unwrap();
    g.step(Action::Move(dir));
    assert_eq!(g.tick, 1);
}

#[test]
fn interrupts_keep_arriving_in_interrupt_context() {
    let mut g = sturdy_game(3);
    g.enter_depth(Region::Irq.depth());
    g.entities.retain(|e| e.is_player());
    let mut raised = 0;
    for i in 0..(IRQ_STORM_PERIOD * 3) {
        let me = g.player_pos();
        let dirs: Vec<Dir> = Dir::ALL
            .into_iter()
            .filter(|d| g.map.passable(me.step(*d)))
            .collect();
        let ev = g.step(Action::Move(dirs[i as usize % dirs.len()]));
        for e in &ev {
            if let Event::IrqRaised { pid, pos } = e {
                raised += 1;
                assert!(
                    (5..=11).contains(&pos.cheb(g.player_pos())),
                    "raised {} away",
                    pos.cheb(g.player_pos())
                );
                assert!(
                    g.entity(*pid)
                        .is_none_or(|e| e.kind == Kind::Irq && e.awake)
                );
            }
        }
        check_invariants(&g);
    }
    assert!(
        (2..=4).contains(&raised),
        "{raised} interrupts in three periods"
    );

    // Elsewhere there is no storm.
    let mut heap = sturdy_game(3);
    heap.entities.retain(|e| e.is_player());
    let ev = wait(&mut heap, IRQ_STORM_PERIOD as usize * 3);
    assert!(!any(&ev, |e| matches!(e, Event::IrqRaised { .. })));
}

#[test]
fn kswapd_works_double_on_the_stack() {
    let reclaimed_in = |region: Region| {
        let mut g = lonely_game(4);
        if region.depth() > 1 {
            g.enter_depth(region.depth());
        }
        // Walk until there is plenty out of view, then force the pressure.
        for _ in 0..400 {
            let out_of_view = g
                .map
                .tiles
                .positions()
                .filter(|p| g.reclaimable(*p))
                .count();
            if out_of_view >= 40 {
                break;
            }
            let a = sensible_action(&g);
            g.step(a);
        }
        set_pressure(&mut g, 700);
        let before = g.stats.reclaimed;
        g.step(Action::Wait);
        g.stats.reclaimed - before
    };
    let rate = reclaim_rate(700) as u32;
    assert_eq!(reclaimed_in(Region::Heap), rate);
    assert_eq!(reclaimed_in(Region::Stack), 2 * rate);
}
