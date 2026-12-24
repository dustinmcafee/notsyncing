use crate::{App, Input, Overlay, Screen, buffer_text};
use notsyncing_core::{Dir, Pos, RunState, path};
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
        " 4242 sh",
        "Mem[",
        "find the exit",
        "depth 1/3",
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
    assert!(text.contains(" dmesg  top "), "{text}");
    assert!(text.contains("find the exit"), "{text}");
    assert!(!text.contains("PID COMM"), "{text}");

    app.input(Input::NextPanel);
    let text = frame(&mut app, 45, 30);
    assert!(text.contains("PID COMM"), "{text}");
    assert!(text.contains(" 4242 sh"), "{text}");
    assert!(!text.contains("find the exit"), "{text}");

    // Tapping the tab bar switches back.
    let tabs = app.tabs_area.unwrap();
    app.input(Input::TapCell {
        x: tabs.x + 1,
        y: tabs.y,
    });
    assert!(frame(&mut app, 45, 30).contains("find the exit"));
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
        assert!(text.contains("Your memory (RES) is your health."), "{text}");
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
        for needle in [
            "Kernel panic - not syncing",
            "Killed process 4242 (sh)",
            "reaped",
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
