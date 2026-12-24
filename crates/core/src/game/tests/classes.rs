use super::*;

fn bare(class: Class) -> Game {
    Game::with_rules(20, class, BARE)
}

#[test]
fn every_class_starts_from_its_spec() {
    for class in Class::ALL {
        let g = Game::new(20, class);
        let spec = class.spec();
        let p = g.player();
        assert_eq!(
            (p.rss, p.rss_max, p.nice),
            (spec.rss, spec.rss, spec.nice),
            "{class:?}"
        );
        assert_eq!(g.learned, spec.kit);
        assert_eq!(g.comm(p), spec.comm);
        assert_eq!(g.attack_of(p), spec.atk);
        assert_eq!(g.stats.peak_rss, spec.rss);
        check_invariants(&g);
    }
}

#[test]
fn every_class_can_play_a_full_fuzzed_floor() {
    for class in Class::ALL {
        let mut g = Game::new(31, class);
        let mut inputs = Rng::new(class as u64);
        for _ in 0..500 {
            if g.is_over() {
                break;
            }
            let a = if inputs.chance(1, 3) {
                random_action(&g, &mut inputs)
            } else {
                sensible_action(&g)
            };
            g.step(a);
            check_invariants(&g);
        }
    }
}

#[test]
fn sshd_arrives_with_handlers_and_cannot_be_slowed() {
    let mut g = bare(Class::Daemon);
    assert_eq!(g.handlers, DAEMON_START_HANDLERS);
    g.handlers = 0;
    g.enter_depth(2);
    assert_eq!(
        g.handlers, DAEMON_START_HANDLERS,
        "topped up on every floor"
    );

    // A spinlock does not hold it.
    let beside = cell_at_distance(&g, 1);
    spawn_at(&mut g, Kind::Spinlock, beside);
    assert!(!g.spinning());
    let tick = g.tick;
    g.step(Action::Wait);
    assert_eq!(g.tick, tick + 1);

    // Nor does the scheduler's renice.
    g.entities.retain(|e| e.is_player());
    let spot = cell_at_distance(&g, 6);
    spawn_at(&mut g, Kind::Scheduler, spot);
    toughen(&mut g);
    let ev = wait(&mut g, 20);
    assert!(!any(&ev, |e| matches!(e, Event::Reniced { .. })));
    assert_eq!(g.player().nice, 0);
}

#[test]
fn crond_gets_all_its_quantum_back_every_thirty_ticks() {
    let mut g = bare(Class::Cron);
    g.cpu = 0;
    wait(&mut g, CRON_REFILL_PERIOD as usize - 1);
    assert_eq!(
        g.cpu,
        (CRON_REFILL_PERIOD - 1) as i32 / CPU_REGEN_PERIOD as i32
    );
    wait(&mut g, 1);
    assert_eq!(g.cpu, CPU_MAX);
    assert!(g.knows(Syscall::Pipe) && g.knows(Syscall::Nice));
}

#[test]
fn python_is_huge_slow_and_cannot_fork() {
    let mut g = bare(Class::Python);
    assert!(g.player().nice > 0);
    assert!(!g.knows(Syscall::Fork));
    learn(&mut g, Syscall::Fork);
    assert_eq!(g.step(sys(Syscall::Fork)), errno("fork", Errno::Eperm));

    // It takes fewer turns than there are ticks.
    let (turns, ticks) = (g.stats.turns, g.tick);
    wait(&mut g, 40);
    assert!(
        g.tick - ticks > g.stats.turns - turns + 5,
        "{} ticks for 40 turns",
        g.tick - ticks
    );
    // And it is the OOM killer's first choice against anything ordinary.
    let spot = cell_at_distance(&g, 3);
    let leak = spawn_at(&mut g, Kind::Leak, spot);
    set_rss(&mut g, leak, LEAK_CAP);
    assert_eq!(g.oom_target().unwrap().pid, g.player);
}

#[test]
fn cargo_forks_for_free_and_keeps_three() {
    let mut g = bare(Class::Rust);
    assert_eq!(g.max_children(), MAX_CHILDREN + 1);
    for n in 1..=3 {
        g.cpu = CPU_MAX;
        let ev = g.step(sys(Syscall::Fork));
        assert!(
            matches!(
                ev[0],
                Event::Forked {
                    rss: RUST_FORK_RSS,
                    ..
                }
            ),
            "{ev:?}"
        );
        assert_eq!(g.player().rss, 24, "its own memory is untouched");
        assert_eq!(g.children().count(), n);
    }
    g.cpu = CPU_MAX;
    assert_eq!(g.check(Syscall::Fork, None), Err(Errno::Eagain));
    // Even nearly dead it can still fork.
    g.entities.retain(|e| e.is_player());
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 2;
    assert!(g.check(Syscall::Fork, None).is_ok());
}

#[test]
fn kworker_has_no_oom_score_ignores_pages_and_mends_itself() {
    let mut g = Game::with_rules(20, Class::Kthread, PRESSURE_ONLY);
    assert_eq!(g.oom_score(g.player()), None);
    assert!(!g.knows(Syscall::Fork));

    // The OOM killer takes something else, even something tiny.
    let spot = far_cell(&g);
    let orphan = spawn_at(&mut g, Kind::Orphan, spot);
    g.entity_mut(orphan).unwrap().awake = false;
    assert_eq!(g.oom_target().unwrap().pid, orphan);

    // Free pages stay where they are.
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 20;
    let here = g.player_pos();
    g.pickups.push(Pickup {
        pos: here,
        loot: Loot::Pages(9),
    });
    let mut ev = Vec::new();
    g.collect(here, &mut ev);
    assert!(ev.is_empty());
    assert_eq!(g.player().rss, 20);
    assert!(g.pickup_at(here).is_some());

    // It regains a megabyte every few ticks instead.
    let period = Class::Kthread.regen_period().unwrap() as usize;
    wait(&mut g, period * 4);
    assert_eq!(g.player().rss, 24);
    wait(&mut g, period * 40);
    assert_eq!(g.player().rss, g.player().rss_max);
}

#[test]
fn only_kworker_mends_on_its_own() {
    for class in Class::ALL {
        if class == Class::Kthread {
            continue;
        }
        let mut g = bare(class);
        let pid = g.player;
        g.entity_mut(pid).unwrap().rss = 10;
        wait(&mut g, 30);
        assert_eq!(g.player().rss, 10, "{class:?}");
    }
}
