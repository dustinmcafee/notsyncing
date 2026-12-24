use crate::{App, Input, Mode, Overlay, Panel, Screen, buffer_text};
use notsyncing_core::{Dir, Kind, Pos, RunState, Syscall, Tile, path};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

fn frame(app: &mut App, w: u16, h: u16) -> String {
    let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
    app.render(buf.area, &mut buf);
    buffer_text(&buf)
}

fn playing(seed: u64) -> App {
    let mut app = App::new(seed);
    app.input(Input::Confirm);
    assert_eq!(app.screen(), Screen::Play);
    app
}

/// Screen coordinates of a map cell in the most recently drawn frame.
fn screen_pos(app: &App, cell: Pos) -> (u16, u16) {
    let view = app.map_view.expect("map was drawn");
    (
        view.area.x + (cell.x - view.origin.x) as u16,
        view.area.y + (cell.y - view.origin.y) as u16,
    )
}

#[test]
fn title_shows_logo_and_seed() {
    let mut app = App::new(0xABCD);
    for (w, h) in [(80, 24), (45, 30), (120, 40)] {
        let text = frame(&mut app, w, h);
        assert!(text.contains("Kernel panic -"), "{text}");
        assert!(text.contains("█▄ █ █▀█ ▀█▀"), "{text}");
        assert!(text.contains("seed 0x000000000000abcd"), "{text}");
    }
}

#[test]
fn wide_layout_shows_map_top_and_dmesg_together() {
    let mut app = playing(1);
    let text = frame(&mut app, 80, 24);
    assert_eq!(text.matches('@').count(), 1, "{text}");
    for needle in [
        " top ",
        " dmesg ",
        "PID COMM",
        "4242 sh",
        "Mem[",
        "Prs[",
        "CPU[",
        "find the exit",
        "d1/3",
        "f fork 6",
        "x kill 4",
        "m mmap 2",
        "d madvise",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    assert_eq!(text.lines().count(), 24);
}

#[test]
fn compact_layout_switches_panels() {
    let mut app = playing(1);
    let text = frame(&mut app, 45, 30);
    assert_eq!(text.matches('@').count(), 1, "{text}");
    assert!(text.contains(" dmesg  top  sys "), "{text}");
    assert!(text.contains(" sh 48/48M P50% C12"), "{text}");
    assert!(text.contains("find the exit"), "{text}");
    assert!(!text.contains("PID COMM"), "{text}");

    app.input(Input::NextPanel);
    let text = frame(&mut app, 45, 30);
    assert_eq!(app.panel(), Panel::Top);
    assert!(text.contains("PID COMM"), "{text}");
    assert!(text.contains("4242 sh"), "{text}");
    assert!(!text.contains("find the exit"), "{text}");

    app.input(Input::NextPanel);
    let text = frame(&mut app, 45, 30);
    assert_eq!(app.panel(), Panel::Sys);
    for needle in [
        " f fork",
        " x kill",
        " m mmap",
        " d madvise",
        "child takes 1/4 of your RES",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }

    // Tapping a tab selects that panel directly.
    let (dmesg_tab, _) = app
        .tab_areas
        .iter()
        .find(|(_, p)| *p == Panel::Dmesg)
        .copied()
        .unwrap();
    app.input(Input::TapCell {
        x: dmesg_tab.x + 1,
        y: dmesg_tab.y,
    });
    assert_eq!(app.panel(), Panel::Dmesg);
    assert!(frame(&mut app, 45, 30).contains("find the exit"));
    // Tapping the body of an ordinary panel moves on to the next one.
    let body = app.panel_area.unwrap();
    app.input(Input::TapCell {
        x: body.x + 2,
        y: body.y + 1,
    });
    assert_eq!(app.panel(), Panel::Top);
}

#[test]
fn tapping_a_row_of_the_sys_panel_makes_that_call() {
    let mut app = playing(1);
    app.input(Input::NextPanel);
    app.input(Input::NextPanel);
    frame(&mut app, 45, 30);
    let body = app.panel_area.unwrap();
    let row = |sys: Syscall| body.y + Syscall::ALL.iter().position(|s| *s == sys).unwrap() as u16;

    // madvise needs no target: it happens at once.
    app.input(Input::TapCell {
        x: body.x + 3,
        y: row(Syscall::Madvise),
    });
    assert_eq!(app.game().player().rss, 36);
    assert_eq!(app.game().tick, 1);

    // mmap needs one: the tap opens the cursor instead.
    frame(&mut app, 45, 30);
    app.input(Input::TapCell {
        x: body.x + 3,
        y: row(Syscall::Mmap),
    });
    assert!(matches!(
        app.mode(),
        Mode::Target {
            sys: Syscall::Mmap,
            ..
        }
    ));
    assert_eq!(app.game().tick, 1);
    let text = frame(&mut app, 45, 30);
    assert!(text.contains("mmap: aim, Enter fire"), "{text}");
    assert!(
        app.tab_areas.is_empty(),
        "tabs are replaced by the hint while aiming"
    );
}

#[test]
fn every_screen_draws_at_any_size_without_panicking() {
    let mut app = App::new(7);
    let sizes: Vec<(u16, u16)> = (1..=130)
        .step_by(7)
        .flat_map(|w| (1..=50).step_by(5).map(move |h| (w, h)))
        .collect();
    for &(w, h) in &sizes {
        frame(&mut app, w, h);
    }
    app.input(Input::Confirm);
    for overlay in [None, Some(Input::Help), Some(Input::Quit)] {
        if let Some(open) = overlay {
            app.input(open);
        }
        for &(w, h) in &sizes {
            let text = frame(&mut app, w, h);
            assert_eq!(text.lines().count(), usize::from(h));
        }
        app.input(Input::Cancel);
    }
    assert!(frame(&mut app, 20, 8).contains("needs 32x14"));
}

#[test]
fn moving_updates_the_map_and_costs_a_tick() {
    let mut app = playing(1);
    frame(&mut app, 80, 24);
    let me = app.game().player_pos();
    let dir = Dir::ALL
        .into_iter()
        .find(|d| app.game().map.passable(me.step(*d)))
        .unwrap();
    app.input(Input::Move(dir));
    assert_eq!(app.game().player_pos(), me.step(dir));
    assert_eq!(app.game().tick, 1);
}

#[test]
fn tapping_a_distant_cell_walks_there() {
    let mut app = playing(1);
    frame(&mut app, 80, 24);
    let g = app.game();
    let me = g.player_pos();
    // The furthest cell that is visible, walkable and has a known route.
    let flow = path::flow_map(g.map.w(), g.map.h(), &[me], |p| {
        g.map.is_seen(p) && g.map.passable(p)
    });
    let target = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.passable(*p) && flow[*p] != path::UNREACHABLE)
        .max_by_key(|p| flow[*p])
        .unwrap();
    assert!(flow[target] >= 3, "need a target a few steps away");
    assert!(!g.hostile_visible(), "seed 1 starts with nothing in view");

    let (x, y) = screen_pos(&app, target);
    app.input(Input::TapCell { x, y });
    assert!(app.is_travelling());
    for _ in 0..200 {
        app.tick(50);
        if !app.is_travelling() {
            break;
        }
    }
    assert!(!app.is_travelling());
    // Either we arrived, or something hostile came into view and stopped us.
    let g = app.game();
    assert!(g.player_pos() == target || g.hostile_visible());
    assert_ne!(g.player_pos(), me);
}

#[test]
fn tapping_an_adjacent_cell_takes_one_step() {
    let mut app = playing(1);
    frame(&mut app, 45, 30);
    let me = app.game().player_pos();
    let dir = Dir::ALL
        .into_iter()
        .find(|d| app.game().map.passable(me.step(*d)))
        .unwrap();
    let (x, y) = screen_pos(&app, me.step(dir));
    app.input(Input::TapCell { x, y });
    assert_eq!(app.game().player_pos(), me.step(dir));
    assert!(!app.is_travelling());

    // Tapping yourself waits.
    frame(&mut app, 45, 30);
    let tick = app.game().tick;
    let (x, y) = screen_pos(&app, app.game().player_pos());
    app.input(Input::TapCell { x, y });
    assert_eq!(app.game().tick, tick + 1);
}

#[test]
fn tapping_unknown_or_solid_cells_does_nothing() {
    let mut app = playing(1);
    frame(&mut app, 80, 24);
    let g = app.game();
    let view = app.map_view.unwrap();
    let before = g.state_hash();
    // Every on-screen cell that is unseen or impassable, and not adjacent.
    let mut taps = Vec::new();
    for sy in 0..view.area.height {
        for sx in 0..view.area.width {
            let cell = Pos::new(view.origin.x + i32::from(sx), view.origin.y + i32::from(sy));
            let dead = !g.map.is_seen(cell) || !g.map.passable(cell);
            if dead && cell.cheb(g.player_pos()) > 1 {
                taps.push((view.area.x + sx, view.area.y + sy));
            }
        }
    }
    assert!(taps.len() > 50);
    for (x, y) in taps {
        app.input(Input::TapCell { x, y });
        assert!(!app.is_travelling());
    }
    assert_eq!(app.game().state_hash(), before);
}

#[test]
fn quit_needs_confirmation_and_escape_keeps_playing() {
    let mut app = playing(1);
    app.input(Input::Quit);
    assert_eq!(app.overlay(), Some(Overlay::ConfirmQuit));
    assert!(frame(&mut app, 80, 24).contains("Abandon this run?"));
    app.input(Input::Cancel);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));

    app.input(Input::Quit);
    app.input(Input::Confirm);
    assert_eq!(app.screen(), Screen::Title);
    assert!(!app.should_quit());
    app.input(Input::Quit);
    assert!(app.should_quit());
}

#[test]
fn help_overlay_opens_and_any_key_closes_it() {
    let mut app = playing(1);
    app.input(Input::Help);
    for (w, h) in [(80, 24), (45, 30)] {
        let text = frame(&mut app, w, h);
        assert!(text.contains("man notsyncing"), "{text}");
        assert!(
            text.contains("RES is your health and your OOM score."),
            "{text}"
        );
    }
    let tick = app.game().tick;
    app.input(Input::Wait);
    assert_eq!(app.overlay(), None);
    assert_eq!(
        app.game().tick,
        tick,
        "the key that closes help must not also act"
    );

    // A key with no binding closes it too, and does nothing else.
    app.input(Input::Help);
    app.input(Input::Other);
    assert_eq!(app.overlay(), None);
    let before = app.game().state_hash();
    app.input(Input::Other);
    assert_eq!(app.game().state_hash(), before);
}

/// Walks into every hostile until the run ends.
fn play_until_over(app: &mut App) {
    for _ in 0..20_000 {
        if app.game().is_over() {
            return;
        }
        let g = app.game();
        let me = g.player_pos();
        let foes: Vec<Pos> = g
            .entities
            .iter()
            .filter(|e| !e.is_player())
            .map(|e| e.pos)
            .collect();
        let input = if let Some(f) = foes.iter().find(|f| f.cheb(me) == 1) {
            Input::Move(me.dir_to(*f).unwrap())
        } else {
            let flow = path::flow_map(g.map.w(), g.map.h(), &foes, |p| g.map.passable(p));
            match path::downhill(&flow, me, |_| true) {
                Some(next) => Input::Move(me.dir_to(next).unwrap()),
                None => Input::Wait,
            }
        };
        app.input(input);
    }
    panic!("run did not end");
}

#[test]
fn death_shows_the_panic_screen_and_restart_uses_a_new_seed() {
    // Find a seed where hunting every hostile gets the player killed.
    let mut app = (1..60u64)
        .find_map(|seed| {
            let mut app = playing(seed);
            play_until_over(&mut app);
            matches!(app.game().state, RunState::Dead { .. }).then_some(app)
        })
        .expect("some seed ends in death");
    assert_eq!(app.screen(), Screen::Dead);
    let first_seed = app.game().seed;
    for (w, h) in [(80, 24), (45, 30)] {
        let text = frame(&mut app, w, h);
        let cause = match app.game().state {
            RunState::Dead {
                by: Kind::OomKiller,
            } => "Out of memory: Killed process 4242 (sh)",
            _ => "sh[4242]: segfault at 0, terminated",
        };
        for needle in [
            "Kernel panic - not syncing",
            cause,
            "reaped",
            "reclaimed",
            "end trace",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in\n{text}");
        }
    }

    // An immediate tap is ignored; a later one starts a new run.
    app.input(Input::TapCell { x: 1, y: 1 });
    assert_eq!(app.screen(), Screen::Dead);
    app.tick(1000);
    app.input(Input::TapCell { x: 1, y: 1 });
    assert_eq!(app.screen(), Screen::Play);
    assert_ne!(app.game().seed, first_seed);
    assert_eq!(app.game().tick, 0);
}

#[test]
fn fork_key_puts_a_child_on_the_map() {
    let mut app = playing(1);
    frame(&mut app, 80, 24);
    assert_eq!(Input::from_char('d'), Some(Input::Ability(3)));

    app.input(Input::from_char('f').unwrap());
    assert_eq!(app.game().children().count(), 1);
    assert_eq!(app.game().player().rss, 36);
    let text = frame(&mut app, 80, 24);
    assert_eq!(text.matches('&').count(), 1, "{text}");
    assert!(text.contains("fork: child sh["), "{text}");

    // The child is itself a process that kill can be aimed at.
    let tick = app.game().tick;
    app.input(Input::from_char('x').unwrap());
    assert!(matches!(
        app.mode(),
        Mode::Target {
            sys: Syscall::Kill,
            ..
        }
    ));
    app.input(Input::Cancel);
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().tick, tick);
}

#[test]
fn kill_with_nothing_in_range_is_refused_politely() {
    let mut app = playing(1);
    assert!(!app.game().hostile_visible());
    app.input(Input::from_char('x').unwrap());
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().tick, 0);
    assert!(frame(&mut app, 80, 24).contains("kill: nothing in range"));
}

#[test]
fn aiming_mmap_with_the_cursor_and_firing() {
    let mut app = playing(1);
    frame(&mut app, 80, 24);
    app.input(Input::from_char('m').unwrap());
    let Mode::Target { sys, cursor } = app.mode() else {
        panic!("not aiming")
    };
    assert_eq!(sys, Syscall::Mmap);
    let targets = app.game().targets(Syscall::Mmap);
    assert_eq!(
        cursor, targets[0],
        "the cursor starts on the nearest target"
    );
    assert_eq!(app.game().map.tiles[cursor], Tile::Wall);

    // Tab walks through the targets and wraps around.
    app.input(Input::NextPanel);
    assert_eq!(
        app.mode(),
        Mode::Target {
            sys,
            cursor: targets[1]
        }
    );
    for _ in 1..targets.len() {
        app.input(Input::NextPanel);
    }
    assert_eq!(app.mode(), Mode::Target { sys, cursor });

    // Movement keys move the cursor, not the player, and it cannot leave reach.
    let me = app.game().player_pos();
    for _ in 0..10 {
        app.input(Input::Move(Dir::W));
    }
    let Mode::Target { cursor: moved, .. } = app.mode() else {
        panic!()
    };
    assert_eq!(app.game().player_pos(), me);
    assert_eq!(app.game().tick, 0);
    assert_eq!(moved.x, (me.x - Syscall::Mmap.range()).max(0));

    // Firing at something that cannot be mapped is refused and keeps the cursor.
    let floor = Dir::ALL
        .into_iter()
        .map(|d| me.step(d))
        .find(|p| app.game().map.passable(*p))
        .unwrap();
    frame(&mut app, 80, 24);
    let (x, y) = screen_pos(&app, floor);
    app.input(Input::TapCell { x, y });
    assert_eq!(app.mode(), Mode::Target { sys, cursor: floor });
    assert_eq!(app.game().tick, 0);
    assert!(frame(&mut app, 80, 24).contains("mmap: Invalid argument (EINVAL)"));

    // Tapping a real target fires at once and leaves aiming.
    let (x, y) = screen_pos(&app, cursor);
    app.input(Input::TapCell { x, y });
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().map.tiles[cursor], Tile::Floor);
    assert_eq!(app.game().tick, 1);
    assert_eq!(app.game().cpu, 12 - 4);
}

#[test]
fn pressing_the_key_twice_fires_at_the_suggested_target() {
    let mut app = playing(1);
    app.input(Input::from_char('m').unwrap());
    let Mode::Target { cursor, .. } = app.mode() else {
        panic!()
    };
    app.input(Input::from_char('m').unwrap());
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().map.tiles[cursor], Tile::Floor);
    // A different syscall key switches what is being aimed.
    app.input(Input::from_char('m').unwrap());
    app.input(Input::from_char('d').unwrap());
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().player().rss, 36);
}

/// Waits until the OOM killer shows up, on a seed where the player lives
/// that long.
fn wait_for_the_oom_killer() -> App {
    (1..40u64)
        .find_map(|seed| {
            let mut app = playing(seed);
            for _ in 0..400 {
                if app.game().oom_killer().is_some() {
                    return Some(app);
                }
                if app.game().is_over() {
                    return None;
                }
                app.input(Input::Wait);
            }
            None
        })
        .expect("some seed reaches the OOM killer by waiting")
}

#[test]
fn the_oom_killer_is_announced_everywhere() {
    let mut app = wait_for_the_oom_killer();
    assert_eq!(app.screen(), Screen::Play);
    let target = app.game().oom_target().unwrap();
    let hunted = if target.is_player() {
        "K hunting you".to_string()
    } else {
        format!("K hunting {}[{}]", target.comm(), target.pid)
    };
    app.tick(5000);

    let text = frame(&mut app, 80, 24);
    for needle in [hunted.as_str(), "71 oom_kill", "invoked oom-killer"] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    // It is drawn on the map wherever it is, seen or not.
    let killer = app.game().oom_killer().unwrap().pos;
    let view = app.map_view.unwrap();
    let on_screen = killer.x >= view.origin.x
        && killer.y >= view.origin.y
        && killer.x < view.origin.x + i32::from(view.area.width)
        && killer.y < view.origin.y + i32::from(view.area.height);
    if on_screen {
        let (x, y) = screen_pos(&app, killer);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        app.render(buf.area, &mut buf);
        assert_eq!(buf[(x, y)].symbol(), "K");
    }
    let text = frame(&mut app, 45, 30);
    assert!(text.contains(&hunted), "{text}");
}

#[test]
fn the_oom_target_is_marked_in_top() {
    let mut app = playing(1);
    let text = frame(&mut app, 80, 24);
    // Alone in view, the player is the biggest process.
    assert!(text.contains("\u{25ba}4242 sh"), "{text}");
    assert_eq!(app.game().oom_target().map(|e| e.kind), Some(Kind::Player));
}

#[test]
fn reclaimed_ground_dissolves_and_then_shows_as_void() {
    // Walk towards the exit until kswapd has eaten some of what is behind.
    let mut app = (1..40u64)
        .find_map(|seed| {
            let mut app = playing(seed);
            for _ in 0..600 {
                if app.game().stats.reclaimed > 20 && app.is_animating() {
                    return Some(app);
                }
                if app.game().is_over() {
                    return None;
                }
                let g = app.game();
                let me = g.player_pos();
                let flow =
                    path::flow_map(g.map.w(), g.map.h(), &[g.map.exit], |p| g.map.passable(p));
                let step = path::downhill(&flow, me, |p| g.entity_at(p).is_none())
                    .filter(|_| !g.on_exit());
                app.input(match step {
                    Some(next) => Input::Move(me.dir_to(next).unwrap()),
                    None => Input::Wait,
                });
            }
            None
        })
        .expect("some seed sees reclaim");
    // Big enough to show the whole map, so nothing is off screen.
    let dissolving = frame(&mut app, 120, 44);
    assert!(
        dissolving.contains('\u{2592}'),
        "no dissolve drawn:\n{dissolving}"
    );
    app.tick(5000);
    assert!(!app.is_animating());
    let settled = frame(&mut app, 120, 44);
    assert!(settled.contains('\u{2591}'), "no void drawn:\n{settled}");
    assert!(
        !settled.contains('\u{2592}'),
        "dissolve should have finished:\n{settled}"
    );
}
