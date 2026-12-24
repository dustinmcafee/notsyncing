use super::*;

#[test]
fn a_call_must_be_learned_before_it_can_be_made() {
    let mut g = bare_game(6);
    assert!(!g.knows(Syscall::Nice));
    assert_eq!(g.check(Syscall::Nice, None), Err(Errno::Enosys));
    assert_eq!(g.step(sys(Syscall::Nice)), errno("nice", Errno::Enosys));

    // A man page teaches it; a second copy gives quantum back instead.
    let here = g.player_pos();
    let mut ev = Vec::new();
    g.pickups.push(Pickup {
        pos: here,
        loot: Loot::ManPage(Syscall::Nice),
    });
    g.collect(here, &mut ev);
    assert_eq!(ev, vec![Event::Learned { sys: Syscall::Nice }]);
    assert_eq!(g.learned.last(), Some(&Syscall::Nice));
    assert!(g.check(Syscall::Nice, None).is_ok());

    g.cpu = 3;
    g.pickups.push(Pickup {
        pos: here,
        loot: Loot::ManPage(Syscall::Nice),
    });
    ev.clear();
    g.collect(here, &mut ev);
    assert_eq!(
        ev,
        vec![Event::Refund {
            sys: Syscall::Nice,
            cpu: MAN_PAGE_REFUND
        }]
    );
    assert_eq!(g.cpu, 3 + MAN_PAGE_REFUND);
    assert_eq!(g.learned.iter().filter(|s| **s == Syscall::Nice).count(), 1);
    check_invariants(&g);
}

#[test]
fn fork_splits_memory_and_is_limited() {
    let mut g = bare_game(6);
    let me = g.player_pos();

    let ev = g.step(sys(Syscall::Fork));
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
    assert!(c.is_friend() && !c.is_hostile());
    assert_eq!(g.cpu, CPU_MAX - Syscall::Fork.cost());
    assert_eq!(g.stats.syscalls, 1);

    // Not enough quantum for a second one yet.
    g.cpu = Syscall::Fork.cost() - 1;
    assert_eq!(g.step(sys(Syscall::Fork)), errno("fork", Errno::Eagain));
    g.cpu = CPU_MAX;
    assert!(matches!(
        g.step(sys(Syscall::Fork))[0],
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
    let mut g = bare_game(6);
    let ev = g.step(sys(Syscall::Fork));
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
    let ev = wait(&mut g, 6);
    assert!(
        any(
            &ev,
            |e| matches!(e, Event::Hit { attacker, target, .. } if *attacker == child && *target == foe)
        ),
        "the child never attacked"
    );
}

#[test]
fn dead_forks_fill_the_process_table_until_reaped() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Wait);
    assert_eq!(g.step(sys(Syscall::Wait)), errno("wait", Errno::Echild));

    g.step(sys(Syscall::Fork));
    g.cpu = CPU_MAX;
    g.step(sys(Syscall::Fork));
    let kids: Vec<Pid> = g.children().map(|c| c.pid).collect();
    assert_eq!(g.player().rss, 27);

    // Both die. They stay in the table, so there is no room to fork again.
    let mut ev = Vec::new();
    for kid in &kids {
        g.apply(*kid, 999, 0, Kind::Leak, &mut ev);
    }
    assert_eq!(
        ev.iter()
            .filter(|e| matches!(e, Event::ChildDied { .. }))
            .count(),
        2
    );
    assert!(
        !any(&ev, |e| matches!(e, Event::Died { .. })),
        "a fork leaves no pages, only a zombie"
    );
    assert_eq!(g.dead_children, vec![12, 9]);
    assert_eq!(g.children().count(), 0);
    g.cpu = CPU_MAX;
    assert_eq!(g.check(Syscall::Fork, None), Err(Errno::Eagain));
    check_invariants(&g);

    // wait() reaps them all for half their memory each.
    let ev = g.step(sys(Syscall::Wait));
    assert_eq!(
        ev[0],
        Event::Waited {
            reaped: 2,
            regained: 6 + 4
        }
    );
    assert_eq!(g.player().rss, 37);
    assert!(g.dead_children.is_empty());
    assert!(g.check(Syscall::Fork, None).is_ok());
}

#[test]
fn kill_signals_a_visible_process_in_range() {
    let mut g = bare_game(7);
    let me = g.player_pos();
    let near = open_cells(&g)
        .into_iter()
        .find(|c| (3..=Syscall::Kill.range()).contains(&c.cheb(me)))
        .unwrap();
    let foe = spawn_at(&mut g, Kind::Leak, near);
    set_rss(&mut g, foe, 40);

    let ev = g.step(sys_at(Syscall::Kill, near));
    let Event::Signalled {
        target,
        dmg,
        sigkill,
        from,
        pos,
        ..
    } = ev[0]
    else {
        panic!("{ev:?}")
    };
    assert_eq!((target, sigkill, from, pos), (foe, false, me, near));
    assert!((KILL_DAMAGE.0..=KILL_DAMAGE.1).contains(&dmg));
    assert_eq!(g.cpu, CPU_MAX - Syscall::Kill.cost());

    // Enough signals finish it, and that counts as your kill.
    for _ in 0..10 {
        let Some(e) = g.entity(foe) else { break };
        let at = e.pos;
        g.cpu = CPU_MAX;
        g.step(sys_at(Syscall::Kill, at));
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
fn cap_kill_makes_three_signals_sigkill() {
    let mut g = bare_game(7);
    let near = cell_at_distance(&g, 3);
    let foe = spawn_at(&mut g, Kind::Leak, near);
    set_rss(&mut g, foe, 1000);
    let slot = give_fd(&mut g, FdItem::CapKill);
    assert_eq!(
        g.step(Action::UseFd(slot, None))[0],
        Event::CapArmed {
            charges: CAP_KILL_CHARGES
        }
    );
    assert_eq!(g.fds[usize::from(slot)], None);

    for left in (0..CAP_KILL_CHARGES).rev() {
        g.cpu = CPU_MAX;
        let at = g.entity(foe).unwrap().pos;
        let ev = g.step(sys_at(Syscall::Kill, at));
        let Event::Signalled { dmg, sigkill, .. } = ev[0] else {
            panic!("{ev:?}")
        };
        assert!(sigkill);
        assert!((KILL_DAMAGE.0 * SIGKILL_MULT..=KILL_DAMAGE.1 * SIGKILL_MULT).contains(&dmg));
        assert_eq!(g.sigkill, left);
    }
    g.cpu = CPU_MAX;
    let at = g.entity(foe).unwrap().pos;
    assert!(matches!(
        g.step(sys_at(Syscall::Kill, at))[0],
        Event::Signalled { sigkill: false, .. }
    ));
}

#[test]
fn mmap_turns_void_and_wall_into_floor() {
    let mut g = bare_game(7);
    let me = g.player_pos();
    let targets = g.targets(Syscall::Mmap);
    let wall = *targets
        .iter()
        .find(|p| g.map.tiles[**p] == Tile::Wall)
        .expect("a wall in reach");
    assert!(wall.cheb(me) <= Syscall::Mmap.range());

    assert_eq!(g.check(Syscall::Mmap, Some(wall)), Ok(MMAP_WALL_COST));
    let ev = g.step(sys_at(Syscall::Mmap, wall));
    assert!(matches!(ev[0], Event::Mapped { pos, was_wall: true, .. } if pos == wall));
    assert_eq!(g.map.tiles[wall], Tile::Floor);
    assert!(g.map.is_seen(wall));
    assert_eq!(g.cpu, CPU_MAX - MMAP_WALL_COST);

    // Void is cheaper to map than unmapped address space.
    let floor = cell_at_distance(&g, 2);
    g.map.tiles[floor] = Tile::Void;
    assert_eq!(
        g.check(Syscall::Mmap, Some(floor)),
        Ok(Syscall::Mmap.cost())
    );
    let ev = g.step(sys_at(Syscall::Mmap, floor));
    assert!(matches!(
        ev[0],
        Event::Mapped {
            was_wall: false,
            ..
        }
    ));
    assert_eq!(g.map.tiles[floor], Tile::Floor);

    // Refusals: existing floor, out of reach, the map border, the exit.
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
    assert_eq!(
        g.check(Syscall::Mmap, Some(Pos::new(-5, -5))),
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
    for region in Region::ALL {
        let mut g = bare_game(7);
        if region.depth() > 1 {
            g.enter_depth(region.depth());
        }
        let (w, h) = (g.map.w(), g.map.h());
        // Stand on every cell in turn and look at what could be dug.
        for p in g.map.tiles.positions().collect::<Vec<_>>() {
            if !g.map.passable(p) {
                continue;
            }
            let pid = g.player;
            g.entity_mut(pid).unwrap().pos = p;
            for t in g.targets(Syscall::Mmap) {
                assert!(
                    t.x > 0 && t.y > 0 && t.x < w - 1 && t.y < h - 1,
                    "{t:?} is on the border"
                );
                assert_ne!(
                    g.map.tiles[t],
                    Tile::Gate,
                    "a shut gate cannot be mapped open"
                );
            }
        }
    }
}

#[test]
fn bridging_reclaimed_ground_keeps_the_exit_reachable() {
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
        mapped += usize::from(matches!(a, Action::Sys(Syscall::Mmap, _)));
        g.step(a);
    }
    assert_eq!(g.depth, 2, "never reached the exit");
    assert!(mapped > 5, "only {mapped} cells mapped");
}

#[test]
fn nice_buys_turns_at_the_price_of_oom_score() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Nice);
    let score = g.oom_score(g.player()).unwrap();

    assert_eq!(
        g.step(sys(Syscall::Nice))[0],
        Event::Boosted { ticks: NICE_TICKS }
    );
    assert_eq!(g.player().nice, NICE_BOOST);
    assert_eq!(g.oom_score(g.player()).unwrap(), score + NICE_OOM_PENALTY);
    assert_eq!(g.cpu, CPU_MAX - Syscall::Nice.cost());

    // Boosted, the player takes more turns than there are ticks.
    let (turns, ticks) = (g.stats.turns, g.tick);
    while g.boost > 0 {
        g.step(Action::Wait);
    }
    let (turns, ticks) = (g.stats.turns - turns, g.tick - ticks);
    assert!(turns > ticks + 3, "{turns} turns in {ticks} ticks");
    assert_eq!(g.player().nice, 0, "it wears off");
    assert_eq!(g.oom_score(g.player()).unwrap(), score);
}

#[test]
fn mlock_pins_ground_against_kswapd() {
    let mut g = lonely_game(3);
    learn(&mut g, Syscall::Mlock);
    let would = g.mlock_cells();
    assert!(would.len() > 8);
    let me = g.player_pos();
    assert!(
        would
            .iter()
            .all(|c| c.cheb(me) <= MLOCK_RADIUS && g.map.tiles[*c] == Tile::Floor)
    );

    let ev = g.step(sys(Syscall::Mlock));
    let Event::Locked { ref cells } = ev[0] else {
        panic!("{ev:?}")
    };
    assert_eq!(*cells, would);
    assert!(would.iter().all(|c| g.map.is_locked(*c)));
    // Nothing new to pin from the same spot.
    assert_eq!(g.step(sys(Syscall::Mlock)), errno("mlock", Errno::Einval));

    // Walk away and let kswapd loose. The pinned cells survive.
    for _ in 0..40 {
        let a = sensible_action(&g);
        g.step(a);
    }
    set_pressure(&mut g, 880);
    assert!(
        would.iter().any(|c| !g.map.is_visible(*c)),
        "the pinned area should be out of view"
    );
    assert!(would.iter().all(|c| !g.reclaimable(*c)));
    for _ in 0..12 {
        let a = sensible_action(&g);
        if g.is_over() || g.depth > 1 {
            break;
        }
        g.step(a);
    }
    assert!(g.stats.reclaimed > 10);
    assert!(would.iter().all(|c| g.map.tiles[*c] == Tile::Floor));
    check_invariants(&g);
}

#[test]
fn pipe_jumps_to_any_empty_cell_in_view() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Pipe);
    let me = g.player_pos();
    let far = open_cells(&g)
        .into_iter()
        .filter(|c| c.cheb(me) <= Syscall::Pipe.range())
        .max_by_key(|c| c.cheb(me))
        .unwrap();
    assert!(far.cheb(me) >= 4);
    g.pickups.push(Pickup {
        pos: far,
        loot: Loot::Fd(FdItem::DevZero),
    });

    let ev = g.step(sys_at(Syscall::Pipe, far));
    assert_eq!(ev[0], Event::Piped { from: me, to: far });
    assert_eq!(g.player_pos(), far);
    assert_eq!(
        g.fds[0],
        Some(FdItem::DevZero),
        "it picks up what it lands on"
    );
    assert_eq!(g.tick, 1);

    // Refusals: yourself, a wall, an occupied cell, somewhere unseen.
    g.cpu = CPU_MAX;
    let me = g.player_pos();
    assert_eq!(g.check(Syscall::Pipe, Some(me)), Err(Errno::Einval));
    let wall = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.tiles[*p] == Tile::Wall && p.cheb(me) <= 3)
        .unwrap();
    assert_eq!(g.check(Syscall::Pipe, Some(wall)), Err(Errno::Einval));
    let spot = cell_at_distance(&g, 2);
    spawn_at(&mut g, Kind::Leak, spot);
    assert_eq!(g.check(Syscall::Pipe, Some(spot)), Err(Errno::Einval));
    assert!(!g.targets(Syscall::Pipe).contains(&spot));
    assert!(
        g.targets(Syscall::Pipe)
            .iter()
            .all(|t| g.map.is_visible(*t))
    );
}

#[test]
fn sigaction_catches_hits_until_the_handlers_run_out() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Sigaction);
    assert_eq!(
        g.step(sys(Syscall::Sigaction))[0],
        Event::Handler {
            handlers: HANDLERS_PER_CALL
        }
    );
    g.cpu = CPU_MAX;
    assert_eq!(
        g.step(sys(Syscall::Sigaction))[0],
        Event::Handler {
            handlers: HANDLERS_MAX
        }
    );
    g.cpu = CPU_MAX;
    assert_eq!(
        g.step(sys(Syscall::Sigaction)),
        errno("sigaction", Errno::Einval)
    );

    let spot = cell_at_distance(&g, 1);
    let foe = spawn_at(&mut g, Kind::WildPointer, spot);
    let rss = g.player().rss;
    let mut ev = Vec::new();
    for left in (0..HANDLERS_MAX).rev() {
        g.attack(foe, g.player, &mut ev);
        assert_eq!(ev.last(), Some(&Event::Caught { left }));
        assert_eq!(g.player().rss, rss);
    }
    g.attack(foe, g.player, &mut ev);
    assert!(matches!(ev.last(), Some(Event::Hit { .. })));
    assert!(g.player().rss < rss);
    assert_eq!(g.stats.damage_taken, rss - g.player().rss);
}

#[test]
fn ptrace_turns_a_hostile_for_a_while() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Ptrace);
    let a = cell_at_distance(&g, 3);
    let puppet = spawn_at(&mut g, Kind::WildPointer, a);
    // Sturdy enough to survive what it is about to pick a fight with.
    set_rss(&mut g, puppet, 500);
    let b = open_cells(&g).into_iter().find(|p| p.cheb(a) == 1).unwrap();
    let victim = spawn_at(&mut g, Kind::Mutex, b);
    set_rss(&mut g, victim, 500);

    let ev = g.step(sys_at(Syscall::Ptrace, a));
    assert!(matches!(ev[0], Event::Traced { pid, kind: Kind::WildPointer, .. } if pid == puppet));
    let p = g.entity(puppet).unwrap();
    assert!(p.is_friend() && !p.is_hostile());
    assert!(any(
        &ev,
        |e| matches!(e, Event::Hit { attacker, target, .. } if *attacker == puppet && *target == victim)
    ));
    // Already yours.
    g.cpu = CPU_MAX;
    let at = g.entity(puppet).unwrap().pos;
    assert_eq!(g.check(Syscall::Ptrace, Some(at)), Err(Errno::Einval));

    // It never touches the player while traced, and comes back hostile.
    let ev = wait(&mut g, PUPPET_TURNS as usize + 2);
    assert!(any(
        &ev,
        |e| matches!(e, Event::Untraced { pid, .. } if *pid == puppet)
    ));
    assert!(g.entity(puppet).unwrap().is_hostile());
    let hits_on_me_before_release = ev
        .iter()
        .take_while(|e| !matches!(e, Event::Untraced { .. }))
        .filter(|e| matches!(e, Event::Hit { attacker, target_kind: Kind::Player, .. } if *attacker == puppet))
        .count();
    assert_eq!(hits_on_me_before_release, 0);

    // Bosses and the dead cannot be traced.
    g.entities.retain(|e| e.is_player());
    g.cpu = CPU_MAX;
    let spot = cell_at_distance(&g, 2);
    spawn_at(&mut g, Kind::Scheduler, spot);
    assert_eq!(g.check(Syscall::Ptrace, Some(spot)), Err(Errno::Eperm));
}

#[test]
fn dup2_swaps_places_with_anything_in_view() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Dup2);
    let me = g.player_pos();
    let spot = cell_at_distance(&g, 4);
    let foe = spawn_at(&mut g, Kind::Leak, spot);
    g.entity_mut(foe).unwrap().awake = false;

    let ev = g.step(sys_at(Syscall::Dup2, spot));
    assert_eq!(
        ev[0],
        Event::Swapped {
            pid: foe,
            kind: Kind::Leak,
            a: me,
            b: spot
        }
    );
    assert_eq!(g.player_pos(), spot);
    assert_eq!(g.entity(foe).unwrap().pos, me);
    assert_eq!(g.cpu, CPU_MAX - Syscall::Dup2.cost());
    assert_eq!(
        g.check(Syscall::Dup2, Some(g.player_pos())),
        Err(Errno::Einval)
    );
    assert_eq!(
        g.check(Syscall::Dup2, Some(cell_at_distance(&g, 2))),
        Err(Errno::Esrch)
    );
    check_invariants(&g);
}

#[test]
fn exec_resets_memory_and_orphans_your_forks() {
    let mut g = bare_game(6);
    learn(&mut g, Syscall::Exec);
    g.step(sys(Syscall::Fork));
    let child = g.children().next().unwrap().pid;
    let pid = g.player;
    set_rss(&mut g, pid, 90);
    g.boost = 5;
    g.slow = 5;
    g.handlers = 2;
    g.swapped = 7;
    g.dead_children.push(8);
    g.cpu = CPU_MAX;

    let ev = g.step(sys(Syscall::Exec));
    assert_eq!(
        ev[0],
        Event::Execed {
            rss: 48,
            orphaned: 2
        }
    );
    // The orphaned fork is right there and may already have hit back.
    let hit: i32 = ev
        .iter()
        .filter_map(|e| {
            if let Event::Hit {
                target_kind: Kind::Player,
                dmg,
                ..
            } = e
            {
                Some(*dmg)
            } else {
                None
            }
        })
        .sum();
    assert_eq!(
        (g.player().rss, g.player().rss_max),
        (48 - hit, 48),
        "back to base from above"
    );
    assert_eq!((g.boost, g.slow, g.handlers, g.swapped), (0, 0, 0, 0));
    assert!(g.dead_children.is_empty());
    assert_eq!(g.player().nice, 0);
    let orphan = g.entity(child).unwrap();
    assert_eq!(
        (orphan.kind, orphan.ppid, orphan.awake),
        (Kind::Orphan, 0, true)
    );
    assert!(orphan.is_hostile());
    assert_eq!(g.cpu, CPU_MAX - Syscall::Exec.cost());

    // Once per floor.
    g.entities.retain(|e| e.is_player());
    g.cpu = CPU_MAX;
    assert_eq!(g.step(sys(Syscall::Exec)), errno("exec", Errno::Etxtbsy));

    // On the next floor it works again, heals from below as well, and
    // closes every file descriptor.
    g.enter_depth(2);
    g.entities.retain(|e| e.is_player());
    g.entity_mut(pid).unwrap().rss = 5;
    give_fd(&mut g, FdItem::DevNull);
    give_fd(&mut g, FdItem::CoreDump);
    g.cpu = CPU_MAX;
    g.step(sys(Syscall::Exec));
    assert_eq!(g.player().rss, 48);
    assert_eq!(g.fds, [None; FD_SLOTS]);
    check_invariants(&g);
}

#[test]
fn targets_are_only_offered_where_the_call_would_work() {
    let mut g = Game::new(12, Class::Sh);
    learn_all(&mut g);
    for _ in 0..60 {
        for sys in Syscall::ALL {
            let targets = g.targets(sys);
            assert_eq!(
                targets.is_empty() && sys.targeted(),
                targets.is_empty() && sys.targeted()
            );
            if !sys.targeted() {
                assert!(targets.is_empty());
            }
            let me = g.player_pos();
            let mut last = 0;
            for t in &targets {
                assert!(me.cheb(*t) <= sys.range());
                assert!(me.dist2(*t) >= last, "targets are nearest first");
                last = me.dist2(*t);
                assert!(matches!(g.check(sys, Some(*t)), Ok(_) | Err(Errno::Eagain)));
            }
        }
        if g.is_over() {
            break;
        }
        let a = sensible_action(&g);
        g.step(a);
    }
}

#[test]
fn mmap_bridges_reclaimed_ground_a_run_at_a_time() {
    let mut g = bare_game(3);
    learn(&mut g, Syscall::Mmap);
    let me = g.player_pos();
    // A direction with a long straight stretch of floor to take away.
    let dir = Dir::ALL
        .into_iter()
        .find(|d| {
            (1..=6).all(|i| {
                let mut p = me;
                for _ in 0..i {
                    p = p.step(*d);
                }
                g.map.tiles[p] == Tile::Floor && g.map.interior(p)
            })
        })
        .expect("room to run");
    let cells: Vec<Pos> = (1..=6)
        .scan(me, |p, _| {
            *p = p.step(dir);
            Some(*p)
        })
        .collect();
    for &c in &cells {
        g.map.tiles[c] = Tile::Void;
    }

    // One call, one price, four cells in a line.
    assert_eq!(MMAP_RUN, 4);
    let kmem = g.kmem_q;
    assert_eq!(
        g.check(Syscall::Mmap, Some(cells[0])),
        Ok(Syscall::Mmap.cost())
    );
    let ev = g.step(sys_at(Syscall::Mmap, cells[0]));
    assert!(
        matches!(ev[0], Event::Mapped { pos, was_wall: false, pages: 4, .. } if pos == cells[0])
    );
    let also: Vec<Pos> = ev
        .iter()
        .filter_map(|e| {
            if let Event::MappedAlso { pos } = e {
                Some(*pos)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(also, cells[1..4]);
    for &c in &cells[..4] {
        assert_eq!(g.map.tiles[c], Tile::Floor);
        assert!(g.map.is_seen(c));
    }
    assert_eq!(g.map.tiles[cells[4]], Tile::Void, "and no further");
    assert_eq!(g.cpu, CPU_MAX - Syscall::Mmap.cost());
    // Every page mapped is memory in use.
    assert_eq!(g.kmem_q, kmem + 4);
    assert_eq!(
        ev[0].describe(Class::Sh).unwrap().1,
        format!("mmap: mapped 4 pages at {:#010x}", g.addr(cells[0]))
    );

    // The run stops at whatever is not void: here, somebody standing on it.
    for &c in &cells {
        g.map.tiles[c] = Tile::Void;
    }
    let blocker = spawn_at(&mut g, Kind::Mutex, cells[2]);
    g.entity_mut(blocker).unwrap().awake = false;
    g.cpu = CPU_MAX;
    let ev = g.step(sys_at(Syscall::Mmap, cells[0]));
    assert!(matches!(ev[0], Event::Mapped { pages: 2, .. }));
    assert_eq!(g.map.tiles[cells[3]], Tile::Void);

    // Off the eight straight lines from the player there is no line to
    // carry on along: a knight's move away is a single page.
    let mut g = bare_game(3);
    learn(&mut g, Syscall::Mmap);
    let me = g.player_pos();
    let (off, beyond) = [
        (2, 1),
        (1, 2),
        (-2, 1),
        (-1, 2),
        (2, -1),
        (1, -2),
        (-2, -1),
        (-1, -2),
    ]
    .into_iter()
    .map(|(dx, dy): (i32, i32)| {
        (
            Pos::new(me.x + dx, me.y + dy),
            Pos::new(me.x + dx + dx.signum(), me.y + dy + dy.signum()),
        )
    })
    .find(|(a, b)| {
        g.map.interior(*a)
            && g.map.interior(*b)
            && g.map.tiles[*a] == Tile::Floor
            && g.map.tiles[*b] == Tile::Floor
    })
    .expect("room off the straight lines");
    g.map.tiles[off] = Tile::Void;
    g.map.tiles[beyond] = Tile::Void;
    let ev = g.step(sys_at(Syscall::Mmap, off));
    assert!(matches!(ev[0], Event::Mapped { pages: 1, .. }), "{ev:?}");
    assert_eq!(g.map.tiles[off], Tile::Floor);
    assert_eq!(g.map.tiles[beyond], Tile::Void);

    // A wall is always a single page.
    let mut g = bare_game(3);
    learn(&mut g, Syscall::Mmap);
    let wall = g
        .targets(Syscall::Mmap)
        .into_iter()
        .find(|p| g.map.tiles[*p] == Tile::Wall)
        .expect("a wall in reach");
    let ev = g.step(sys_at(Syscall::Mmap, wall));
    assert!(matches!(
        ev[0],
        Event::Mapped {
            was_wall: true,
            pages: 1,
            ..
        }
    ));
    assert!(!any(&ev, |e| matches!(e, Event::MappedAlso { .. })));
}
