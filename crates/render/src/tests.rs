use crate::Renderer;
use notsyncing_core::bot::Bot;
use notsyncing_core::{Dir, Pos, Syscall};
use notsyncing_ui::{App, AppConfig, Input, Profile, Screen, ThemeId};

fn new_app(seed: u64) -> App {
    App::new(AppConfig {
        seed,
        today: 20_811,
        profile: None,
    })
}

fn playing(seed: u64) -> App {
    let mut app = new_app(seed);
    app.input(Input::Confirm);
    assert_eq!(app.screen(), Screen::Play);
    app
}

fn frame(r: &mut Renderer, app: &App, w: u32, h: u32) -> Vec<u8> {
    r.draw(app, w, h);
    assert_eq!(r.size(), (w, h));
    assert_eq!(r.rgba().len(), (w * h * 4) as usize);
    r.rgba().to_vec()
}

/// How many distinct colours a frame has: a blank or broken frame has few.
fn colours(rgba: &[u8]) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    for px in rgba.chunks_exact(4).step_by(7) {
        seen.insert([px[0], px[1], px[2]]);
    }
    seen.len()
}

/// The first hit region that does `input`, as its centre point.
fn centre_of(r: &Renderer, input: Input) -> (f32, f32) {
    let (area, _) = r
        .hits
        .iter()
        .find(|(_, i)| *i == input)
        .unwrap_or_else(|| panic!("nothing does {input:?}"));
    (area.cx(), area.cy())
}

fn click(r: &Renderer, app: &mut App, input: Input) {
    let (x, y) = centre_of(r, input);
    let hit = r.input_at(x, y).expect("a hit");
    assert_eq!(hit, input);
    app.input(hit);
}

fn finish(app: &mut App) {
    let bot = Bot { explore: 0 };
    for _ in 0..60_000 {
        if app.game().is_over() {
            return;
        }
        let action = bot.choose(app.game());
        app.perform(action);
    }
    panic!("run did not end");
}

const SIZES: [(u32, u32); 7] = [
    (1280, 800),
    (1920, 1080),
    (800, 600),
    (640, 480),
    (540, 1100),
    (360, 760),
    (2560, 1440),
];

#[test]
fn every_screen_draws_at_every_size() {
    let mut r = Renderer::new();
    let mut app = new_app(3);
    let draw_all = |r: &mut Renderer, app: &App, what: &str| {
        for (w, h) in SIZES {
            let rgba = frame(r, app, w, h);
            assert!(colours(&rgba) > 12, "{what} at {w}x{h} looks blank");
        }
    };
    draw_all(&mut r, &app, "title");
    for (pick, what) in [
        (2u16, "classes"),
        (3, "codex"),
        (4, "history"),
        (5, "settings"),
    ] {
        app.input(Input::Pick(pick));
        draw_all(&mut r, &app, what);
        app.input(Input::Cancel);
    }
    app.input(Input::Pick(0));
    for panel in 0..3 {
        app.input(Input::Tab(panel));
        draw_all(&mut r, &app, "play");
    }
    for open in [
        Input::Help,
        Input::Sheet,
        Input::Quit,
        Input::Sys(Syscall::Mmap),
    ] {
        app.input(open);
        draw_all(&mut r, &app, "overlay");
        app.input(Input::Cancel);
    }
    finish(&mut app);
    assert_eq!(app.screen(), Screen::End);
    draw_all(&mut r, &app, "end");
    app.input(Input::Cancel);
    app.input(Input::Pick(4));
    draw_all(&mut r, &app, "history with a run");

    // Too small to be useful: it says so rather than drawing nonsense.
    let tiny = frame(&mut r, &app, 200, 120);
    assert!(colours(&tiny) < 40);
    frame(&mut r, &app, 1, 1);
}

#[test]
fn every_region_and_class_draws() {
    let mut r = Renderer::new();
    for class in notsyncing_core::Class::ALL {
        let mut profile = Profile::default();
        profile.unlocked.insert(class);
        profile.class = class;
        let mut app = App::new(AppConfig {
            seed: 5,
            today: 1,
            profile: Some(profile.to_json()),
        });
        app.input(Input::Confirm);
        // Play a while so that there are processes, effects and reclaim on
        // screen, wherever the bot has got to.
        let bot = Bot { explore: 50 };
        for step in 0..400 {
            if app.game().is_over() {
                break;
            }
            let action = bot.choose(app.game());
            app.perform(action);
            if step % 40 == 0 {
                r.update(&app, 16);
                let rgba = frame(&mut r, &app, 1024, 640);
                assert!(colours(&rgba) > 30);
            }
        }
    }
}

#[test]
fn the_same_state_and_time_draw_the_same_pixels() {
    let app = playing(3);
    let (mut a, mut b) = (Renderer::new(), Renderer::new());
    for r in [&mut a, &mut b] {
        r.update(&app, 400);
    }
    assert_eq!(frame(&mut a, &app, 960, 600), frame(&mut b, &app, 960, 600));
    // Time moves things: on the title screen, a later frame differs.
    let title = new_app(3);
    b.update(&title, 700);
    assert_ne!(
        frame(&mut a, &title, 960, 600),
        frame(&mut b, &title, 960, 600)
    );
}

#[test]
fn themes_recolour_the_whole_frame() {
    let mut r = Renderer::new();
    let mut frames = Vec::new();
    for theme in ThemeId::ALL {
        let profile = Profile {
            theme,
            ..Profile::default()
        };
        let mut app = App::new(AppConfig {
            seed: 3,
            today: 1,
            profile: Some(profile.to_json()),
        });
        app.input(Input::Confirm);
        frames.push(frame(&mut r, &app, 800, 500));
    }
    for i in 0..frames.len() {
        for j in i + 1..frames.len() {
            assert_ne!(frames[i], frames[j]);
        }
    }
}

#[test]
fn the_title_menu_is_clickable() {
    let mut r = Renderer::new();
    let mut app = new_app(3);
    frame(&mut r, &app, 1280, 800);
    click(&r, &mut app, Input::Pick(3));
    assert_eq!(app.screen(), Screen::Codex);
    frame(&mut r, &app, 1280, 800);
    click(&r, &mut app, Input::Tab(1));
    frame(&mut r, &app, 1280, 800);
    click(&r, &mut app, Input::Cancel);
    assert_eq!(app.screen(), Screen::Title);
    frame(&mut r, &app, 540, 1100);
    click(&r, &mut app, Input::Pick(0));
    assert_eq!(app.screen(), Screen::Play);
}

#[test]
fn clicking_the_map_gives_the_cell_under_the_pointer() {
    let mut r = Renderer::new();
    let mut app = playing(3);
    app.game();
    for (w, h) in [(1280, 800), (540, 1100)] {
        r.update(&app, 2000);
        frame(&mut r, &app, w, h);
        let geom = r.map.expect("the map was drawn");
        let me = app.game().player_pos();
        // Every cell near the player maps back to itself.
        for dy in -3..=3 {
            for dx in -3..=3 {
                let cell = Pos::new(me.x + dx, me.y + dy);
                let (px, py) = geom.centre(cell.x as f32, cell.y as f32);
                if geom.area.contains(px, py) && !r.hits.iter().any(|(a, _)| a.contains(px, py)) {
                    assert_eq!(
                        r.input_at(px, py),
                        Some(Input::MapCell {
                            x: cell.x,
                            y: cell.y
                        }),
                        "{w}x{h}"
                    );
                }
            }
        }
    }
    // Clicking a neighbouring floor cell walks there.
    let me = app.game().player_pos();
    let dir = Dir::ALL
        .into_iter()
        .find(|d| {
            app.game().map.passable(me.step(*d)) && app.game().entity_at(me.step(*d)).is_none()
        })
        .unwrap();
    let to = me.step(dir);
    let geom = r.map.unwrap();
    let (px, py) = geom.centre(to.x as f32, to.y as f32);
    let input = r.input_at(px, py).unwrap();
    app.input(input);
    assert_eq!(app.game().player_pos(), to);
}

#[test]
fn syscalls_and_file_descriptors_are_clickable() {
    let mut r = Renderer::new();
    for (w, h, tab) in [(1280, 800, None), (540, 1100, Some(2u8))] {
        let mut app = playing(3);
        if let Some(tab) = tab {
            app.input(Input::Tab(tab));
        }
        frame(&mut r, &app, w, h);
        click(&r, &mut app, Input::Sys(Syscall::Madvise));
        assert_eq!(app.game().player().rss, 36, "{w}x{h}");
        frame(&mut r, &app, w, h);
        click(&r, &mut app, Input::Sys(Syscall::Mmap));
        assert!(app.aim().is_some(), "{w}x{h}");
        app.input(Input::Cancel);
        frame(&mut r, &app, w, h);
        assert!(r.hits.iter().any(|(_, i)| *i == Input::Fd(0)));
        click(&r, &mut app, Input::Sheet);
        assert!(app.overlay().is_some());
    }
}

#[test]
fn movement_is_smoothed_and_then_comes_to_rest() {
    let mut r = Renderer::new();
    let mut app = playing(3);
    r.update(&app, 16);
    assert!(!r.is_settling(&app));
    let me = app.game().player_pos();
    let dir = Dir::ALL
        .into_iter()
        .find(|d| {
            app.game().map.passable(me.step(*d)) && app.game().entity_at(me.step(*d)).is_none()
        })
        .unwrap();
    app.input(Input::Move(dir));
    let pid = app.game().player;
    r.update(&app, 16);
    assert!(r.is_settling(&app), "it should still be on its way");
    let mid = r.actor_pos(&app, pid);
    let (from, to) = (me, me.step(dir));
    let along =
        |v: f32, a: i32, b: i32| (a.min(b) as f32 - 0.001..=a.max(b) as f32 + 0.001).contains(&v);
    assert!(
        along(mid.0, from.x, to.x) && along(mid.1, from.y, to.y),
        "{mid:?}"
    );
    assert_ne!(mid, (to.x as f32, to.y as f32));
    for _ in 0..60 {
        r.update(&app, 16);
    }
    assert!(!r.is_settling(&app));

    // A new floor starts with everything already in place.
    let mut other = playing(4);
    other.input(Input::Wait);
    r.update(&other, 16);
    assert!(!r.is_settling(&other));
}

#[test]
fn drawing_a_frame_is_fast_enough_to_animate() {
    let mut r = Renderer::new();
    let app = playing(3);
    r.update(&app, 16);
    frame(&mut r, &app, 1280, 800);
    let start = std::time::Instant::now();
    let frames = 10;
    for _ in 0..frames {
        r.update(&app, 16);
        r.draw(&app, 1280, 800);
    }
    let per_frame = start.elapsed() / frames;
    // Generous, because tests run unoptimised and on shared machines; the
    // release build is several times faster.
    assert!(per_frame.as_millis() < 900, "{per_frame:?} per frame");
}

#[test]
fn the_map_button_explores_stops_and_takes_the_exit() {
    let mut r = Renderer::new();
    for (w, h) in [(1280, 800), (540, 1100)] {
        let mut app = playing(3);
        r.update(&app, 2000);
        frame(&mut r, &app, w, h);
        // It sits on the map, and wins over the cell underneath it.
        let geom = r.map.expect("the map was drawn");
        let (x, y) = centre_of(&r, Input::Explore);
        assert!(geom.area.contains(x, y));
        click(&r, &mut app, Input::Explore);
        assert!(app.is_exploring());

        // While it walks, the same button stops it, and only stops it.
        frame(&mut r, &app, w, h);
        let (bx, by) = centre_of(&r, Input::StopWalk);
        assert!(
            by == y && (bx - x).abs() < 40.0,
            "it is the same button, in the same corner"
        );
        click(&r, &mut app, Input::StopWalk);
        assert!(!app.is_exploring());
        assert_eq!(app.overlay(), None);

        // Standing on the exit, it is the way down.
        let bot = Bot { explore: 0 };
        for _ in 0..2000 {
            if app.game().on_exit() || app.game().is_over() {
                break;
            }
            let action = bot.choose(app.game());
            app.perform(action);
        }
        assert!(
            app.game().on_exit() && !app.game().is_over(),
            "the bot reaches the first exit on this seed"
        );
        frame(&mut r, &app, w, h);
        click(&r, &mut app, Input::Descend);
        assert_eq!(app.game().depth, 2);
    }
}

#[test]
fn the_map_button_is_not_drawn_while_aiming() {
    let mut r = Renderer::new();
    let mut app = playing(3);
    frame(&mut r, &app, 1280, 800);
    assert!(r.hits.iter().any(|(_, i)| *i == Input::Explore));
    app.input(Input::Sys(notsyncing_core::Syscall::Mmap));
    assert!(app.aim().is_some(), "mmap has something in reach to aim at");
    frame(&mut r, &app, 1280, 800);
    assert!(!r.hits.iter().any(|(_, i)| *i == Input::Explore));
}

#[test]
fn the_menu_hint_is_only_offered_where_escape_opens_the_menu() {
    let mut r = Renderer::new();
    let mut app = playing(3);
    frame(&mut r, &app, 1280, 800);
    let in_play = r.hits.iter().filter(|(_, i)| *i == Input::Cancel).count();
    assert_eq!(in_play, 1, "the hint beside the log");
    // After the run, Escape leaves the screen: the only thing offering it is
    // the summary's own button.
    finish(&mut app);
    assert_eq!(app.screen(), Screen::End);
    frame(&mut r, &app, 1280, 800);
    let at_end = r.hits.iter().filter(|(_, i)| *i == Input::Cancel).count();
    assert_eq!(at_end, 1, "the summary's button, and no menu hint");
}

#[test]
fn the_pause_menu_is_clickable_and_covers_what_is_under_it() {
    let mut r = Renderer::new();
    for (w, h) in [(1280, 800), (540, 1100)] {
        let mut app = playing(3);
        frame(&mut r, &app, w, h);
        // The hint beside the log opens it, for a mouse or a thumb.
        click(&r, &mut app, Input::Cancel);
        assert_eq!(app.overlay(), Some(notsyncing_ui::Overlay::Pause));
        let before = frame(&mut r, &app, w, h);
        // Its eight rows, over one hit the size of the window that closes it.
        assert_eq!(r.hits.len(), 9);
        assert_eq!(r.hits[0].1, Input::Cancel);
        assert!(r.hits[1..].iter().all(|(_, i)| matches!(i, Input::Pick(_))));

        // Changing the theme from here recolours the frame at once.
        click(&r, &mut app, Input::Pick(3));
        assert_eq!(app.overlay(), Some(notsyncing_ui::Overlay::Pause));
        assert_ne!(frame(&mut r, &app, w, h), before);

        // A click anywhere off the menu resumes: over the map, and over the
        // panels beside it too.
        for (x, y) in [
            (2.0, h as f32 / 2.0),
            (w as f32 - 3.0, 3.0),
            (w as f32 - 3.0, h as f32 - 3.0),
        ] {
            if app.overlay().is_none() {
                app.input(Input::Cancel);
            }
            assert_eq!(app.overlay(), Some(notsyncing_ui::Overlay::Pause));
            frame(&mut r, &app, w, h);
            assert_eq!(r.input_at(x, y), Some(Input::Cancel), "at {x},{y}");
            app.input(r.input_at(x, y).unwrap());
            assert_eq!(app.overlay(), None, "at {x},{y}");
        }
        assert_eq!(app.overlay(), None);
        assert_eq!(app.screen(), Screen::Play);
    }
}
