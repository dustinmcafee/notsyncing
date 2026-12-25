use crate::app::{Aim, EffectKind, TITLE_ITEMS, TitleItem};
use crate::{
    App, AppConfig, Cue, Input, Mode, Mood, Overlay, Panel, Profile, Screen, Sound, ThemeId, Tip,
    buffer_text, daily_seed,
};
use notsyncing_core::bot::Bot;
use notsyncing_core::content::{CPU_MAX, FD_SLOTS};
use notsyncing_core::{
    Action, Class, Dir, Ending, Entity, FdItem, Game, Kind, Loot, Perk, Pickup, Pos, Region,
    Replay, Rules, RunState, Syscall, Tile, path,
};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

const TODAY: u32 = 20_811; // 2026-12-24

fn new_app(seed: u64) -> App {
    App::new(AppConfig {
        seed,
        today: TODAY,
        profile: None,
    })
}

fn app_with(seed: u64, profile: &Profile) -> App {
    App::new(AppConfig {
        seed,
        today: TODAY,
        profile: Some(profile.to_json()),
    })
}

fn draw(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
    app.render(buf.area, &mut buf);
    buf
}

fn frame(app: &mut App, w: u16, h: u16) -> String {
    buffer_text(&draw(app, w, h))
}

fn playing(seed: u64) -> App {
    let mut app = new_app(seed);
    app.input(Input::Confirm);
    assert_eq!(app.screen(), Screen::Play);
    app
}

/// A run with nothing hostile on the floor, for tests about the interface.
fn quiet(seed: u64) -> App {
    let mut app = playing(seed);
    app.game.entities.retain(|e| e.is_player());
    app
}

fn key(app: &mut App, c: char) {
    app.input(Input::from_char(c).unwrap_or_else(|| panic!("no binding for {c}")));
}

/// Screen coordinates of a map cell in the most recently drawn frame.
fn screen_pos(app: &App, cell: Pos) -> (u16, u16) {
    let view = app.map_view.expect("map was drawn");
    (
        view.area.x + (cell.x - view.origin.x) as u16,
        view.area.y + (cell.y - view.origin.y) as u16,
    )
}

/// Taps the first region registered for `input` in the last frame.
fn tap_on(app: &mut App, input: Input) {
    let (rect, _) = *app
        .hits
        .iter()
        .find(|(_, i)| *i == input)
        .unwrap_or_else(|| panic!("nothing on screen does {input:?}"));
    app.input(Input::TapCell {
        x: rect.x,
        y: rect.y,
    });
}

fn open_neighbour(app: &App) -> Dir {
    let g = app.game();
    let me = g.player_pos();
    Dir::ALL
        .into_iter()
        .find(|d| g.map.passable(me.step(*d)) && g.entity_at(me.step(*d)).is_none())
        .expect("somewhere to step")
}

fn select_title(app: &mut App, item: TitleItem) {
    let i = TITLE_ITEMS.iter().position(|t| *t == item).unwrap();
    app.input(Input::Pick(i as u16));
}

/// Plays the current run to its end with the built-in bot.
fn finish(app: &mut App) {
    let bot = Bot { explore: 0 };
    for _ in 0..60_000 {
        if app.game().is_over() {
            return;
        }
        let action = bot.choose(app.game());
        app.act(action);
    }
    panic!("run did not end");
}

// ---- title and menus -------------------------------------------------------

#[test]
fn title_shows_logo_menu_and_seed() {
    let mut app = new_app(0xABCD);
    for (w, h) in [(80, 24), (45, 30), (120, 40)] {
        let text = frame(&mut app, w, h);
        for needle in [
            "Kernel panic -",
            "█▄ █ █▀█ ▀█▀",
            "> exec",
            "daily",
            "class",
            "man",
            "history",
            "settings",
            "exit",
            "2026-12-24",
        ] {
            assert!(
                text.contains(needle),
                "{w}x{h}: missing {needle:?} in\n{text}"
            );
        }
    }
    assert!(frame(&mut app, 80, 24).contains("next seed 0x000000000000abcd"));
}

#[test]
fn the_title_menu_moves_wraps_and_activates() {
    let mut app = new_app(1);
    assert_eq!(app.menu, 0);
    app.input(Input::Move(Dir::N));
    assert_eq!(
        app.menu,
        TITLE_ITEMS.len() - 1,
        "up from the top wraps to the bottom"
    );
    app.input(Input::Move(Dir::S));
    app.input(Input::Move(Dir::S));
    assert_eq!(TITLE_ITEMS[app.menu], TitleItem::Daily);

    // Each entry leads where it says.
    for (item, screen) in [
        (TitleItem::Class, Screen::Classes),
        (TitleItem::Codex, Screen::Codex),
        (TitleItem::History, Screen::History),
        (TitleItem::Settings, Screen::Settings),
    ] {
        select_title(&mut app, item);
        assert_eq!(app.screen(), screen);
        assert!(!frame(&mut app, 80, 24).is_empty());
        app.input(Input::Cancel);
        assert_eq!(app.screen(), Screen::Title);
    }
    // Tapping a row works like choosing it.
    frame(&mut app, 80, 24);
    tap_on(&mut app, Input::Pick(3));
    assert_eq!(app.screen(), Screen::Codex);
    app.input(Input::Cancel);

    select_title(&mut app, TitleItem::Quit);
    assert!(app.should_quit());
}

#[test]
fn only_unlocked_classes_can_be_chosen() {
    let mut app = new_app(1);
    select_title(&mut app, TitleItem::Class);
    let text = frame(&mut app, 80, 24);
    for needle in [
        "sh", "sshd", "crond", "python3", "cargo", "kworker", "locked", "current",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    assert!(text.contains("A shell. Nothing special"), "{text}");

    // Moving the cursor shows the other classes; locked ones say how to unlock.
    app.input(Input::Move(Dir::S));
    let text = frame(&mut app, 80, 24);
    assert!(text.contains("To unlock: Reach depth 3."), "{text}");
    app.input(Input::Confirm);
    assert_eq!(
        app.screen(),
        Screen::Classes,
        "a locked class cannot be chosen"
    );
    assert_eq!(app.profile().class, Class::Sh);

    let mut profile = Profile::default();
    profile.unlocked.insert(Class::Rust);
    let mut app = app_with(1, &profile);
    select_title(&mut app, TitleItem::Class);
    let rust = Class::ALL.iter().position(|c| *c == Class::Rust).unwrap();
    app.input(Input::Pick(rust as u16));
    assert_eq!(app.screen(), Screen::Title);
    assert_eq!(app.profile().class, Class::Rust);
    assert!(
        app.take_save()
            .is_some_and(|json| json.contains("\"Rust\""))
    );
    assert!(frame(&mut app, 80, 24).contains("start a run as cargo"));
    assert_eq!(
        TITLE_ITEMS[app.menu],
        TitleItem::Class,
        "the cursor stays on the entry just left"
    );
    select_title(&mut app, TitleItem::Run);
    assert_eq!(app.game().class, Class::Rust);
    assert!(frame(&mut app, 80, 24).contains("4242 cargo"));
}

#[test]
fn the_codex_hides_what_has_not_been_met() {
    let mut app = new_app(1);
    select_title(&mut app, TitleItem::Codex);
    let text = frame(&mut app, 80, 24);
    assert!(text.contains("man: 0 of 49"), "{text}");
    assert!(
        text.contains("???") && text.contains("Not met yet"),
        "{text}"
    );
    assert!(!text.contains("memory leak"), "{text}");
    app.input(Input::Cancel);

    // Starting a run teaches the kit and shows the first region.
    select_title(&mut app, TitleItem::Run);
    app.input(Input::Quit);
    app.input(Input::Confirm);
    assert_eq!(app.screen(), Screen::Title);
    select_title(&mut app, TitleItem::Codex);
    app.input(Input::Tab(1));
    let text = frame(&mut app, 80, 24);
    assert!(text.contains("fork") && text.contains("FORK"), "{text}");
    assert!(text.contains("Split off a child"), "{text}");
    assert!(
        text.contains("???"),
        "the calls not yet learned stay hidden:\n{text}"
    );

    // Sections cycle in both directions and rows move within one.
    app.input(Input::Move(Dir::E));
    assert_eq!(app.codex_tab, 2);
    app.input(Input::Move(Dir::W));
    app.input(Input::Move(Dir::W));
    assert_eq!(app.codex_tab, 0);
    app.input(Input::Move(Dir::N));
    assert_eq!(app.codex_row, Kind::CODEX.len() - 1);
    app.input(Input::Tab(4));
    let text = frame(&mut app, 45, 30);
    assert!(
        text.contains("Userland Heap") && text.contains("Caves of whatever malloc"),
        "{text}"
    );
}

#[test]
fn settings_change_and_are_saved() {
    let mut app = new_app(1);
    assert!(
        app.take_save().is_none(),
        "nothing to save before anything changes"
    );
    select_title(&mut app, TitleItem::Settings);
    let before = draw(&mut app, 80, 24);
    assert!(buffer_text(&before).contains("tokyo night"));

    // Sound and music come first.
    assert_eq!((app.profile().sound, app.profile().music), (2, true));
    assert!(buffer_text(&before).contains("medium"));
    app.input(Input::Confirm);
    assert_eq!(app.sound_level(), 3);
    assert!(frame(&mut app, 80, 24).contains("high"));
    app.input(Input::Confirm);
    assert_eq!(app.sound_level(), 0, "it wraps round to off");
    assert!(frame(&mut app, 80, 24).contains("off"));
    app.input(Input::Move(Dir::S));
    app.input(Input::Confirm);
    assert!(!app.music_on());

    app.input(Input::Move(Dir::S));
    app.input(Input::Confirm);
    assert_eq!(app.profile().theme, ThemeId::Amber);
    let after = draw(&mut app, 80, 24);
    assert!(buffer_text(&after).contains("amber crt"));
    assert_ne!(
        before[(1, 1)].bg,
        after[(1, 1)].bg,
        "the background colour should change"
    );

    app.input(Input::Move(Dir::S));
    app.input(Input::Confirm);
    assert!(frame(&mut app, 80, 24).contains("slow"));
    app.input(Input::Move(Dir::S));
    app.input(Input::Confirm);
    assert!(!app.profile().tips_on);

    let saved = app.take_save().expect("changes are saved");
    let restored = Profile::from_json(&saved);
    assert_eq!(restored.theme, ThemeId::Amber);
    assert_eq!((restored.sound, restored.music), (0, false));
    assert_eq!(restored.walk_ms, 90);
    assert!(!restored.tips_on);
    assert!(app.take_save().is_none(), "saved once");

    // Tapping a row changes it too, and "back" goes back.
    frame(&mut app, 80, 24);
    tap_on(&mut app, Input::Pick(2));
    assert_eq!(app.profile().theme, ThemeId::Phosphor);
    tap_on(&mut app, Input::Pick(0));
    assert_eq!(app.sound_level(), 1);
    tap_on(&mut app, Input::Pick(6));
    assert_eq!(app.screen(), Screen::Title);
}

#[test]
fn every_theme_draws_every_screen() {
    for theme in ThemeId::ALL {
        let profile = Profile {
            theme,
            ..Profile::default()
        };
        let mut app = app_with(3, &profile);
        frame(&mut app, 80, 24);
        app.input(Input::Confirm);
        let text = frame(&mut app, 80, 24);
        assert_eq!(text.matches('@').count(), 1, "{theme:?}");
    }
}

// ---- layouts ---------------------------------------------------------------

#[test]
fn wide_layout_shows_map_top_dmesg_and_sys_together() {
    let mut app = playing(1);
    let text = frame(&mut app, 80, 24);
    assert_eq!(text.matches('@').count(), 1, "{text}");
    for needle in [
        " top ",
        " dmesg ",
        " sys ",
        "PID COMM",
        "4242 sh",
        "Mem[",
        "Prs[",
        "CPU[",
        "d1/8",
        "f fork      6",
        "x kill      4",
        "m mmap      2",
        "d madvise   0",
        "3 -",
        "5 -",
        "c status",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    assert_eq!(text.lines().count(), 24);
    // On a bigger terminal there is room for timestamps in the log.
    assert!(frame(&mut app, 140, 40).contains("[    0."));
}

#[test]
fn the_sys_panel_grows_as_calls_are_learned() {
    let mut app = quiet(1);
    let before = frame(&mut app, 80, 30);
    app.game.learned = Syscall::ALL.to_vec();
    let after = frame(&mut app, 80, 30);
    for sys in Syscall::ALL {
        assert!(
            after.contains(&format!("{} {}", sys.key(), sys.name())),
            "missing {} in\n{after}",
            sys.name()
        );
    }
    assert!(!before.contains("ptrace") && after.contains("t ptrace"));
    // Calls that cannot be made right now are still listed.
    assert!(after.contains("w wait"));
}

#[test]
fn compact_layout_switches_panels() {
    let mut app = playing(1);
    let text = frame(&mut app, 45, 30);
    assert_eq!(text.matches('@').count(), 1, "{text}");
    assert!(text.contains(" dmesg  top  sys "), "{text}");
    let pressure = app.game().pressure() / 10;
    assert!(
        text.contains(&format!(" sh 48/48M P{pressure}% C12")),
        "{text}"
    );
    assert!(text.contains("Find the exit"), "{text}");
    assert!(!text.contains("PID COMM"), "{text}");

    app.input(Input::NextPanel);
    let text = frame(&mut app, 45, 30);
    assert_eq!(app.panel(), Panel::Top);
    assert!(
        text.contains("PID COMM") && text.contains("4242 sh"),
        "{text}"
    );

    app.input(Input::NextPanel);
    let text = frame(&mut app, 45, 30);
    assert_eq!(app.panel(), Panel::Sys);
    for needle in ["f fork", "x kill", "m mmap", "d madvise", "3 -"] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }

    // Tapping a tab selects that panel directly; tapping a log moves on.
    tap_on(&mut app, Input::Tab(0));
    assert_eq!(app.panel(), Panel::Dmesg);
    frame(&mut app, 45, 30);
    tap_on(&mut app, Input::NextPanel);
    assert_eq!(app.panel(), Panel::Top);
}

#[test]
fn tapping_the_sys_panel_makes_calls_in_both_layouts() {
    for (w, h) in [(80, 24), (45, 30)] {
        let mut app = quiet(1);
        if w < 72 {
            app.input(Input::Tab(2));
        }
        frame(&mut app, w, h);
        // madvise needs no target: it happens at once.
        tap_on(&mut app, Input::Sys(Syscall::Madvise));
        assert_eq!(app.game().player().rss, 36, "{w}x{h}");
        assert_eq!(app.game().tick, 1);
        // mmap needs one: the tap opens the cursor instead.
        frame(&mut app, w, h);
        tap_on(&mut app, Input::Sys(Syscall::Mmap));
        assert!(app.aiming(Syscall::Mmap), "{w}x{h}");
        assert_eq!(app.game().tick, 1);
        assert!(frame(&mut app, w, h).contains("mmap: aim, Enter fire"));
    }
}

#[test]
fn every_screen_draws_at_any_size_without_panicking() {
    let sizes: Vec<(u16, u16)> = (1..=130)
        .step_by(9)
        .flat_map(|w| (1..=50).step_by(7).map(move |h| (w, h)))
        .collect();
    let mut app = new_app(7);
    let draw_all = |app: &mut App| {
        for &(w, h) in &sizes {
            let text = frame(app, w, h);
            assert_eq!(text.lines().count(), usize::from(h));
        }
    };
    draw_all(&mut app);
    for item in [
        TitleItem::Class,
        TitleItem::Codex,
        TitleItem::History,
        TitleItem::Settings,
    ] {
        select_title(&mut app, item);
        draw_all(&mut app);
        app.input(Input::Cancel);
    }
    select_title(&mut app, TitleItem::Run);
    app.game.learned = Syscall::ALL.to_vec();
    app.game.fds = [Some(FdItem::DevUrandom); FD_SLOTS];
    app.game.perks = Perk::ALL.to_vec();
    for panel in 0..3 {
        app.input(Input::Tab(panel));
        draw_all(&mut app);
    }
    for open in [
        Input::Help,
        Input::Sheet,
        Input::Quit,
        Input::Sys(Syscall::Mmap),
    ] {
        app.input(open);
        draw_all(&mut app);
        app.input(Input::Cancel);
    }
    finish(&mut app);
    assert_eq!(app.screen(), Screen::End);
    draw_all(&mut app);
    assert!(frame(&mut app, 20, 8).contains("needs 32x14"));
}

// ---- moving ----------------------------------------------------------------

#[test]
fn moving_updates_the_map_and_costs_a_tick() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    let me = app.game().player_pos();
    let dir = open_neighbour(&app);
    app.input(Input::Move(dir));
    assert_eq!(app.game().player_pos(), me.step(dir));
    assert_eq!(app.game().tick, 1);
}

#[test]
fn tapping_a_distant_cell_walks_there() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    let g = app.game();
    let me = g.player_pos();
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

    let (x, y) = screen_pos(&app, target);
    app.input(Input::TapCell { x, y });
    assert!(app.is_travelling());
    for _ in 0..200 {
        app.tick(50);
        if !app.is_travelling() {
            break;
        }
    }
    assert_eq!(app.game().player_pos(), target);
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().tick, u32::from(flow[target]));
}

#[test]
fn walking_stops_when_something_hostile_comes_into_view() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    let me = app.game().player_pos();
    let g = app.game();
    let cells: Vec<Pos> = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) >= 5)
        .collect();
    let (target, lurker) = (cells[0], *cells.last().unwrap());
    let (x, y) = screen_pos(&app, target);
    let mut foe = Entity::spawn(9001, Kind::Leak, lurker, 0);
    foe.awake = true;
    app.game.entities.push(foe);
    app.input(Input::TapCell { x, y });
    app.tick(2000);
    assert!(!app.is_travelling());
    assert_eq!(
        app.game().player_pos().cheb(me),
        1,
        "one deliberate step, no more"
    );
}

#[test]
fn tapping_an_adjacent_cell_takes_one_step_and_tapping_yourself_waits() {
    let mut app = quiet(1);
    frame(&mut app, 45, 30);
    let me = app.game().player_pos();
    let dir = open_neighbour(&app);
    let (x, y) = screen_pos(&app, me.step(dir));
    app.input(Input::TapCell { x, y });
    assert_eq!(app.game().player_pos(), me.step(dir));
    assert!(!app.is_travelling());

    frame(&mut app, 45, 30);
    let tick = app.game().tick;
    let (x, y) = screen_pos(&app, app.game().player_pos());
    app.input(Input::TapCell { x, y });
    assert_eq!(app.game().tick, tick + 1);
}

#[test]
fn tapping_unknown_or_solid_cells_does_nothing() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    let g = app.game();
    let view = app.map_view.unwrap();
    let before = g.state_hash();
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

// ---- overlays --------------------------------------------------------------

#[test]
fn quit_needs_confirmation_and_escape_keeps_playing() {
    let mut app = playing(1);
    app.input(Input::Quit);
    assert_eq!(app.overlay(), Some(Overlay::ConfirmQuit));
    assert!(frame(&mut app, 80, 24).contains("Abandon this run?"));
    app.input(Input::Cancel);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));

    // The buttons are tappable.
    app.input(Input::Quit);
    frame(&mut app, 80, 24);
    tap_on(&mut app, Input::Cancel);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));
    app.input(Input::Quit);
    frame(&mut app, 80, 24);
    tap_on(&mut app, Input::Confirm);
    assert_eq!(app.screen(), Screen::Title);
    assert_eq!(app.profile().runs, 0, "an abandoned run is not recorded");
    assert!(!app.should_quit());
    app.input(Input::Quit);
    assert!(app.should_quit());
}

#[test]
fn help_opens_and_any_key_closes_it_without_acting() {
    let mut app = playing(1);
    app.input(Input::Help);
    for (w, h) in [(80, 24), (45, 30)] {
        let text = frame(&mut app, w, h);
        assert!(text.contains("man notsyncing"), "{text}");
        assert!(
            text.contains("RES is health, strength and OOM score."),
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

    app.input(Input::Help);
    app.input(Input::Other);
    assert_eq!(app.overlay(), None);
    let before = app.game().state_hash();
    app.input(Input::Other);
    assert_eq!(app.game().state_hash(), before);
}

#[test]
fn the_status_sheet_lists_what_you_carry() {
    let mut app = quiet(1);
    app.game.fds[1] = Some(FdItem::CoreDump);
    app.game.perks.push(Perk::Libasan);
    app.game.handlers = 2;
    key(&mut app, 'c');
    assert_eq!(app.overlay(), Some(Overlay::Sheet));
    for (w, h) in [(80, 30), (45, 30)] {
        let text = frame(&mut app, w, h);
        for needle in [
            "/proc/4242/status",
            "VmRSS:",
            "48/48M",
            "oom_score 187",
            "fd 4 core",
            "survive one crash",
            "libasan.so",
            "handlers 2",
            "fd 3 -",
        ] {
            assert!(
                text.contains(needle),
                "{w}x{h}: missing {needle:?} in\n{text}"
            );
        }
    }
    app.input(Input::Other);
    assert_eq!(app.overlay(), None);
    // Tapping the status header opens it as well.
    frame(&mut app, 45, 30);
    tap_on(&mut app, Input::Sheet);
    assert_eq!(app.overlay(), Some(Overlay::Sheet));
}

#[test]
fn effects_on_the_player_show_under_the_map() {
    let mut app = quiet(1);
    assert!(frame(&mut app, 80, 24).contains("c status  ? help"));
    app.game.boost = 7;
    app.game.sigkill = 2;
    app.game.swapped = 9;
    app.game.dead_children.push(5);
    let text = frame(&mut app, 80, 24);
    for needle in ["nice 7t", "kill -9 x2", "swap 9M", "defunct 1"] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    assert!(frame(&mut app, 45, 30).contains("nice 7t"));
}

// ---- syscalls and items ------------------------------------------------------

#[test]
fn fork_key_puts_a_child_on_the_map() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    key(&mut app, 'f');
    assert_eq!(app.game().children().count(), 1);
    assert_eq!(app.game().player().rss, 36);
    let text = frame(&mut app, 80, 24);
    assert_eq!(text.matches('&').count(), 1, "{text}");
    assert!(text.contains("fork: child sh["), "{text}");

    // The child is itself a process that kill can be aimed at.
    let tick = app.game().tick;
    key(&mut app, 'x');
    assert!(app.aiming(Syscall::Kill));
    app.input(Input::Cancel);
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().tick, tick);
}

#[test]
fn refusals_are_explained_in_the_log() {
    let mut app = quiet(1);
    key(&mut app, 'x');
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().tick, 0);
    assert!(frame(&mut app, 100, 30).contains("kill: nothing in range"));

    // A call that has not been learned says so rather than opening a cursor.
    key(&mut app, 'p');
    assert_eq!(app.mode(), Mode::Normal);
    assert!(frame(&mut app, 100, 30).contains("pipe: Function not implemented (ENOSYS)"));
    key(&mut app, 'i');
    assert!(frame(&mut app, 100, 30).contains("nice: Function not implemented (ENOSYS)"));

    // An empty file descriptor.
    key(&mut app, '3');
    assert!(frame(&mut app, 100, 30).contains("read: Bad file descriptor (EBADF)"));
    assert_eq!(app.game().tick, 0);
}

#[test]
fn aiming_mmap_with_the_cursor_and_firing() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    key(&mut app, 'm');
    let Mode::Target { aim, cursor } = app.mode() else {
        panic!("not aiming")
    };
    assert_eq!(aim, Aim::Sys(Syscall::Mmap));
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
            aim,
            cursor: targets[1]
        }
    );
    for _ in 1..targets.len() {
        app.input(Input::NextPanel);
    }
    assert_eq!(app.mode(), Mode::Target { aim, cursor });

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
    let floor = me.step(open_neighbour(&app));
    frame(&mut app, 80, 24);
    let (x, y) = screen_pos(&app, floor);
    app.input(Input::TapCell { x, y });
    assert_eq!(app.mode(), Mode::Target { aim, cursor: floor });
    assert_eq!(app.game().tick, 0);
    assert!(frame(&mut app, 100, 30).contains("mmap: Invalid argument (EINVAL)"));

    // Tapping a real target fires at once and leaves aiming.
    frame(&mut app, 80, 24);
    let (x, y) = screen_pos(&app, cursor);
    app.input(Input::TapCell { x, y });
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().map.tiles[cursor], Tile::Floor);
    assert_eq!(app.game().tick, 1);
    assert_eq!(app.game().cpu, CPU_MAX - 4);
}

#[test]
fn pressing_the_key_twice_fires_at_the_suggested_target() {
    let mut app = quiet(1);
    key(&mut app, 'm');
    let Mode::Target { cursor, .. } = app.mode() else {
        panic!()
    };
    key(&mut app, 'm');
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().map.tiles[cursor], Tile::Floor);
    // A different key switches what is being aimed, or acts if it needs no aim.
    key(&mut app, 'm');
    key(&mut app, 'd');
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.game().player().rss, 36);
}

#[test]
fn a_signal_draws_a_beam_to_its_target() {
    let mut app = quiet(1);
    frame(&mut app, 80, 24);
    let me = app.game().player_pos();
    let g = app.game();
    let spot = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor)
        .find(|p| p.cheb(me) == 5)
        .expect("a cell five away");
    let mut foe = Entity::spawn(9001, Kind::Mutex, spot, u64::MAX / 2);
    foe.awake = true;
    foe.rss = 60;
    foe.rss_max = 60;
    app.game.entities.push(foe);

    key(&mut app, 'x');
    key(&mut app, 'x');
    assert!(app.game().entity(9001).unwrap().rss < 60);
    let beam = app
        .effects
        .iter()
        .filter(|e| e.kind == EffectKind::Beam)
        .count();
    assert_eq!(beam, 4, "one beam cell for each cell strictly between");
    assert!(app.is_animating());
    assert!(frame(&mut app, 100, 30).contains("kill: SIGTERM to mutex[9001]"));
    app.tick(1000);
    assert!(!app.is_animating());
}

#[test]
fn file_descriptors_are_used_by_number_and_aimed_when_they_need_it() {
    let mut app = quiet(1);
    app.game.fds = [Some(FdItem::DevZero), Some(FdItem::DevNull), None];
    let text = frame(&mut app, 80, 24);
    assert!(
        text.contains("3 zero") && text.contains("4 null") && text.contains("5 -"),
        "{text}"
    );

    // /dev/zero with full memory is refused and kept.
    key(&mut app, '3');
    assert!(frame(&mut app, 100, 30).contains("/dev/zero: Invalid argument (EINVAL)"));
    assert_eq!(app.game().fds[0], Some(FdItem::DevZero));
    // Hurt, it works.
    let pid = app.game().player;
    app.game
        .entities
        .iter_mut()
        .find(|e| e.pid == pid)
        .unwrap()
        .rss = 10;
    key(&mut app, '3');
    assert_eq!(app.game().player().rss, 48);
    assert_eq!(app.game().fds[0], None);

    // /dev/null needs a target: with none in range it says so.
    key(&mut app, '4');
    assert_eq!(app.mode(), Mode::Normal);
    assert!(frame(&mut app, 100, 30).contains("/dev/null: nothing in range"));
    // With one, it opens the cursor on it, and the same key fires.
    let me = app.game().player_pos();
    let g = app.game();
    let spot = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) == 3)
        .unwrap();
    app.game
        .entities
        .push(Entity::spawn(9001, Kind::Orphan, spot, u64::MAX / 2));
    key(&mut app, '4');
    assert_eq!(
        app.mode(),
        Mode::Target {
            aim: Aim::Fd(1),
            cursor: spot
        }
    );
    assert!(frame(&mut app, 80, 24).contains("/dev/null: aim, Enter fire"));
    key(&mut app, '4');
    assert_eq!(app.mode(), Mode::Normal);
    assert!(app.game().entity(9001).is_none());
    assert!(frame(&mut app, 100, 30).contains("orphan[9001] > /dev/null"));

    // Tapping a slot in the sys panel uses it.
    app.game.fds[2] = Some(FdItem::CapKill);
    frame(&mut app, 80, 24);
    tap_on(&mut app, Input::Fd(2));
    assert_eq!(app.game().sigkill, 3);
}

#[test]
fn loot_and_special_tiles_have_their_own_glyphs() {
    let mut app = quiet(1);
    let me = app.game().player_pos();
    let g = app.game();
    let cells: Vec<Pos> = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) >= 2)
        .take(7)
        .collect();
    app.game.pickups.clear();
    for (cell, loot) in cells.iter().zip([
        Loot::Pages(5),
        Loot::ManPage(Syscall::Pipe),
        Loot::Fd(FdItem::DevNull),
        Loot::Perk(Perk::Libfast),
    ]) {
        app.game.pickups.push(Pickup { pos: *cell, loot });
    }
    app.game.map.tiles[cells[4]] = Tile::Plt;
    app.game.map.tiles[cells[5]] = Tile::Void;
    app.game.map.locked[cells[6]] = true;
    let buf = draw(&mut app, 120, 44);
    for (cell, glyph) in cells.iter().zip(["+", "?", "$", "~", "^", "\u{2591}", ":"]) {
        let (x, y) = screen_pos(&app, *cell);
        assert_eq!(buf[(x, y)].symbol(), glyph, "at {cell:?}");
    }
}

// ---- memory ------------------------------------------------------------------

/// Waits until the OOM killer shows up.
fn wait_for_the_oom_killer() -> App {
    let mut app = quiet(1);
    for _ in 0..400 {
        if app.game().oom_killer().is_some() {
            return app;
        }
        assert!(!app.game().is_over());
        app.input(Input::Wait);
    }
    panic!("the OOM killer never came");
}

#[test]
fn the_oom_killer_is_announced_everywhere() {
    let mut app = wait_for_the_oom_killer();
    app.tick(5000);
    let text = frame(&mut app, 80, 24);
    // In the log, with a line introducing it the first time it is ever met.
    assert!(
        app.log
            .iter()
            .any(|l| l.text.starts_with("invoked oom-killer"))
    );
    assert!(app.log.iter().any(|l| {
        l.text
            .starts_with("new: the OOM killer. Arrives when memory runs out")
    }));
    for needle in ["K hunting you", "71 oom_kill"] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    // It is drawn on the map wherever it is, seen or not.
    let killer = app.game().oom_killer().unwrap().pos;
    let buf = draw(&mut app, 120, 44);
    let (x, y) = screen_pos(&app, killer);
    assert_eq!(buf[(x, y)].symbol(), "K");
    assert!(frame(&mut app, 45, 30).contains("K hunting you"));
}

#[test]
fn the_oom_target_is_marked_in_top() {
    let mut app = quiet(1);
    assert!(frame(&mut app, 80, 24).contains("\u{25ba}4242 sh"));
    assert_eq!(app.game().oom_target().map(|e| e.kind), Some(Kind::Player));
}

#[test]
fn reclaimed_ground_dissolves_and_then_shows_as_void() {
    let mut app = quiet(1);
    for _ in 0..800 {
        if app.game().stats.reclaimed > 20 && app.is_animating() {
            break;
        }
        assert!(!app.game().is_over(), "died before any reclaim");
        let g = app.game();
        let me = g.player_pos();
        let flow = path::flow_map(g.map.w(), g.map.h(), &[g.map.exit], |p| g.map.passable(p));
        let step = path::downhill(&flow, me, |_| true).filter(|_| !g.on_exit());
        app.input(match step {
            Some(next) => Input::Move(me.dir_to(next).unwrap()),
            None => Input::Wait,
        });
    }
    assert!(app.game().stats.reclaimed > 20);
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

#[test]
fn a_boss_in_view_gets_a_health_bar() {
    let mut app = quiet(1);
    assert!(!frame(&mut app, 80, 24).contains("Boss["));
    let me = app.game().player_pos();
    let g = app.game();
    let spot = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) == 4)
        .unwrap();
    let mut boss = Entity::spawn(9001, Kind::Scheduler, spot, u64::MAX / 2);
    boss.awake = true;
    app.game.entities.push(boss);
    let text = frame(&mut app, 80, 24);
    assert!(
        text.contains("Boss[") && text.contains(&format!("sched {}M", Kind::Scheduler.proto().rss)),
        "{text}"
    );
    assert!(text.contains("9001 sched"), "{text}");
}

// ---- the end of a run ------------------------------------------------------------

#[test]
fn a_finished_run_is_summarised_recorded_and_can_be_replayed() {
    let mut app = playing(5);
    let seed = app.game().seed;
    finish(&mut app);
    assert_eq!(app.screen(), Screen::End);
    let hash = app.game().state_hash();

    let cause = match app.game().state {
        RunState::Dead {
            by: Kind::OomKiller,
        } => "Out of memory: Killed process 4242 (sh)",
        RunState::Dead { .. } => "sh[4242]: segfault at 0, terminated",
        _ => "left the machine",
    };
    for (w, h) in [(80, 30), (45, 30)] {
        let text = frame(&mut app, w, h);
        for needle in [
            cause,
            "reaped",
            "reclaimed",
            "end trace",
            "notsyncing seed 0x",
            "respawn",
        ] {
            assert!(
                text.contains(needle),
                "{w}x{h}: missing {needle:?} in\n{text}"
            );
        }
    }

    // It is on the record, and the profile wants saving.
    let p = app.profile();
    assert_eq!((p.runs, p.history.len()), (1, 1));
    assert_eq!(p.history[0].seed, seed);
    assert_ne!(p.history[0].ending, Ending::Unfinished);
    assert!(p.codex_found() > 6);
    assert!(app.take_save().is_some());

    // The recording plays back to exactly the same ending.
    let json = app.take_replay().expect("a recording");
    assert!(app.take_replay().is_none(), "handed over once");
    let replay: Replay = serde_json::from_str(&json).unwrap();
    assert_eq!(
        (replay.seed, replay.class, replay.hash),
        (seed, Class::Sh, hash)
    );
    assert!(replay.verify().is_ok());

    // History lists it.
    app.input(Input::Cancel);
    select_title(&mut app, TitleItem::History);
    let text = frame(&mut app, 80, 24);
    assert!(
        text.contains("history: 1 runs") && text.contains("2026-12-24") && text.contains(" sh "),
        "{text}"
    );
}

#[test]
fn the_end_screen_restarts_with_a_new_seed_after_a_pause() {
    let mut app = playing(5);
    let first = app.game().seed;
    finish(&mut app);
    // An immediate tap is ignored; a later one starts a new run.
    app.input(Input::TapCell { x: 0, y: 0 });
    assert_eq!(app.screen(), Screen::End);
    app.tick(1000);
    app.input(Input::TapCell { x: 0, y: 0 });
    assert_eq!(app.screen(), Screen::Play);
    assert_ne!(app.game().seed, first);
    assert_eq!(app.game().tick, 0);

    // The buttons are tappable too.
    finish(&mut app);
    app.tick(1000);
    frame(&mut app, 80, 30);
    tap_on(&mut app, Input::Cancel);
    assert_eq!(app.screen(), Screen::Title);
    assert_eq!(app.profile().runs, 2);
}

#[test]
fn unlocks_are_announced_when_they_happen() {
    // A run that reaches depth 3 unlocks sshd.
    let mut app = playing(5);
    app.game.depth = 3;
    app.game.region = Region::Libs;
    let pid = app.game().player;
    app.game.entities.retain(|e| e.pid == pid);
    app.game.entities[0].rss = 1;
    let me = app.game().player_pos();
    let dir = open_neighbour(&app);
    let mut foe = Entity::spawn(9001, Kind::WildPointer, me.step(dir), 0);
    foe.awake = true;
    app.game.entities.push(foe);
    for _ in 0..10 {
        app.input(Input::Wait);
    }
    assert_eq!(app.screen(), Screen::End);
    assert!(app.profile().unlocked.contains(&Class::Daemon));
    assert!(frame(&mut app, 80, 30).contains("unlocked: sshd"));
    // The class screen now offers it.
    app.input(Input::Cancel);
    select_title(&mut app, TitleItem::Class);
    app.input(Input::Pick(1));
    assert_eq!(app.profile().class, Class::Daemon);
}

#[test]
fn the_daily_run_uses_the_days_seed_and_counts_once() {
    let mut app = new_app(1);
    select_title(&mut app, TitleItem::Daily);
    assert_eq!(app.game().seed, daily_seed(TODAY));
    assert!(frame(&mut app, 100, 30).contains("daily run: this one counts"));
    finish(&mut app);
    assert!(
        app.share_line()
            .starts_with("notsyncing daily 2026-12-24 · sh · depth "),
        "{}",
        app.share_line()
    );
    assert!(app.profile().history[0].daily);
    assert_eq!(app.profile().last_daily, Some(TODAY));

    // Enter on the end screen starts an ordinary run, not the daily again.
    app.input(Input::Confirm);
    assert_ne!(app.game().seed, daily_seed(TODAY));
    app.input(Input::Quit);
    app.input(Input::Confirm);

    // A second go at today's seed is practice.
    assert!(frame(&mut app, 80, 24).contains("practice only"));
    select_title(&mut app, TitleItem::Daily);
    assert_eq!(app.game().seed, daily_seed(TODAY));
    assert!(frame(&mut app, 100, 30).contains("practice"));
    finish(&mut app);
    assert!(!app.profile().history[1].daily);

    // Tomorrow it counts again, with a different seed.
    let profile = app.profile().clone();
    let mut tomorrow = App::new(AppConfig {
        seed: 1,
        today: TODAY + 1,
        profile: Some(profile.to_json()),
    });
    select_title(&mut tomorrow, TitleItem::Daily);
    assert_ne!(tomorrow.game().seed, daily_seed(TODAY));
    assert!(frame(&mut tomorrow, 100, 30).contains("this one counts"));
}

// ---- tips --------------------------------------------------------------------------

#[test]
fn tips_appear_once_each_and_can_be_turned_off() {
    let mut app = playing(1);
    assert!(frame(&mut app, 100, 30).contains("tip: Walk into things"));
    assert!(app.profile().tips.contains(&Tip::Start));
    // Shedding memory until hurt brings the next one, once.
    key(&mut app, 'd');
    key(&mut app, 'd');
    key(&mut app, 'd');
    assert!(app.profile().tips.contains(&Tip::Hurt));
    let shown = |app: &App| {
        app.log
            .iter()
            .filter(|l| l.text.starts_with("tip: RES is your health"))
            .count()
    };
    assert_eq!(shown(&app), 1);
    key(&mut app, 'd');
    assert_eq!(shown(&app), 1);

    // The next run does not repeat what has been seen.
    let profile = app.profile().clone();
    let mut again = app_with(2, &profile);
    again.input(Input::Confirm);
    assert!(
        !again
            .log
            .iter()
            .any(|l| l.text.starts_with("tip: Walk into things"))
    );

    // And with tips off there are none at all.
    let quiet = Profile {
        tips_on: false,
        ..Profile::default()
    };
    let mut app = app_with(1, &quiet);
    app.input(Input::Confirm);
    key(&mut app, 'd');
    key(&mut app, 'd');
    key(&mut app, 'd');
    assert!(!app.log.iter().any(|l| l.text.starts_with("tip:")));
    assert!(app.profile().tips.is_empty());
}

#[test]
fn events_in_play_bring_their_tips() {
    let mut app = quiet(1);
    let me = app.game().player_pos();
    let dir = open_neighbour(&app);
    app.game.pickups.clear();
    app.game.pickups.push(Pickup {
        pos: me.step(dir),
        loot: Loot::ManPage(Syscall::Pipe),
    });
    app.input(Input::Move(dir));
    assert!(app.profile().tips.contains(&Tip::ManPage));
    assert!(frame(&mut app, 100, 30).contains("man 2 pipe: learned. Press p"));
    // Running low on quantum.
    assert!(!app.profile().tips.contains(&Tip::Quantum));
    key(&mut app, 'f');
    key(&mut app, 'f');
    assert!(app.game().cpu <= 1);
    assert!(app.profile().tips.contains(&Tip::Quantum));
}

// ---- replays -----------------------------------------------------------------------

fn recorded(seed: u64) -> (String, u64, usize) {
    let mut app = playing(seed);
    let seed = app.game().seed;
    finish(&mut app);
    let json = app.take_replay().unwrap();
    let replay: Replay = serde_json::from_str(&json).unwrap();
    assert_eq!(replay.seed, seed);
    (json, replay.hash, replay.actions.len())
}

#[test]
fn a_recording_plays_back_in_the_viewer() {
    let (json, hash, len) = recorded(5);
    let mut app = new_app(99);
    app.load_replay(&json).expect("valid recording");
    assert_eq!(app.screen(), Screen::Replay);
    assert!(app.is_animating());
    let text = frame(&mut app, 80, 24);
    assert!(
        text.contains("REPLAY") && text.contains(&format!("0/{len}")),
        "{text}"
    );

    // Time advances it; pausing stops it; l steps one action.
    app.tick(1000);
    let after_a_second = app.viewer.as_ref().unwrap().index;
    assert_eq!(after_a_second, 10, "100ms per action by default");
    app.input(Input::Wait);
    app.tick(5000);
    assert_eq!(app.viewer.as_ref().unwrap().index, after_a_second);
    assert!(frame(&mut app, 80, 24).contains("PAUSED"));
    app.input(Input::Move(Dir::E));
    assert_eq!(app.viewer.as_ref().unwrap().index, after_a_second + 1);

    // Faster, then run to the end.
    app.input(Input::Move(Dir::N));
    app.input(Input::Move(Dir::N));
    app.input(Input::Wait);
    for _ in 0..2000 {
        app.tick(1000);
        if !app.is_animating() {
            break;
        }
    }
    assert_eq!(app.viewer.as_ref().unwrap().index, len);
    assert_eq!(app.game().state_hash(), hash);
    assert!(frame(&mut app, 80, 24).contains("END"));
    assert_eq!(
        app.screen(),
        Screen::Replay,
        "a replay does not become a finished run"
    );
    assert_eq!(app.profile().runs, 0, "watching is not playing");
    assert!(app.take_replay().is_none());

    app.input(Input::Cancel);
    assert_eq!(app.screen(), Screen::Title);
}

#[test]
fn bad_recordings_are_rejected_with_a_reason() {
    let mut app = new_app(1);
    assert!(
        app.load_replay("not json")
            .unwrap_err()
            .contains("not a recording")
    );
    let (json, _, _) = recorded(5);
    let mut replay: Replay = serde_json::from_str(&json).unwrap();
    replay.actions.truncate(3);
    let cut = serde_json::to_string(&replay).unwrap();
    assert!(
        app.load_replay(&cut)
            .unwrap_err()
            .contains("does not play back")
    );
    replay.version = 99;
    let future = serde_json::to_string(&replay).unwrap();
    assert!(app.load_replay(&future).unwrap_err().contains("version 99"));
    assert_eq!(
        app.screen(),
        Screen::Title,
        "a rejected recording changes nothing"
    );
}

#[test]
fn recordings_only_hold_actions_that_took_time() {
    let mut app = quiet(1);
    key(&mut app, 'x'); // refused: nothing in range
    app.input(Input::Descend); // refused: not on the exit
    let dir = open_neighbour(&app);
    app.input(Input::Move(dir));
    app.input(Input::Wait);
    app.act(Action::Sys(Syscall::Madvise, None));
    // Kill the player to end the run.
    let pid = app.game().player;
    app.game
        .entities
        .iter_mut()
        .find(|e| e.pid == pid)
        .unwrap()
        .rss = 1;
    let me = app.game().player_pos();
    let spot = me.step(open_neighbour(&app));
    let mut foe = Entity::spawn(9001, Kind::WildPointer, spot, 0);
    foe.awake = true;
    app.game.entities.push(foe);
    for _ in 0..10 {
        app.input(Input::Wait);
    }
    assert_eq!(app.screen(), Screen::End);
    let replay: Replay = serde_json::from_str(&app.take_replay().unwrap()).unwrap();
    assert_eq!(
        &replay.actions[..3],
        &[
            Action::Move(dir),
            Action::Wait,
            Action::Sys(Syscall::Madvise, None)
        ]
    );
    assert!(replay.actions[3..].iter().all(|a| *a == Action::Wait));
}

#[test]
fn each_kind_of_process_is_introduced_once_ever() {
    let mut app = quiet(1);
    let me = app.game().player_pos();
    let g = app.game();
    let spot = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) == 4)
        .unwrap();
    app.game
        .entities
        .push(Entity::spawn(9001, Kind::Spinlock, spot, u64::MAX / 2));
    app.input(Input::Wait);
    let intro = |app: &App| {
        app.log
            .iter()
            .filter(|l| l.text.starts_with("new: spinlock. Does not move."))
            .count()
    };
    assert_eq!(intro(&app), 1);
    app.input(Input::Wait);
    assert_eq!(intro(&app), 1, "only when first seen");
    assert!(app.profile().kinds.contains(&Kind::Spinlock));

    // A later run with the same profile does not introduce it again.
    let profile = app.profile().clone();
    let mut again = app_with(2, &profile);
    again.input(Input::Confirm);
    again.game.entities.retain(|e| e.is_player());
    let me = again.game().player_pos();
    let g = again.game();
    let spot = g
        .map
        .tiles
        .positions()
        .find(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) == 4)
        .unwrap();
    again
        .game
        .entities
        .push(Entity::spawn(9001, Kind::Spinlock, spot, u64::MAX / 2));
    again.input(Input::Wait);
    assert_eq!(intro(&again), 0);
}

/// A run with nothing in it and no memory pressure, to walk about in.
fn empty_floor(seed: u64) -> App {
    empty_floor_as(seed, Class::Sh)
}

fn empty_floor_as(seed: u64, class: Class) -> App {
    let mut app = playing(seed);
    app.game = Game::with_rules(
        seed,
        class,
        Rules {
            pressure: false,
            populate: false,
        },
    );
    app
}

fn settle(app: &mut App) {
    for _ in 0..4000 {
        if !app.is_travelling() {
            return;
        }
        app.tick(50);
    }
    panic!("still walking");
}

#[test]
fn explore_uncovers_the_floor_and_then_finds_the_exit() {
    let mut app = empty_floor(4);
    let exit = app.game().map.exit;
    for _ in 0..40 {
        app.input(Input::Explore);
        assert!(app.is_exploring() || app.game().player_pos() == exit);
        settle(&mut app);
        if app.game().player_pos() == exit {
            break;
        }
    }
    let g = app.game();
    assert_eq!(g.player_pos(), exit, "it ends on the exit");
    // Everything that can be walked to has been seen.
    let me = g.player_pos();
    let reach = path::flow_map(g.map.w(), g.map.h(), &[me], |p| g.map.passable(p));
    let unseen = g
        .map
        .tiles
        .positions()
        .filter(|p| reach[*p] != path::UNREACHABLE && !g.map.is_seen(*p))
        .count();
    assert_eq!(unseen, 0);
    assert!(
        app.log
            .iter()
            .any(|l| l.text.starts_with("explore: nothing left here, heading"))
    );
    assert!(!app.is_exploring());

    // On the exit with nothing left, it says what to press instead.
    let ticks = app.game().tick;
    app.input(Input::Explore);
    assert!(!app.is_travelling());
    assert_eq!(app.game().tick, ticks);
    assert!(app.log.back().unwrap().text.contains("> takes the exit"));
}

#[test]
fn explore_picks_up_loot_but_leaves_what_it_cannot_carry() {
    let mut app = empty_floor(4);
    let g = app.game();
    let me = g.player_pos();
    let near: Vec<Pos> = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) == 2)
        .collect();
    let (pages, fd) = (near[0], near[1]);
    app.game.pickups.push(Pickup {
        pos: pages,
        loot: Loot::Pages(3),
    });
    app.game.pickups.push(Pickup {
        pos: fd,
        loot: Loot::Fd(FdItem::DevNull),
    });
    app.game.fds = [Some(FdItem::DevZero); FD_SLOTS];
    app.input(Input::Explore);
    for _ in 0..12 {
        app.tick(50);
    }
    app.input(Input::Cancel);
    assert!(!app.is_travelling(), "any key stops it");
    assert!(
        app.game().pickup_at(pages).is_none(),
        "the pages were taken first"
    );
    assert!(
        app.game().pickup_at(fd).is_some(),
        "no slot, so it is not a goal"
    );
}

#[test]
fn explore_stops_for_trouble_and_will_not_start_in_it() {
    let mut app = empty_floor(4);
    app.input(Input::Explore);
    app.tick(50);
    assert!(app.is_exploring());

    // A sleeper comes into view: it stops, once, and says why.
    let g = app.game();
    let me = g.player_pos();
    let spot = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) >= 4)
        .max_by_key(|p| p.cheb(me))
        .unwrap();
    // It is given no turn of its own, so it stays exactly as it is put.
    let mut foe = Entity::spawn(9001, Kind::Spinlock, spot, u64::MAX / 2);
    foe.awake = false;
    app.game.entities.push(foe);
    app.tick(50);
    assert!(!app.is_exploring());
    assert_eq!(
        app.log.back().unwrap().text,
        "explore: spinlock[9001] in view, asleep"
    );

    // Pressing again with only a known sleeper about carries on.
    app.input(Input::Explore);
    assert!(app.is_exploring());
    app.tick(50);
    assert!(app.is_exploring());

    // Awake, it is a reason not to walk off at all.
    app.input(Input::Cancel);
    app.game
        .entities
        .iter_mut()
        .find(|e| e.pid == 9001)
        .unwrap()
        .awake = true;
    let (ticks, lines) = (app.game().tick, app.log.len());
    app.input(Input::Explore);
    app.input(Input::Explore);
    assert!(!app.is_travelling());
    assert_eq!(app.game().tick, ticks);
    assert_eq!(
        app.log.len(),
        lines + 1,
        "said once, however often it is pressed"
    );
    assert_eq!(
        app.log.back().unwrap().text,
        "explore: not with spinlock[9001] in view"
    );
}

#[test]
fn explore_starts_afresh_on_the_next_floor() {
    let mut app = empty_floor(4);
    // Reaching the exit and going down starts the next floor afresh.
    for _ in 0..40 {
        app.input(Input::Explore);
        settle(&mut app);
        if app.game().on_exit() {
            break;
        }
    }
    assert!(app.game().on_exit());
    app.input(Input::Descend);
    assert_eq!(app.game().depth, 2);
    app.input(Input::Explore);
    assert!(app.is_exploring(), "a new floor has everything left to see");
}

#[test]
fn running_goes_straight_until_the_ground_ends() {
    let mut app = empty_floor(4);
    let g = app.game();
    let me = g.player_pos();
    // The direction with the longest straight stretch of floor.
    let stretch = |d: Dir| {
        let mut at = me;
        let mut n = 0;
        while g.map.passable(at.step(d)) && at.step(d) != g.map.exit {
            at = at.step(d);
            n += 1;
        }
        n
    };
    let dir = Dir::ALL.into_iter().max_by_key(|d| stretch(*d)).unwrap();
    let n = stretch(dir);
    assert!(n >= 3, "seed needs some room to run in");
    let mut end = me;
    for _ in 0..n {
        end = end.step(dir);
    }
    app.input(Input::Run(dir));
    assert!(app.is_travelling());
    settle(&mut app);
    assert_eq!(app.game().player_pos(), end);
    assert_eq!(app.game().tick, n as u32);

    // Against a wall it is an ordinary bump, and costs nothing.
    let ticks = app.game().tick;
    let wall = Dir::ALL
        .into_iter()
        .find(|d| !app.game().map.passable(end.step(*d)))
        .expect("a wall beside where the run ended");
    app.input(Input::Run(wall));
    assert!(!app.is_travelling());
    assert_eq!(app.game().tick, ticks);
    assert_eq!(app.game().player_pos(), end);
}

#[test]
fn running_takes_one_step_with_a_hostile_in_view() {
    let mut app = empty_floor(4);
    let g = app.game();
    let me = g.player_pos();
    let dir = Dir::ALL
        .into_iter()
        .find(|d| g.map.passable(me.step(*d)) && g.map.passable(me.step(*d).step(*d)))
        .unwrap();
    let spot = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) >= 4)
        .max_by_key(|p| p.cheb(me))
        .unwrap();
    app.game
        .entities
        .push(Entity::spawn(9001, Kind::Spinlock, spot, u64::MAX / 2));
    app.input(Input::Run(dir));
    assert!(!app.is_travelling());
    assert_eq!(app.game().player_pos(), me.step(dir));
}

#[test]
fn shift_runs_and_s_explores() {
    assert_eq!(Input::from_char('K'), Some(Input::Run(Dir::N)));
    assert_eq!(Input::from_char('N'), Some(Input::Run(Dir::SE)));
    assert_eq!(Input::from_char('s'), Some(Input::Explore));
    let mut app = empty_floor(4);
    assert!(frame(&mut app, 100, 30).contains("s explore"));
    app.input(Input::Help);
    let help = frame(&mut app, 100, 30);
    assert!(
        help.contains("s explores until something turns up"),
        "{help}"
    );
}

#[test]
fn escape_opens_a_menu_and_the_run_waits_under_it() {
    let mut app = playing(1);
    let tick = app.game().tick;
    app.input(Input::Cancel);
    assert_eq!(app.overlay(), Some(Overlay::Pause));
    for (w, h) in [(100, 30), (45, 30)] {
        let text = frame(&mut app, w, h);
        for needle in [
            "paused",
            "> resume",
            "keys",
            "status",
            "sound",
            "music",
            "theme",
            "walk speed",
            "tips",
            "abandon run",
            "quit",
        ] {
            assert!(
                text.contains(needle),
                "{needle} missing at {w}x{h}:\n{text}"
            );
        }
    }

    // Keys that would act on the run do nothing while it is up.
    for input in [
        Input::Wait,
        Input::Sys(Syscall::Fork),
        Input::Explore,
        Input::Other,
    ] {
        app.input(input);
        assert_eq!(app.overlay(), Some(Overlay::Pause), "{input:?}");
    }
    app.tick(500);
    assert_eq!(app.game().tick, tick);

    // The cursor moves and wraps; Escape resumes.
    app.input(Input::Move(Dir::N));
    assert!(frame(&mut app, 100, 30).contains("> quit"));
    app.input(Input::Move(Dir::S));
    assert!(frame(&mut app, 100, 30).contains("> resume"));
    app.input(Input::Cancel);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));
    assert_eq!(app.game().tick, tick);

    // Enter on the first row resumes too.
    app.input(Input::Cancel);
    app.input(Input::Confirm);
    assert_eq!(app.overlay(), None);
}

#[test]
fn the_pause_menu_reaches_help_status_and_settings() {
    let mut app = playing(1);
    let pick = |app: &mut App, row: usize| {
        app.input(Input::Cancel);
        assert_eq!(app.overlay(), Some(Overlay::Pause));
        for _ in 0..row {
            app.input(Input::Move(Dir::S));
        }
        app.input(Input::Confirm);
    };
    pick(&mut app, 1);
    assert_eq!(app.overlay(), Some(Overlay::Help));
    app.input(Input::Other);
    pick(&mut app, 2);
    assert_eq!(app.overlay(), Some(Overlay::Sheet));
    app.input(Input::Other);
    assert_eq!(app.overlay(), None);

    // Settings change in place, are shown, and are saved.
    app.take_save();
    let level = app.sound_level();
    pick(&mut app, 3);
    assert_eq!(app.overlay(), Some(Overlay::Pause), "the menu stays up");
    assert_ne!(app.sound_level(), level);
    app.input(Input::Cancel);
    let music = app.music_on();
    pick(&mut app, 4);
    assert_eq!(app.music_on(), !music);
    assert!(frame(&mut app, 100, 30).contains(if music {
        "music         off"
    } else {
        "music         on"
    }));
    app.input(Input::Cancel);
    let theme = app.profile().theme;
    pick(&mut app, 5);
    assert_eq!(app.overlay(), Some(Overlay::Pause), "the menu stays up");
    assert_ne!(app.profile().theme, theme);
    assert!(frame(&mut app, 100, 30).contains(app.profile().theme.name()));
    assert!(app.take_save().is_some());
    // Left and right change a setting too, and do nothing on other rows.
    let theme = app.profile().theme;
    app.input(Input::Move(Dir::E));
    assert_ne!(app.profile().theme, theme);
    let walk = app.profile().walk_ms;
    app.input(Input::Move(Dir::S));
    app.input(Input::Move(Dir::W));
    assert_ne!(app.profile().walk_ms, walk);
    let tips = app.profile().tips_on;
    app.input(Input::Move(Dir::S));
    app.input(Input::Confirm);
    assert_eq!(app.profile().tips_on, !tips);
    app.input(Input::Move(Dir::S));
    app.input(Input::Move(Dir::E));
    assert_eq!(
        app.overlay(),
        Some(Overlay::Pause),
        "right on a plain row does nothing"
    );
    app.input(Input::Cancel);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));
}

#[test]
fn the_pause_menu_can_abandon_the_run_or_quit_and_asks_first() {
    let mut app = playing(1);
    app.input(Input::Cancel);
    for _ in 0..8 {
        app.input(Input::Move(Dir::S));
    }
    app.input(Input::Confirm);
    assert_eq!(app.overlay(), Some(Overlay::ConfirmQuit));
    assert!(frame(&mut app, 80, 24).contains("Abandon this run?"));
    app.input(Input::Cancel);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));

    app.input(Input::Cancel);
    for _ in 0..9 {
        app.input(Input::Move(Dir::S));
    }
    app.input(Input::Confirm);
    assert_eq!(app.overlay(), Some(Overlay::ConfirmExit));
    assert!(frame(&mut app, 80, 24).contains("Abandon this run and quit?"));
    app.input(Input::Other);
    assert!(!app.should_quit(), "anything but Enter keeps playing");
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));

    app.input(Input::Cancel);
    app.input(Input::Move(Dir::N));
    app.input(Input::Confirm);
    app.input(Input::Confirm);
    assert!(app.should_quit());
    assert_eq!(app.profile().runs, 0, "an abandoned run is not recorded");
}

#[test]
fn the_pause_menu_rows_are_tappable_and_a_tap_elsewhere_resumes() {
    for (w, h) in [(100, 30), (45, 30)] {
        let mut app = playing(1);
        app.input(Input::Cancel);
        frame(&mut app, w, h);
        // Only the menu can be tapped while it is up.
        assert!(app.hits.iter().all(|(_, i)| matches!(i, Input::Pick(_))));
        assert_eq!(app.hits.len(), 10);
        tap_on(&mut app, Input::Pick(2));
        assert_eq!(app.overlay(), Some(Overlay::Sheet));
        app.input(Input::Other);

        app.input(Input::Cancel);
        frame(&mut app, w, h);
        app.input(Input::TapCell { x: 0, y: 0 });
        assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));
    }
}

#[test]
fn escape_stops_a_walk_before_it_opens_the_menu() {
    let mut app = empty_floor(4);
    app.input(Input::Explore);
    app.tick(50);
    assert!(app.is_exploring());
    app.input(Input::Cancel);
    assert!(!app.is_travelling());
    assert_eq!(app.overlay(), None);
    app.input(Input::Cancel);
    assert_eq!(app.overlay(), Some(Overlay::Pause));
}

#[test]
fn the_hud_counts_down_to_the_oom_killer() {
    let mut app = quiet(1);
    // Raise the kernel's share until the killer is in sight but not here.
    for _ in 0..400 {
        if app.game().ticks_to_oom().is_some() || app.game().oom_killer().is_some() {
            break;
        }
        app.input(Input::Wait);
    }
    let eta = app
        .game()
        .ticks_to_oom()
        .expect("a forecast before it arrives");
    let (text, hunting, you) = app.oom_note().unwrap();
    assert_eq!(text, format!("oom> you ~{eta}t"));
    assert!(!hunting && you);
    for (w, h) in [(100, 30), (45, 30)] {
        assert!(
            frame(&mut app, w, h).contains(&format!("~{eta}t")),
            "{w}x{h}"
        );
    }
    // And when it is here, it says so instead.
    for _ in 0..=eta {
        app.input(Input::Wait);
    }
    assert!(app.oom_note().unwrap().0.starts_with("K hunting you"));
}

#[test]
fn explore_ends_for_a_class_that_cannot_pick_up_what_is_lying_about() {
    // A kernel thread walks over free pages without taking them. They must
    // not be somewhere to go, or it would walk to them for ever.
    let mut app = empty_floor_as(4, Class::Kthread);
    let g = app.game();
    let me = g.player_pos();
    let piles: Vec<Pos> = g
        .map
        .tiles
        .positions()
        .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor && p.cheb(me) == 2)
        .take(2)
        .collect();
    assert_eq!(piles.len(), 2);
    for &pos in &piles {
        app.game.pickups.push(Pickup {
            pos,
            loot: Loot::Pages(3),
        });
    }
    let exit = app.game().map.exit;
    let mut presses = 0;
    while app.game().player_pos() != exit {
        presses += 1;
        assert!(presses <= 40, "still wandering after {presses} presses");
        app.input(Input::Explore);
        settle(&mut app);
    }
    assert_eq!(
        app.game().pickups.len(),
        2,
        "and they are still lying there"
    );
    let heading = app
        .log
        .iter()
        .filter(|l| l.text.starts_with("explore: nothing left here, heading"))
        .count();
    assert_eq!(heading, 1, "it sets off for the exit once");
}

#[test]
fn explore_says_what_a_shut_gate_is_waiting_for() {
    let mut app = empty_floor(4);
    let exit = app.game().map.exit;
    app.game.map.tiles[exit] = Tile::Gate;
    assert!(app.game().map.gate_shut());
    for _ in 0..40 {
        app.input(Input::Explore);
        if !app.is_exploring() {
            break;
        }
        settle(&mut app);
    }
    assert!(!app.is_exploring());
    assert_eq!(
        app.log.back().unwrap().text,
        "explore: nothing left here. The gate opens when its guardian dies"
    );
}

#[test]
fn a_walk_does_not_carry_over_to_the_next_floor() {
    for input in [Input::Confirm, Input::Descend] {
        let mut app = empty_floor(4);
        app.input(Input::Explore);
        app.tick(50);
        assert!(app.is_exploring());
        // The route crosses the exit, and the player takes it.
        let (pid, exit) = (app.game().player, app.game().map.exit);
        app.game
            .entities
            .iter_mut()
            .find(|e| e.pid == pid)
            .unwrap()
            .pos = exit;
        app.input(input);
        assert_eq!(app.game().depth, 2, "{input:?}");
        assert!(!app.is_travelling(), "{input:?}");
        let here = app.game().player_pos();
        app.tick(1000);
        assert_eq!(app.game().player_pos(), here, "{input:?}");
    }
}

#[test]
fn a_recording_cannot_put_control_characters_in_its_error() {
    let mut app = new_app(1);
    let bad =
        r#"{"version":2,"seed":1,"class":"\u001b]0;gotcha\u0007\u001b[2J","actions":[],"hash":0}"#;
    let why = app.load_replay(bad).unwrap_err();
    assert!(why.starts_with("not a recording: "), "{why}");
    assert!(why.contains("gotcha"), "the cause is still named: {why}");
    assert!(!why.chars().any(char::is_control), "{why:?}");
    assert!(why.chars().count() <= 220);
}

#[test]
fn shift_with_a_move_key_runs_on_the_map_and_moves_everywhere_else() {
    assert_eq!(Input::Move(Dir::N).with_shift(true), Input::Run(Dir::N));
    assert_eq!(Input::Move(Dir::N).with_shift(false), Input::Move(Dir::N));
    assert_eq!(Input::Confirm.with_shift(true), Input::Confirm);

    // In a menu it is still the key that moves the cursor.
    let mut app = new_app(1);
    let before = frame(&mut app, 80, 24);
    app.input(Input::Run(Dir::S));
    assert_ne!(frame(&mut app, 80, 24), before, "the selection moved");
    // In the pause menu too, and while aiming.
    let mut app = playing(1);
    app.input(Input::Cancel);
    app.input(Input::Run(Dir::S));
    assert!(frame(&mut app, 100, 30).contains("> keys"));
    assert_eq!(app.game().tick, 0);
}

#[test]
fn explore_walks_past_your_own_forks() {
    // Where the first step goes with nobody about. A walk takes its first
    // step on the very next tick, however short.
    let mut app = empty_floor(4);
    let start = app.game().player_pos();
    app.input(Input::Explore);
    app.tick(1);
    let first = app.game().player_pos();
    assert_eq!(first.cheb(start), 1);

    // With a fork standing on that very cell it goes the same way: the
    // step swaps places with it.
    let mut app = empty_floor(4);
    app.game
        .entities
        .push(Entity::spawn(9001, Kind::Child, first, u64::MAX / 2));
    app.input(Input::Explore);
    assert!(app.is_exploring());
    app.tick(1);
    assert_eq!(app.game().player_pos(), first);
    assert!(app.is_exploring(), "a fork is no reason to stop");
    assert!(!app.log.iter().any(|l| l.text.starts_with("explore:")));
}

#[test]
fn explore_says_when_somebody_is_standing_in_the_only_way_on() {
    let mut app = empty_floor(4);
    // Wall the player in with sleepers on every open neighbour.
    let me = app.game().player_pos();
    let around: Vec<Pos> = Dir::ALL
        .into_iter()
        .map(|d| me.step(d))
        .filter(|p| app.game().map.passable(*p))
        .collect();
    assert!(!around.is_empty());
    for (i, pos) in around.into_iter().enumerate() {
        let mut foe = Entity::spawn(9001 + i as u32, Kind::Spinlock, pos, u64::MAX / 2);
        foe.awake = false;
        app.game.entities.push(foe);
    }
    app.input(Input::Explore);
    assert!(!app.is_travelling());
    assert_eq!(
        app.log.back().unwrap().text,
        "explore: something is standing in the only way on"
    );
}

#[test]
fn the_stop_button_stops_a_walk_and_never_opens_the_menu() {
    let mut app = empty_floor(4);
    app.input(Input::Explore);
    app.tick(50);
    assert!(app.is_exploring());
    app.input(Input::StopWalk);
    assert!(!app.is_travelling());
    // A second tap, arriving after the walk has already ended, does nothing.
    app.input(Input::StopWalk);
    assert_eq!((app.screen(), app.overlay()), (Screen::Play, None));
}

#[test]
fn the_game_says_what_should_be_heard() {
    let mut app = new_app(1);
    assert_eq!(app.scene().mood, Mood::Menu);
    assert_eq!(app.scene().pressure, 0);
    assert!(app.take_cues().is_empty());

    // Menus: a tick for the cursor, a click for a choice, a step back out.
    app.input(Input::Move(Dir::S));
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuMove)]);
    select_title(&mut app, TitleItem::Settings);
    app.take_cues();
    app.input(Input::Confirm);
    assert_eq!(
        app.take_cues(),
        vec![Cue::centre(Sound::MenuSelect)],
        "a setting changed"
    );
    app.input(Input::Cancel);
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuBack)]);
    // A key that does nothing makes no sound.
    app.input(Input::Other);
    assert!(app.take_cues().is_empty());

    // In a run the music follows the floor and its pressure.
    select_title(&mut app, TitleItem::Run);
    app.input(Input::Confirm);
    app.take_cues();
    let scene = app.scene();
    assert_eq!(scene.mood, Mood::Floor(Region::Heap));
    assert_eq!(i32::from(scene.pressure), app.game().pressure());
    assert!(!scene.hunted && !scene.boss && !scene.paused);

    // What happens is heard: a step, and a wall that is not one.
    let dir = open_neighbour(&app);
    app.input(Input::Move(dir));
    assert!(app.take_cues().contains(&Cue::centre(Sound::Step)));
    app.input(Input::Sys(Syscall::Fork));
    assert!(app.take_cues().iter().any(|c| c.sound == Sound::Fork));
    // A refused call is heard too, and costs nothing.
    let tick = app.game().tick;
    app.input(Input::Sys(Syscall::Exec));
    assert_eq!(app.game().tick, tick);
    assert!(app.take_cues().iter().any(|c| c.sound == Sound::Denied));

    // A menu over the run is a pause for the music as well.
    app.input(Input::Cancel);
    assert!(app.scene().paused);
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuSelect)]);
    app.input(Input::Cancel);
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuBack)]);

    // The end of a run has its own mood, and its own sound.
    finish(&mut app);
    assert_eq!(app.screen(), Screen::End);
    let won = app.game().state == RunState::Won;
    assert_eq!(app.scene().mood, Mood::Ended { won });
    let cues = app.take_cues();
    assert!(
        cues.len() <= 48,
        "a frontend that never listens costs nothing"
    );
}

#[test]
fn sounds_far_to_one_side_are_heard_from_that_side() {
    let mut app = quiet(1);
    app.take_cues();
    let me = app.game().player_pos();
    let g = app.game();
    let (west, east) = (
        g.map
            .tiles
            .positions()
            .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor)
            .min_by_key(|p| p.x)
            .unwrap(),
        g.map
            .tiles
            .positions()
            .filter(|p| g.map.is_visible(*p) && g.map.tiles[*p] == Tile::Floor)
            .max_by_key(|p| p.x)
            .unwrap(),
    );
    assert!(west.x < me.x || east.x > me.x, "room to one side at least");
    for (spot, pid) in [(west, 9001), (east, 9002)] {
        if spot.x == me.x {
            continue;
        }
        let mut foe = Entity::spawn(pid, Kind::Orphan, spot, u64::MAX / 2);
        foe.awake = false;
        app.game.entities.push(foe);
        app.input(Input::Sys(Syscall::Kill));
        if app.aim().is_none() {
            continue; // out of range of the call on this map
        }
        app.input(Input::MapCell {
            x: spot.x,
            y: spot.y,
        });
        let cues = app.take_cues();
        let cue = cues
            .iter()
            .find(|c| matches!(c.sound, Sound::Signal | Sound::Kill))
            .unwrap_or_else(|| panic!("no sound for the signal: {cues:?}"));
        assert_eq!(cue.pan.signum(), (spot.x - me.x).signum() as i8, "{cue:?}");
        app.game.entities.retain(|e| e.pid != pid);
    }
}
