use super::*;

/// A bare floor with one awake hostile a few steps from the player.
fn with_hostile(kind: Kind, distance: i32) -> (Game, Pid, Pos) {
    let mut g = bare_game(14);
    let pos = cell_at_distance(&g, distance);
    let pid = spawn_at(&mut g, kind, pos);
    (g, pid, pos)
}

#[test]
fn hostiles_sleep_until_they_see_the_player() {
    let mut g = bare_game(14);
    let near = cell_at_distance(&g, 4);
    let sleeper = g.spawn(Kind::Orphan, near, 0);
    assert!(!g.entity(sleeper).unwrap().awake);
    let ev = g.step(Action::Wait);
    assert!(any(
        &ev,
        |e| matches!(e, Event::Woke { pid, .. } if *pid == sleeper)
    ));
    assert!(g.entity(sleeper).unwrap().awake);

    // Out of sight, it sleeps on.
    let hidden = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.passable(*p) && !g.map.is_visible(*p))
        .unwrap();
    let other = g.spawn(Kind::Orphan, hidden, 0);
    wait(&mut g, 5);
    let e = g.entity(other).unwrap();
    assert!(!e.awake || g.map.is_visible(e.pos));
}

#[test]
fn a_leak_grows_until_it_is_capped() {
    let (mut g, leak, _) = with_hostile(Kind::Leak, 8);
    g.entity_mut(leak).unwrap().awake = false;
    let start = g.entity(leak).unwrap().rss;
    wait(&mut g, 40);
    let grown = g.entity(leak).unwrap().rss - start;
    // Nice +4 gets about three turns in four ticks, and it grows every other turn.
    assert!((12..=18).contains(&grown), "grew {grown}M in 40 ticks");
    wait(&mut g, 400);
    let e = g.entity(leak).unwrap();
    assert_eq!((e.rss, e.rss_max), (LEAK_CAP, LEAK_CAP));
}

#[test]
fn a_fork_bomb_keeps_splitting_up_to_the_process_limit() {
    let (mut g, bomb, _) = with_hostile(Kind::ForkBomb, 6);
    toughen(&mut g);
    let mut splits = 0;
    for _ in 0..400 {
        let ev = g.step(Action::Wait);
        for e in &ev {
            if let Event::Split { parent, child, pos } = e {
                splits += 1;
                let (p, c) = (g.entity(*parent), g.entity(*child));
                if let (Some(p), Some(c)) = (p, c) {
                    assert_eq!(c.kind, Kind::ForkBomb);
                    assert!(c.awake && c.rss >= 1 && p.rss >= 1);
                    assert!(pos.cheb(p.pos) <= 2);
                }
            }
        }
        check_invariants(&g);
    }
    assert!(splits >= 3, "only {splits} splits");
    assert!(g.entities.len() <= PROCESS_LIMIT);
    let bombs: Vec<_> = g
        .entities
        .iter()
        .filter(|e| e.kind == Kind::ForkBomb)
        .collect();
    assert!(bombs.len() >= 4);
    // Splitting divides memory rather than creating it.
    let total: i32 = bombs.iter().map(|e| e.rss).sum();
    assert!(
        total <= Kind::ForkBomb.proto().rss,
        "{total}M across the copies"
    );
    assert!(bombs.iter().all(|e| e.rss < FORK_BOMB_MIN_RSS * 2));
    let _ = bomb;
}

#[test]
fn a_sleeping_fork_bomb_does_not_split() {
    let (mut g, bomb, _) = with_hostile(Kind::ForkBomb, 6);
    let hidden = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.passable(*p) && !g.map.is_visible(*p))
        .unwrap();
    let e = g.entity_mut(bomb).unwrap();
    e.pos = hidden;
    e.awake = false;
    let ev = wait(&mut g, 60);
    assert!(!any(&ev, |e| matches!(e, Event::Split { .. })));
}

#[test]
fn a_race_condition_runs_at_either_extreme() {
    let (mut g, race, _) = with_hostile(Kind::Race, 8);
    toughen(&mut g);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..40 {
        g.step(Action::Wait);
        if let Some(e) = g.entity(race) {
            seen.insert(e.nice);
        }
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [-8, 8]);
}

#[test]
fn two_mutexes_beside_you_are_a_deadlock() {
    let mut g = bare_game(14);
    learn(&mut g, Syscall::Pipe);
    toughen(&mut g);
    let me = g.player_pos();
    let beside: Vec<Pos> = open_cells(&g)
        .into_iter()
        .filter(|c| c.cheb(me) == 1)
        .collect();
    assert!(beside.len() >= 3, "need room around the player");
    let a = spawn_at(&mut g, Kind::Mutex, beside[0]);
    assert!(!g.deadlocked(), "one mutex alone holds nothing");
    let b = spawn_at(&mut g, Kind::Mutex, beside[1]);
    assert!(!g.deadlocked(), "they must be a linked pair");
    g.entity_mut(a).unwrap().link = b;
    g.entity_mut(b).unwrap().link = a;
    assert!(g.deadlocked());

    // Walking away is refused, at no cost.
    let free = beside[2];
    let before = g.state_hash();
    assert_eq!(
        g.step(Action::Move(me.dir_to(free).unwrap())),
        vec![Event::Denied {
            why: Denial::Deadlocked
        }]
    );
    assert_eq!(g.state_hash(), before);

    // Fighting is not, and neither is piping out.
    let ev = g.step(Action::Move(me.dir_to(beside[0]).unwrap()));
    assert!(any(&ev, |e| matches!(
        e,
        Event::Hit {
            attacker_kind: Kind::Player,
            ..
        }
    )));
    let mut escape = g.clone();
    let far = escape
        .targets(Syscall::Pipe)
        .into_iter()
        .max_by_key(|t| t.cheb(me))
        .unwrap();
    escape.step(sys_at(Syscall::Pipe, far));
    assert_eq!(escape.player_pos(), far);

    // Breaking one of them breaks the deadlock.
    let mut ev = Vec::new();
    g.apply(a, 999, g.player, Kind::Player, &mut ev);
    assert!(!g.deadlocked());
    assert_eq!(g.entity(b).unwrap().link, 0);
    check_invariants(&g);
}

#[test]
fn a_daemon_signals_from_its_post_and_never_leaves_it() {
    let (mut g, daemon, post) = with_hostile(Kind::Daemon, 5);
    toughen(&mut g);
    let rss = g.player().rss;
    let ev = wait(&mut g, 6);
    let shots = ev
        .iter()
        .filter(|e| matches!(e, Event::Shot { attacker, target_kind: Kind::Player, from, .. } if *attacker == daemon && *from == post))
        .count();
    assert!(shots >= 4, "{shots} shots in 6 turns");
    assert!(g.player().rss < rss);
    assert_eq!(g.entity(daemon).unwrap().pos, post);

    // Out of range it holds its fire.
    let mut far = bare_game(14);
    let me = far.player_pos();
    if let Some(pos) = open_cells(&far)
        .into_iter()
        .find(|c| c.cheb(me) > DAEMON_RANGE)
    {
        spawn_at(&mut far, Kind::Daemon, pos);
        let ev = wait(&mut far, 6);
        assert!(!any(&ev, |e| matches!(e, Event::Shot { .. })));
    }
}

#[test]
fn a_supervised_daemon_leaves_a_zombie_and_is_restarted() {
    let mut g = bare_game(14);
    toughen(&mut g);
    let post = cell_at_distance(&g, 2);
    let hidden = far_cell(&g);
    let supervisor = spawn_at(&mut g, Kind::Supervisor, hidden);
    let daemon = spawn_at(&mut g, Kind::Daemon, post);
    g.entity_mut(daemon).unwrap().ppid = supervisor;

    let mut ev = Vec::new();
    g.apply(daemon, 999, g.player, Kind::Player, &mut ev);
    let Some(Event::Zombified { pid: zombie, pos }) =
        find(&ev, |e| matches!(e, Event::Zombified { .. }))
    else {
        panic!("no zombie: {ev:?}");
    };
    assert_eq!(*pos, post);
    let z = g.entity(*zombie).unwrap();
    assert_eq!((z.kind, z.ppid, z.home), (Kind::Zombie, supervisor, post));
    check_invariants(&g);

    // Nothing hurts it.
    let zombie = *zombie;
    g.apply(zombie, 999, g.player, Kind::Player, &mut ev);
    assert!(g.entity(zombie).is_some());
    assert_eq!(g.entity(zombie).unwrap().rss, 1);

    // The supervisor restarts the daemon at its post, which reaps the zombie.
    let ev = wait(&mut g, SUPERVISOR_PERIOD as usize * 3);
    let Some(Event::Respawned { pid, pos }) = find(&ev, |e| matches!(e, Event::Respawned { .. }))
    else {
        panic!("never restarted");
    };
    assert_eq!(*pos, post);
    assert_eq!(
        g.entity(*pid).map(|d| (d.kind, d.ppid, d.home)),
        Some((Kind::Daemon, supervisor, post))
    );
    assert!(g.entity(zombie).is_none());
}

#[test]
fn killing_the_supervisor_reaps_its_zombies() {
    let mut g = bare_game(14);
    let cells = open_cells(&g);
    let supervisor = spawn_at(&mut g, Kind::Supervisor, cells[10]);
    let mut ev = Vec::new();
    for post in [cells[3], cells[5]] {
        let d = spawn_at(&mut g, Kind::Daemon, post);
        g.entity_mut(d).unwrap().ppid = supervisor;
        g.apply(d, 999, g.player, Kind::Player, &mut ev);
    }
    assert_eq!(
        g.entities.iter().filter(|e| e.kind == Kind::Zombie).count(),
        2
    );

    ev.clear();
    g.apply(supervisor, 999, g.player, Kind::Player, &mut ev);
    assert!(any(&ev, |e| *e == Event::Reaped { count: 2 }));
    assert_eq!(
        g.entities.iter().filter(|e| e.kind == Kind::Zombie).count(),
        0
    );
    check_invariants(&g);

    // With no supervisor, a dead daemon is simply dead.
    let d = spawn_at(&mut g, Kind::Daemon, cells[7]);
    ev.clear();
    g.apply(d, 999, g.player, Kind::Player, &mut ev);
    assert!(!any(&ev, |e| matches!(e, Event::Zombified { .. })));
    assert!(any(&ev, |e| matches!(
        e,
        Event::Died {
            kind: Kind::Daemon,
            ..
        }
    )));
}

#[test]
fn a_supervisor_backs_away_from_the_player() {
    let (mut g, supervisor, start) = with_hostile(Kind::Supervisor, 3);
    let me = g.player_pos();
    wait(&mut g, 6);
    let now = g.entity(supervisor).unwrap().pos;
    assert!(
        now.cheb(me) > start.cheb(me),
        "it went from {} to {} away",
        start.cheb(me),
        now.cheb(me)
    );
}

#[test]
fn dev_null_is_the_only_thing_that_removes_a_zombie_directly() {
    let mut g = bare_game(14);
    learn_all(&mut g);
    let cells = open_cells(&g);
    let supervisor = spawn_at(&mut g, Kind::Supervisor, cells[12]);
    let zombie = spawn_at(&mut g, Kind::Zombie, cells[4]);
    g.entity_mut(zombie).unwrap().ppid = supervisor;

    assert_eq!(g.check(Syscall::Ptrace, Some(cells[4])), Err(Errno::Eperm));
    g.step(sys_at(Syscall::Kill, cells[4]));
    assert!(g.entity(zombie).is_some(), "signals do nothing to the dead");
    assert_eq!(g.oom_score(g.entity(zombie).unwrap()), None);

    let slot = give_fd(&mut g, FdItem::DevNull);
    let at = g.entity(zombie).unwrap().pos;
    let ev = g.step(Action::UseFd(slot, Some(at)));
    assert!(matches!(
        ev[0],
        Event::Deleted {
            kind: Kind::Zombie,
            ..
        }
    ));
    assert!(g.entity(zombie).is_none());
}

#[test]
fn cron_jobs_fire_on_the_schedule_and_go_quiet_again() {
    let mut g = bare_game(14);
    toughen(&mut g);
    let hidden = far_cell(&g);
    let cron = g.spawn(Kind::Cron, hidden, 0);
    assert!(!g.entity(cron).unwrap().awake);

    // Seeing it does not wake it.
    let near = cell_at_distance(&g, 3);
    let watched = g.spawn(Kind::Cron, near, 0);
    let ev = wait(&mut g, CRON_PERIOD as usize - 2);
    assert!(!any(&ev, |e| matches!(
        e,
        Event::Woke { .. } | Event::CronFired { .. }
    )));
    assert_eq!(g.entity(watched).unwrap().pos, near);

    // The schedule does, for every job on the floor at once.
    let ev = wait(&mut g, 2);
    assert!(any(&ev, |e| *e == Event::CronFired { count: 2 }));
    assert_eq!(g.tick, CRON_PERIOD);
    assert!(g.entity(cron).unwrap().awake && g.entity(watched).unwrap().awake);
    let start = g.entity(cron).unwrap().pos;

    // It comes for the player, then stops.
    wait(&mut g, 8);
    let e = g.entity(cron).unwrap();
    assert!(e.pos != start, "the far job never moved");
    wait(&mut g, CRON_ACTIVE as usize);
    assert!(
        !g.entity(cron).unwrap().awake,
        "still active after its window"
    );
    let resting = g.entity(cron).unwrap().pos;
    wait(&mut g, 5);
    assert_eq!(g.entity(cron).unwrap().pos, resting);
}

#[test]
fn a_spinlock_makes_everything_beside_it_take_twice_as_long() {
    let mut g = bare_game(14);
    toughen(&mut g);
    assert!(!g.spinning());
    g.step(Action::Wait);
    assert_eq!(g.tick, 1);

    let beside = cell_at_distance(&g, 1);
    let lock = spawn_at(&mut g, Kind::Spinlock, beside);
    assert!(g.spinning());
    let tick = g.tick;
    for _ in 0..5 {
        g.step(Action::Wait);
    }
    assert_eq!(g.tick - tick, 10, "five actions, ten ticks");
    assert_eq!(g.entity(lock).unwrap().pos, beside, "it never moves");

    let mut ev = Vec::new();
    g.apply(lock, 999, g.player, Kind::Player, &mut ev);
    assert!(!g.spinning());
}

#[test]
fn an_interrupt_gets_about_two_turns_to_your_one() {
    let (mut g, irq, _) = with_hostile(Kind::Irq, 9);
    toughen(&mut g);
    // Keep it from reaching the player so that it just counts turns.
    let age = g.entity(irq).unwrap().age;
    wait(&mut g, 20);
    let turns = g.entity(irq).unwrap().age - age;
    assert!((34..=40).contains(&turns), "{turns} turns in 20 ticks");
}

#[test]
fn the_scheduler_renices_the_player_and_raises_interrupts() {
    let (mut g, boss, _) = with_hostile(Kind::Scheduler, 7);
    toughen(&mut g);
    let mut reniced = 0;
    let mut slowest = 0;
    for _ in 0..40 {
        let ev = g.step(Action::Wait);
        reniced += ev
            .iter()
            .filter(|e| matches!(e, Event::Reniced { .. }))
            .count();
        slowest = slowest.max(g.player().nice);
        assert!(g.entities.iter().filter(|e| e.kind == Kind::Irq).count() <= SCHED_IRQ_MAX);
        check_invariants(&g);
    }
    assert!(reniced >= 3, "{reniced} renices");
    assert_eq!(slowest, SCHED_RENICE);
    assert!(
        g.entities.iter().any(|e| e.kind == Kind::Irq),
        "no interrupts raised"
    );

    // Killing it lifts the renice at once.
    g.slow = 5;
    g.refresh_nice();
    let mut ev = Vec::new();
    g.apply(boss, 9999, g.player, Kind::Player, &mut ev);
    assert_eq!((g.slow, g.player().nice), (0, 0));
    assert_eq!(g.stats.bosses, 1);
}

#[test]
fn killing_the_scheduler_opens_the_gate_and_leaves_a_shared_object() {
    let mut g = sturdy_game(5);
    g.enter_depth(Region::Gate.depth());
    let boss = g.boss().unwrap();
    assert_eq!(boss.kind, Kind::Scheduler);
    let (boss, at) = (boss.pid, boss.pos);
    assert!(
        at.cheb(g.map.exit) <= 6,
        "the boss should stand near the gate"
    );
    assert!(g.map.gate_shut());

    let mut ev = Vec::new();
    g.apply(boss, 9999, g.player, Kind::Player, &mut ev);
    assert!(any(&ev, |e| *e == Event::GateOpened { pos: g.map.exit }));
    assert_eq!(g.map.tiles[g.map.exit], Tile::Exit);
    assert!(g.map.is_seen(g.map.exit));
    let perk = g
        .pickups
        .iter()
        .find(|p| matches!(p.loot, Loot::Perk(_)))
        .expect("a perk drops");
    assert!(perk.pos.cheb(at) <= 1);
    check_invariants(&g);
}

#[test]
fn the_watchdog_bites_anything_that_stands_still() {
    let (mut g, dog, _) = with_hostile(Kind::Watchdog, 9);
    toughen(&mut g);
    let rss = g.player().rss;
    let ev = wait(&mut g, WATCHDOG_PATIENCE as usize);
    let bites: Vec<i32> = ev
        .iter()
        .filter_map(|e| {
            if let Event::Lockup { dmg } = e {
                Some(*dmg)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        bites.len(),
        1,
        "one bite after {WATCHDOG_PATIENCE} still turns"
    );
    assert!((WATCHDOG_BITE.0..=WATCHDOG_BITE.1).contains(&bites[0]));
    assert_eq!(g.player().rss, rss - bites[0]);

    // Keep moving and it cannot bite from afar.
    let mut g2 = bare_game(14);
    toughen(&mut g2);
    let spot = far_cell(&g2);
    let far_dog = spawn_at(&mut g2, Kind::Watchdog, spot);
    let me = g2.player_pos();
    let dirs: Vec<Dir> = Dir::ALL
        .into_iter()
        .filter(|d| g2.map.passable(me.step(*d)))
        .collect();
    let (there, back) = (
        dirs[0],
        Dir::from_delta(-dirs[0].delta().0, -dirs[0].delta().1).unwrap(),
    );
    for i in 0..12 {
        let ev = g2.step(Action::Move(if i % 2 == 0 { there } else { back }));
        assert!(
            !any(&ev, |e| matches!(e, Event::Lockup { .. })),
            "bitten while moving"
        );
        if g2.entity(far_dog).unwrap().pos.cheb(g2.player_pos()) <= 1 {
            break;
        }
    }

    // A handler catches a bite like any other hit.
    g.handlers = 1;
    g.still = 0;
    let rss = g.player().rss;
    let ev = wait(&mut g, WATCHDOG_PATIENCE as usize);
    assert!(any(&ev, |e| matches!(e, Event::Caught { left: 0 })));
    let melee: i32 = ev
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
    assert_eq!(g.player().rss, rss - melee, "the caught bite did nothing");
    let _ = dog;
}

#[test]
fn killing_the_watchdog_opens_the_way_out() {
    let mut g = sturdy_game(5);
    g.enter_depth(FINAL_DEPTH);
    let boss = g.boss().unwrap().pid;
    assert_eq!(g.entity(boss).unwrap().kind, Kind::Watchdog);
    let mut ev = Vec::new();
    g.apply(boss, 9999, g.player, Kind::Player, &mut ev);
    assert!(!g.map.gate_shut());

    let pid = g.player;
    let exit = g.map.exit;
    g.entities.retain(|e| e.is_player());
    g.entity_mut(pid).unwrap().pos = exit;
    assert_eq!(g.step(Action::Descend), vec![Event::Won]);
    assert_eq!(g.state, RunState::Won);
}

#[test]
fn hostiles_prefer_the_player_but_will_take_a_fork() {
    let mut g = bare_game(14);
    // Fork first: a fork takes a quarter of its parent, and the parent is
    // about to be made enormous.
    g.step(sys(Syscall::Fork));
    toughen(&mut g);
    let child = g.children().next().unwrap();
    let (child, child_pos) = (child.pid, child.pos);
    let me = g.player_pos();
    // A hostile next to the fork but not the player goes for the fork.
    let spot = open_cells(&g)
        .into_iter()
        .find(|p| p.cheb(child_pos) == 1 && p.cheb(me) > 1);
    if let Some(spot) = spot {
        let foe = spawn_at(&mut g, Kind::Mutex, spot);
        set_rss(&mut g, foe, 500);
        set_rss(&mut g, child, 500);
        g.entity_mut(child).unwrap().rss = 500;
        let ev = wait(&mut g, 4);
        assert!(any(
            &ev,
            |e| matches!(e, Event::Hit { attacker, target, .. } if *attacker == foe && *target == child)
        ));
    }
}
