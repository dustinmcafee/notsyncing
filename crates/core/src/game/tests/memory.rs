use super::*;

#[test]
fn pressure_counts_processes_and_creeps_up() {
    let mut g = lonely_game(3);
    let p0 = g.pressure();
    wait(&mut g, 40);
    let leaked_mb = 40 * Region::Heap.kernel_leak_rate() / 4;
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
    set_rss(&mut g, pid, 51);
    assert_eq!(g.mem_used(), used + 51);
    assert_eq!(g.pressure(), (used + 51) * 1000 / FLOOR_RAM);
    g.entities.retain(|e| e.pid != pid);
    assert_eq!((g.mem_used(), g.pressure()), (used, before));

    // With the rule off there is no pressure at all.
    let mut calm = bare_game(3);
    wait(&mut calm, 200);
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

/// Walks until at least `n` cells are out of view and reclaimable.
fn walk_until_reclaimable(g: &mut Game, n: usize) -> Vec<Pos> {
    let eligible = |g: &Game| -> Vec<Pos> {
        g.map
            .tiles
            .positions()
            .filter(|p| g.reclaimable(*p))
            .collect()
    };
    for _ in 0..600 {
        if eligible(g).len() >= n {
            break;
        }
        let a = sensible_action(g);
        g.step(a);
    }
    let cells = eligible(g);
    assert!(cells.len() >= n, "only {} cells out of view", cells.len());
    cells
}

#[test]
fn kswapd_reclaims_least_recently_seen_cells_first() {
    let mut g = lonely_game(3);
    let before = walk_until_reclaimable(&mut g, 40);

    set_pressure(&mut g, 700);
    let rate = reclaim_rate(g.pressure());
    assert_eq!(rate, 2);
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
    // Reclaim gave back at least what the kernel leaked this tick.
    assert!(g.pressure() <= pressure_before);
    assert!(any(&ev, |e| matches!(e, Event::Pressure { stage: 1, .. })));
}

#[test]
fn kswapd_cannot_touch_what_is_in_view_or_unexplored() {
    let mut g = lonely_game(3);
    // At the start everything the player has seen is still in view.
    set_pressure(&mut g, 850);
    let tiles_before = g.map.tiles.clone();
    for _ in 0..5 {
        let ev = g.step(Action::Wait);
        assert!(!any(&ev, |e| matches!(e, Event::Reclaimed { .. })));
    }
    assert_eq!(g.map.tiles, tiles_before);
    assert_eq!(g.stats.reclaimed, 0);
}

#[test]
fn reclaimed_ground_takes_its_loot_with_it() {
    let mut g = lonely_game(3);
    let cells = walk_until_reclaimable(&mut g, 10);
    g.pickups.clear();
    for p in cells {
        g.pickups.push(Pickup {
            pos: p,
            loot: Loot::Pages(5),
        });
    }
    let piles = g.pickups.len();
    set_pressure(&mut g, 700);
    g.step(Action::Wait);
    assert_eq!(g.pickups.len(), piles - reclaim_rate(700));
    check_invariants(&g);
}

#[test]
fn reclaiming_a_cell_gives_a_quarter_megabyte_back() {
    let mut g = lonely_game(3);
    walk_until_reclaimable(&mut g, 40);
    set_pressure(&mut g, 700);
    let (kmem, left) = (g.kmem_q, g.reclaim_left);
    let leak = g.leak_rate();
    g.step(Action::Wait);
    let taken = reclaim_rate(700) as i32;
    assert_eq!(g.reclaim_left, left - taken);
    assert_eq!(g.kmem_q, kmem + leak - taken);
}

#[test]
fn oom_target_is_the_biggest_process_and_ties_go_to_the_newest() {
    let mut g = lonely_game(5);
    assert_eq!(g.oom_target().unwrap().pid, g.player);

    let cell = open_cells(&g)[4];
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    set_rss(&mut g, leak, 50);
    assert_eq!(
        g.oom_target().unwrap().pid,
        leak,
        "50M beats the player's 48M"
    );

    let pid = g.player;
    set_rss(&mut g, pid, 50);
    assert_eq!(
        g.oom_target().unwrap().pid,
        leak,
        "a tie goes to the newer process"
    );
    set_rss(&mut g, pid, 60);
    assert_eq!(g.oom_target().unwrap().pid, pid);

    // Bosses and zombies are never candidates, however big.
    let cell = open_cells(&g)[6];
    let boss = spawn_at(&mut g, Kind::Scheduler, cell);
    assert_eq!(g.oom_score(g.entity(boss).unwrap()), None);
    assert_eq!(g.oom_target().unwrap().pid, pid);
}

#[test]
fn oom_killer_takes_the_fattest_process_then_leaves() {
    let mut g = lonely_game(5);
    let cell = far_cell(&g);
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    set_rss(&mut g, leak, 60);
    g.entity_mut(leak).unwrap().awake = false;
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
    assert!(any(&ev, |e| matches!(e, Event::Pressure { stage: 2, .. })));

    let killed = wait_for(&mut g, 60, |e| matches!(e, Event::OomKill { .. }));
    let Event::OomKill { pid, kind, rss, .. } = killed else {
        unreachable!()
    };
    assert_eq!((pid, kind), (leak, Kind::Leak));
    assert!(rss >= 60, "a sleeping leak still grows: {rss}");
    assert!(g.entity(leak).is_none());
    assert_eq!(g.stats.oom_kills, 1);
    assert_eq!(g.stats.kills, 0, "the kernel's kills are not yours");
    assert!(g.pickups.is_empty(), "an OOM kill drops nothing");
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
    // Neither a handler nor a core dump helps against SIGKILL.
    g.handlers = HANDLERS_MAX;
    give_fd(&mut g, FdItem::CoreDump);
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
        died.describe(Class::Sh).unwrap().1,
        "Out of memory: Killed process 4242 (sh)"
    );
    assert!(
        g.player().rss > 0,
        "it does not wear you down; it just kills you"
    );
    assert_eq!(g.handlers, HANDLERS_MAX);
    assert_eq!(g.fds[0], Some(FdItem::CoreDump));
}

#[test]
fn madvise_can_hand_the_oom_killer_someone_else() {
    let mut g = lonely_game(5);
    let cell = far_cell(&g);
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    set_rss(&mut g, leak, 44);
    g.entity_mut(leak).unwrap().awake = false;
    assert_eq!(g.oom_target().unwrap().pid, g.player, "48M against 44M");

    let ev = g.step(sys(Syscall::Madvise));
    assert_eq!(
        ev[0],
        Event::Madvised {
            dropped: 12,
            rss: 36
        }
    );
    assert_eq!(
        (g.player().rss, g.player().rss_max),
        (36, 48),
        "capacity is kept"
    );
    assert_eq!(g.oom_target().unwrap().pid, leak);

    // And with too little left there is nothing to give back.
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = MADVISE_MIN_RSS - 1;
    assert_eq!(
        g.step(sys(Syscall::Madvise)),
        errno("madvise", Errno::Enomem)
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
    let mut g = bare_game(5);
    learn_all(&mut g);
    let me = g.player_pos();
    let next_to_me = cell_at_distance(&g, 1);
    spawn_at(&mut g, Kind::OomKiller, next_to_me);
    let slot = give_fd(&mut g, FdItem::DevNull);
    let before = g.state_hash();

    assert_eq!(
        g.step(sys_at(Syscall::Kill, next_to_me)),
        errno("kill", Errno::Eperm)
    );
    assert_eq!(
        g.step(sys_at(Syscall::Ptrace, next_to_me)),
        errno("ptrace", Errno::Eperm)
    );
    assert_eq!(
        g.step(sys_at(Syscall::Dup2, next_to_me)),
        errno("dup2", Errno::Eperm)
    );
    assert_eq!(
        g.step(Action::UseFd(slot, Some(next_to_me))),
        errno("/dev/null", Errno::Eperm)
    );
    let dir = me.dir_to(next_to_me).unwrap();
    assert_eq!(
        g.step(Action::Move(dir)),
        vec![Event::Bump { pos: next_to_me }]
    );
    assert_eq!(g.state_hash(), before);
    assert_eq!(g.oom_score(g.oom_killer().unwrap()), None);
}

#[test]
fn with_nobody_to_kill_the_oom_killer_is_not_invoked() {
    let mut g = Game::with_rules(5, Class::Kthread, PRESSURE_ONLY);
    assert!(g.oom_target().is_none());
    set_pressure(&mut g, OOM_ON + 50);
    let ev = wait(&mut g, 20);
    assert!(!any(&ev, |e| matches!(e, Event::OomInvoked { .. })));
    assert!(g.oom_killer().is_none());
}

#[test]
fn nothing_standing_in_its_way_stops_the_oom_killer() {
    let mut g = lonely_game(5);
    let cell = far_cell(&g);
    let leak = spawn_at(&mut g, Kind::Leak, cell);
    set_rss(&mut g, leak, 60);
    g.entity_mut(leak).unwrap().awake = false;
    set_pressure(&mut g, OOM_ON + 10);
    g.step(Action::Wait);
    let killer = g.oom_killer().expect("invoked").pos;
    // Box it in on the side facing its target. These spinlocks have clocks
    // far in the future, so they never act and never move.
    let dx = (cell.x - killer.x).signum();
    let dy = (cell.y - killer.y).signum();
    let mut blockers = 0;
    for (i, (ox, oy)) in [(dx, dy), (dx, 0), (0, dy), (dx, -dy), (-dx, dy)]
        .into_iter()
        .enumerate()
    {
        let p = Pos::new(killer.x + ox, killer.y + oy);
        if (ox, oy) != (0, 0) && g.map.in_bounds(p) && g.entity_at(p).is_none() {
            g.entities.push(Entity::spawn(
                9000 + i as u32,
                Kind::Spinlock,
                p,
                u64::MAX / 2,
            ));
            blockers += 1;
        }
    }
    assert!(blockers >= 2);
    let mut killed = false;
    for _ in 0..120 {
        let ev = g.step(Action::Wait);
        if any(
            &ev,
            |e| matches!(e, Event::OomKill { pid, .. } if *pid == leak),
        ) {
            killed = true;
            break;
        }
        assert!(!g.is_over());
    }
    assert!(killed, "the OOM killer was held up");
}

#[test]
fn memory_carried_on_to_a_floor_counts_against_it() {
    let pressure_with = |rss: i32| {
        let mut g = lonely_game(5);
        let pid = g.player;
        set_rss(&mut g, pid, rss);
        g.entity_mut(pid).unwrap().rss = rss;
        g.enter_depth(2);
        g.pressure()
    };
    let nominal = pressure_with(NOMINAL_PLAYER_RSS);
    let start = Region::Stack.start_pressure();
    assert!((start - 4..=start).contains(&nominal), "{nominal}");
    assert!(
        pressure_with(96) >= nominal + 180,
        "a big process starts the floor much fuller"
    );
    assert!(pressure_with(24) <= nominal - 90, "a small one leaves room");
}

#[test]
fn an_oom_killer_with_nobody_left_to_kill_leaves() {
    // A kernel thread has no score, so once the only other process is gone
    // there is no target at all, however high pressure stays.
    let mut g = Game::with_rules(5, Class::Kthread, PRESSURE_ONLY);
    let cell = far_cell(&g);
    let orphan = spawn_at(&mut g, Kind::Orphan, cell);
    g.entity_mut(orphan).unwrap().awake = false;
    set_pressure(&mut g, OOM_ON + 60);
    g.step(Action::Wait);
    assert!(g.oom_killer().is_some());
    wait_for(&mut g, 80, |e| matches!(e, Event::OomKill { .. }));
    assert!(g.pressure() >= OOM_OFF, "pressure is still high");
    wait_for(&mut g, 3, |e| matches!(e, Event::OomDone { .. }));
    assert!(g.oom_killer().is_none());
    // And it is not called back while there is still nobody to take.
    let ev = wait(&mut g, 10);
    assert!(!any(&ev, |e| matches!(e, Event::OomInvoked { .. })));
}

#[test]
fn the_kernel_leaks_faster_the_longer_a_floor_runs() {
    let mut g = lonely_game(3);
    let base = Region::Heap.kernel_leak_rate();
    let ramp = Region::Heap.kernel_leak_ramp();
    assert!(ramp > 0);
    assert_eq!((g.floor_ticks, g.leak_rate()), (0, base));
    wait(&mut g, ramp as usize - 1);
    assert_eq!(g.leak_rate(), base);
    wait(&mut g, 1);
    assert_eq!((g.floor_ticks, g.leak_rate()), (ramp, base + 1));
    wait(&mut g, 2 * ramp as usize);
    assert_eq!(g.leak_rate(), base + 3);

    // So staying is never free: the same stretch of time costs more memory
    // late than early.
    let mut g = lonely_game(3);
    let m0 = g.mem_used();
    wait(&mut g, 30);
    let first = g.mem_used() - m0;
    wait(&mut g, 2 * ramp as usize - 30);
    let m1 = g.mem_used();
    wait(&mut g, 30);
    assert!(
        g.mem_used() - m1 >= first * 2 - 1,
        "{} vs {first}",
        g.mem_used() - m1
    );

    // A new floor starts the clock again.
    let mut g = lonely_game(3);
    wait(&mut g, ramp as usize + 5);
    assert!(g.leak_rate() > base);
    let (pid, exit) = (g.player, g.map.exit);
    g.entity_mut(pid).unwrap().pos = exit;
    let ev = g.step(Action::Descend);
    assert!(
        any(&ev, |e| matches!(e, Event::Descended { depth: 2, .. })),
        "{ev:?}"
    );
    assert!(g.floor_ticks <= 1, "only the tick it took to arrive");
    assert_eq!(g.leak_rate(), g.region.kernel_leak_rate());

    // Where a guardian is the clock, the leak stays as it is.
    for region in [Region::Gate, Region::Ring] {
        assert_eq!(region.kernel_leak_ramp(), 0);
    }
    for region in Region::ALL {
        assert!(region.reclaim_credit_mb() > 0);
    }
}

#[test]
fn kswapd_stops_once_it_has_freed_all_it_can() {
    let mut g = lonely_game(3);
    walk_until_reclaimable(&mut g, 60);
    set_pressure(&mut g, 700);
    assert_eq!(g.reclaim_left, Region::Heap.reclaim_credit_mb() * 4);
    // Leave it only a little to give: an odd number, so the last tick takes
    // fewer cells than it would like.
    g.reclaim_left = 5;
    let mut events = Vec::new();
    for _ in 0..3 {
        events.extend(g.step(Action::Wait));
    }
    assert_eq!(g.stats.reclaimed, 5);
    assert_eq!(g.reclaim_left, 0);
    let spent = events.iter().filter(|e| **e == Event::ReclaimSpent).count();
    assert_eq!(spent, 1, "said once: {events:?}");

    // From here the map is left alone, however high pressure climbs.
    set_pressure(&mut g, 880);
    g.reclaim_left = 0;
    let later = wait(&mut g, 5);
    assert_eq!(g.stats.reclaimed, 5);
    assert!(!any(&later, |e| matches!(
        e,
        Event::Reclaimed { .. } | Event::ReclaimSpent
    )));

    // The next floor has its own.
    let (pid, exit) = (g.player, g.map.exit);
    g.entity_mut(pid).unwrap().pos = exit;
    g.step(Action::Descend);
    assert_eq!(g.reclaim_left, g.region.reclaim_credit_mb() * 4);
}

#[test]
fn the_oom_killer_is_slow_enough_to_outpace() {
    // Slower than every class, so that being picked is a chase and not a
    // sentence.
    let killer = Kind::OomKiller.proto().nice;
    for class in Class::ALL {
        assert!(killer > class.spec().nice + 2, "{class:?}");
    }

    let mut g = lonely_game(5);
    set_pressure(&mut g, OOM_ON + 80);
    g.step(Action::Wait);
    assert!(g.oom_killer().is_some());
    // It starts at least ten cells off, so it is still on its way for a good
    // while. Count how often it moves in that time.
    let mut moves = 0;
    let mut turns = 0;
    while turns < 14 {
        assert!(!g.is_over(), "caught after only {turns} turns");
        set_pressure(&mut g, OOM_ON + 80);
        let ev = g.step(Action::Wait);
        turns += 1;
        moves += ev
            .iter()
            .filter(|e| matches!(e, Event::Moved { pid, .. } if *pid == OOM_KILLER_PID))
            .count();
    }
    // Roughly one step for every two of the player's: never more than two
    // in three, and it never stops.
    assert!((5..=9).contains(&moves), "{moves} moves in {turns} turns");
}

#[test]
fn with_memory_gone_and_nobody_to_kill_the_machine_panics() {
    let mut g = Game::with_rules(5, Class::Kthread, PRESSURE_ONLY);
    assert!(g.oom_target().is_none());
    assert_eq!(g.panic_in(), None);
    set_pressure(&mut g, 1000);
    let ev = g.step(Action::Wait);
    assert!(
        any(&ev, |e| *e
            == Event::PanicSoon {
                left: PANIC_GRACE - 1
            }),
        "{ev:?}"
    );
    assert_eq!(g.panic_in(), Some(PANIC_GRACE - 1));
    assert!(g.oom_killer().is_none(), "it has nobody to come for");

    // Getting pressure down, or leaving, calls it off.
    set_pressure(&mut g, 700);
    g.step(Action::Wait);
    assert_eq!(g.panic_in(), None);

    // Otherwise it counts down, warning as it goes, and then that is that.
    let mut warnings = Vec::new();
    let mut last = Vec::new();
    for _ in 0..PANIC_GRACE {
        set_pressure(&mut g, 1000);
        last = g.step(Action::Wait);
        warnings.extend(last.iter().filter_map(|e| match e {
            Event::PanicSoon { left } => Some(*left),
            _ => None,
        }));
        if g.is_over() {
            break;
        }
    }
    assert!(g.is_over() && g.panicked());
    assert_eq!(
        g.state,
        RunState::Dead {
            by: Kind::OomKiller
        }
    );
    assert!(any(&last, |e| *e == Event::Panic));
    assert_eq!(warnings.first(), Some(&(PANIC_GRACE - 1)));
    assert!(
        warnings.contains(&10) && warnings.contains(&5),
        "{warnings:?}"
    );
    assert!(warnings.windows(2).all(|w| w[0] > w[1]));

    // A process the OOM killer will take never sees this: it is hunted
    // instead, and its death is not a panic.
    let mut g = lonely_game(5);
    set_pressure(&mut g, 1000);
    let ev = wait(&mut g, 3);
    assert!(!any(&ev, |e| matches!(e, Event::PanicSoon { .. })));
    assert_eq!(g.panic_in(), None);
    assert!(!g.panicked());
}

#[test]
fn the_forecast_says_when_the_oom_killer_will_come() {
    // Standing still, nothing is out of view to reclaim and nobody dies, so
    // the forecast is exact.
    let mut g = lonely_game(3);
    assert_eq!(g.ticks_to_oom(), None, "too far off to say at the start");
    set_pressure(&mut g, 800);
    let eta = g.ticks_to_oom().expect("within sight now");
    assert!(eta > 5 && eta <= OOM_FORECAST, "{eta}");
    let ev = wait(&mut g, eta as usize - 1);
    assert!(!any(&ev, |e| matches!(e, Event::OomInvoked { .. })));
    assert_eq!(g.ticks_to_oom(), Some(1));
    let ev = wait(&mut g, 1);
    assert!(
        any(&ev, |e| matches!(e, Event::OomInvoked { .. })),
        "{ev:?}"
    );
    // Once it is here there is nothing left to forecast.
    assert_eq!(g.ticks_to_oom(), None);

    // Shedding memory pushes it back.
    let mut g = lonely_game(3);
    set_pressure(&mut g, 800);
    let before = g.ticks_to_oom().unwrap();
    g.step(sys(Syscall::Madvise));
    assert!(g.ticks_to_oom().is_none_or(|t| t > before));

    // With the rule off there is never anything to say.
    assert_eq!(bare_game(3).ticks_to_oom(), None);
}
