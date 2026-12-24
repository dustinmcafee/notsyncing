use super::*;

fn pick_up(g: &mut Game, loot: Loot) -> Vec<Event> {
    let here = g.player_pos();
    g.pickups.retain(|p| p.pos != here);
    g.pickups.push(Pickup { pos: here, loot });
    let mut ev = Vec::new();
    g.collect(here, &mut ev);
    ev
}

#[test]
fn the_fd_table_has_three_slots_numbered_from_three() {
    let mut g = bare_game(1);
    for (i, item) in [FdItem::DevNull, FdItem::DevZero, FdItem::Swapfile]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            pick_up(&mut g, Loot::Fd(item)),
            vec![Event::GotFd { item, fd: 3 + i }]
        );
        assert_eq!(g.fds[i], Some(item));
    }
    // A fourth stays on the floor.
    let here = g.player_pos();
    assert_eq!(
        pick_up(&mut g, Loot::Fd(FdItem::CapKill)),
        vec![Event::FdFull {
            item: FdItem::CapKill
        }]
    );
    assert_eq!(g.pickup_at(here).unwrap().loot, Loot::Fd(FdItem::CapKill));

    // Using one frees its slot, and what was left underfoot is picked up
    // at once, into the lowest free slot.
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 10;
    let ev = g.step(Action::UseFd(1, None));
    assert!(
        any(&ev, |e| *e
            == Event::GotFd {
                item: FdItem::CapKill,
                fd: 4
            }),
        "{ev:?}"
    );
    assert_eq!(g.fds[1], Some(FdItem::CapKill));
    assert!(g.pickup_at(here).is_none());
    assert_eq!(g.stats.items_used, 1);
}

#[test]
fn dev_zero_refills_memory() {
    let mut g = bare_game(1);
    let slot = give_fd(&mut g, FdItem::DevZero);
    assert_eq!(
        g.step(Action::UseFd(slot, None)),
        errno("/dev/zero", Errno::Einval),
        "already full"
    );
    assert_eq!(
        g.fds[usize::from(slot)],
        Some(FdItem::DevZero),
        "a refused use keeps the item"
    );

    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 11;
    assert_eq!(
        g.step(Action::UseFd(slot, None))[0],
        Event::Zeroed {
            gained: 37,
            rss: 48
        }
    );
    assert_eq!(g.player().rss, 48);
    assert_eq!(g.tick, 1);
}

#[test]
fn a_swapfile_hides_memory_and_pages_it_back_in() {
    let mut g = lonely_game(1);
    let slot = give_fd(&mut g, FdItem::Swapfile);
    let score = g.oom_score(g.player()).unwrap();
    assert_eq!(
        g.step(Action::UseFd(slot, None))[0],
        Event::SwappedOut {
            amount: 24,
            rss: 24
        }
    );
    assert_eq!(
        (g.player().rss, g.player().rss_max, g.swapped),
        (24, 48, 24)
    );
    assert!(g.oom_score(g.player()).unwrap() < score * 6 / 10);

    // One megabyte every other tick, until it is all back.
    wait(&mut g, 10);
    assert_eq!((g.player().rss, g.swapped), (29, 19));
    wait(&mut g, 60);
    assert_eq!((g.player().rss, g.swapped), (48, 0));
}

#[test]
fn a_core_dump_saves_one_death_and_cannot_be_used() {
    let mut g = bare_game(1);
    let slot = give_fd(&mut g, FdItem::CoreDump);
    assert_eq!(
        g.step(Action::UseFd(slot, None)),
        errno("core", Errno::Einval)
    );

    let spot = cell_at_distance(&g, 1);
    let foe = spawn_at(&mut g, Kind::WildPointer, spot);
    let mut ev = Vec::new();
    g.apply(g.player, 999, foe, Kind::WildPointer, &mut ev);
    assert_eq!(
        ev,
        vec![Event::CoreRestored {
            rss: CORE_RESTORE_RSS
        }]
    );
    assert_eq!(g.state, RunState::Playing);
    assert_eq!(g.player().rss, CORE_RESTORE_RSS);
    assert_eq!(g.fds[usize::from(slot)], None);

    // The second time there is nothing to restore from.
    g.apply(g.player, 999, foe, Kind::WildPointer, &mut ev);
    assert_eq!(
        g.state,
        RunState::Dead {
            by: Kind::WildPointer
        }
    );
    assert_eq!(
        ev.last(),
        Some(&Event::PlayerDied {
            by: Kind::WildPointer,
            by_pid: foe
        })
    );
}

#[test]
fn dev_urandom_hurts_and_scatters_everything_in_view() {
    let mut g = bare_game(1);
    let slot = give_fd(&mut g, FdItem::DevUrandom);
    let cells = open_cells(&g);
    let foes: Vec<(Pid, Pos)> = [3, 6, 9, 12]
        .into_iter()
        .map(|i| (spawn_at(&mut g, Kind::Mutex, cells[i]), cells[i]))
        .collect();
    for (pid, _) in &foes {
        set_rss(&mut g, *pid, 100);
        g.entity_mut(*pid).unwrap().awake = false;
    }
    let hidden = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.passable(*p) && !g.map.is_visible(*p))
        .unwrap();
    let unseen = spawn_at(&mut g, Kind::Mutex, hidden);
    set_rss(&mut g, unseen, 100);
    g.entity_mut(unseen).unwrap().awake = false;

    let ev = g.step(Action::UseFd(slot, None));
    assert_eq!(ev[0], Event::Scrambled { count: 4 });
    for (pid, was) in &foes {
        let e = g.entity(*pid).unwrap();
        assert!(
            (100 - URANDOM_DAMAGE.1..=100 - URANDOM_DAMAGE.0).contains(&e.rss),
            "{}",
            e.rss
        );
        assert!(e.pos.cheb(*was) <= 5, "thrown {} cells", e.pos.cheb(*was));
        assert!(e.awake, "being hit wakes it");
    }
    assert!(
        foes.iter()
            .any(|(pid, was)| g.entity(*pid).unwrap().pos != *was),
        "nothing moved"
    );
    let e = g.entity(unseen).unwrap();
    assert!(e.rss >= 100 && !e.awake, "what is out of view is untouched");
    check_invariants(&g);
}

#[test]
fn dev_null_deletes_the_small_and_damages_the_large() {
    let mut g = bare_game(1);
    let me = g.player_pos();
    let cells: Vec<Pos> = open_cells(&g)
        .into_iter()
        .filter(|c| (2..=5).contains(&c.cheb(me)))
        .collect();
    let small = spawn_at(&mut g, Kind::Orphan, cells[0]);
    let large = spawn_at(&mut g, Kind::Leak, cells[4]);
    set_rss(&mut g, large, 60);
    for pid in [small, large] {
        g.entity_mut(pid).unwrap().awake = false;
    }

    let slot = give_fd(&mut g, FdItem::DevNull);
    assert_eq!(g.fd_targets(slot).len(), 2);
    assert_eq!(g.check_fd(slot, None), Err(Errno::Einval));
    assert_eq!(g.check_fd(slot, Some(me)), Err(Errno::Einval));
    assert_eq!(g.check_fd(slot, Some(cells[2])), Err(Errno::Esrch));

    let ev = g.step(Action::UseFd(slot, Some(cells[0])));
    assert_eq!(
        ev[0],
        Event::Deleted {
            pid: small,
            kind: Kind::Orphan,
            pos: cells[0]
        }
    );
    assert!(g.entity(small).is_none());
    assert!(g.pickups.is_empty(), "nothing is left behind");
    assert_eq!(g.stats.kills, 1);

    let slot = give_fd(&mut g, FdItem::DevNull);
    let ev = g.step(Action::UseFd(slot, Some(cells[4])));
    assert!(matches!(
        ev[0],
        Event::Hit {
            dmg: DEV_NULL_DAMAGE,
            ..
        }
    ));
    assert!(
        (60 - DEV_NULL_DAMAGE..=60 - DEV_NULL_DAMAGE + 1).contains(&g.entity(large).unwrap().rss)
    );

    // It will not delete your own fork.
    g.step(sys(Syscall::Fork));
    let child = g.children().next().unwrap().pos;
    let slot = give_fd(&mut g, FdItem::DevNull);
    assert_eq!(g.check_fd(slot, Some(child)), Err(Errno::Einval));
    assert!(g.fd_targets(slot).iter().all(|t| *t != child));
}

#[test]
fn untargeted_items_offer_no_targets() {
    let mut g = bare_game(1);
    for item in FdItem::ALL {
        g.fds = [None; FD_SLOTS];
        let slot = give_fd(&mut g, item);
        if item.range() == 0 {
            assert!(g.fd_targets(slot).is_empty(), "{item:?}");
        }
    }
    assert!(g.fd_targets(2).is_empty());
    assert!(g.fd_targets(200).is_empty());
}

// ---- perks -----------------------------------------------------------------

#[test]
fn picking_up_a_shared_object_loads_it_for_the_run() {
    let mut g = bare_game(1);
    assert_eq!(
        pick_up(&mut g, Loot::Perk(Perk::Libfast)),
        vec![Event::GotPerk {
            perk: Perk::Libfast
        }]
    );
    assert!(g.has_perk(Perk::Libfast));
    assert_eq!(g.player().nice, -2);
    // It survives a change of floor, and loading it twice changes nothing.
    pick_up(&mut g, Loot::Perk(Perk::Libfast));
    assert_eq!(g.perks, vec![Perk::Libfast]);
    g.enter_depth(2);
    assert!(g.has_perk(Perk::Libfast));
    assert_eq!(g.player().nice, -2);
}

#[test]
fn libjemalloc_makes_free_pages_worth_half_again() {
    let mut g = bare_game(1);
    let pid = g.player;
    g.entity_mut(pid).unwrap().rss = 10;
    give_perk(&mut g, Perk::Libjemalloc);
    let ev = pick_up(&mut g, Loot::Pages(8));
    assert!(matches!(
        ev[0],
        Event::Picked {
            pages: 12,
            rss: 22,
            ..
        }
    ));
}

#[test]
fn libasan_takes_one_off_every_hit() {
    let mut g = bare_game(1);
    give_perk(&mut g, Perk::Libasan);
    let spot = cell_at_distance(&g, 1);
    let foe = spawn_at(&mut g, Kind::WildPointer, spot);
    let (lo, hi) = Kind::WildPointer.proto().atk;
    let mut ev = Vec::new();
    for _ in 0..40 {
        let before = g.player().rss;
        g.attack(foe, g.player, &mut ev);
        let dealt = before - g.player().rss;
        assert!((lo - 1..=hi - 1).contains(&dealt), "{dealt}");
        let pid = g.player;
        set_rss(&mut g, pid, 48);
        g.entity_mut(pid).unwrap().rss = 48;
    }
}

#[test]
fn libpthread_allows_a_third_fork_and_makes_forks_hit_harder() {
    let mut g = bare_game(1);
    give_perk(&mut g, Perk::Libpthread);
    assert_eq!(g.max_children(), MAX_CHILDREN + 1);
    for _ in 0..3 {
        g.cpu = CPU_MAX;
        assert!(matches!(
            g.step(sys(Syscall::Fork))[0],
            Event::Forked { .. }
        ));
    }
    g.cpu = CPU_MAX;
    assert_eq!(g.check(Syscall::Fork, None), Err(Errno::Eagain));
    let child = g.children().next().unwrap();
    let (lo, hi) = Kind::Child.proto().atk;
    let weight = child.rss / MELEE_RSS_PER_POINT;
    assert_eq!(g.attack_of(child), (lo + 2 + weight, hi + 2 + weight));
    check_invariants(&g);
}

#[test]
fn libseccomp_takes_one_off_what_costs_more_than_one() {
    let mut g = bare_game(1);
    learn_all(&mut g);
    let plain: Vec<i32> = Syscall::ALL.iter().map(|s| g.cost_of(*s, None)).collect();
    give_perk(&mut g, Perk::Libseccomp);
    for (sys, before) in Syscall::ALL.into_iter().zip(plain) {
        let now = g.cost_of(sys, None);
        assert_eq!(now, if before > 1 { before - 1 } else { before }, "{sys:?}");
    }
    let wall = *g
        .targets(Syscall::Mmap)
        .iter()
        .find(|p| g.map.tiles[**p] == Tile::Wall)
        .unwrap();
    assert_eq!(g.check(Syscall::Mmap, Some(wall)), Ok(MMAP_WALL_COST - 1));
    g.step(sys(Syscall::Fork));
    assert_eq!(g.cpu, CPU_MAX - Syscall::Fork.cost() + 1);
}

#[test]
fn librt_brings_quantum_back_faster() {
    let mut g = bare_game(1);
    give_perk(&mut g, Perk::Librt);
    g.cpu = 0;
    wait(&mut g, 12);
    assert_eq!(g.cpu, 6);
}

#[test]
fn libunwind_marks_the_exit_on_arrival() {
    let mut g = bare_game(1);
    assert!(!g.map.is_seen(g.map.exit));
    pick_up(&mut g, Loot::Perk(Perk::Libunwind));
    assert!(
        g.map.is_seen(g.map.exit),
        "marked at once on the current floor"
    );
    for depth in 2..=FINAL_DEPTH {
        g.enter_depth(depth);
        assert!(g.map.is_seen(g.map.exit), "depth {depth}");
        assert!(!g.reclaimable(g.map.exit));
    }
}
