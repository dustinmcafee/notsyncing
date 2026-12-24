//! Renders a set of screens to PNG files, for looking at.
//! Usage: cargo run -p notsyncing-render --release --example shots <dir> [seed]

use notsyncing_core::Dir;
use notsyncing_core::bot::Bot;
use notsyncing_render::Renderer;
use notsyncing_ui::{App, AppConfig, Input};
use std::path::Path;

fn shot(r: &mut Renderer, app: &mut App, dir: &Path, name: &str, w: u32, h: u32) {
    // Let motion settle the way it would on screen, then draw.
    for _ in 0..12 {
        app.tick(16);
        r.update(app, 16);
    }
    r.draw(app, w, h);
    let path = dir.join(format!("{name}.png"));
    r.save_png(&path).expect("writable directory");
    println!("{}", path.display());
}

/// Plays `turns` turns with the bot through the app's own input path.
fn play(app: &mut App, turns: usize) {
    let bot = Bot { explore: 60 };
    for _ in 0..turns {
        if app.game().is_over() {
            break;
        }
        let action = bot.choose(app.game());
        app.perform(action);
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: shots <dir> [seed]");
    let seed: u64 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).expect("creatable directory");
    let mut r = Renderer::new();
    let mut app = App::new(AppConfig {
        seed,
        today: 20_811,
        profile: None,
    });

    shot(&mut r, &mut app, dir, "title", 1280, 800);
    app.input(Input::Confirm);
    shot(&mut r, &mut app, dir, "play-start", 1280, 800);
    play(&mut app, 45);
    shot(&mut r, &mut app, dir, "play-mid", 1280, 800);
    play(&mut app, 80);
    shot(&mut r, &mut app, dir, "play-late", 1280, 800);
    shot(&mut r, &mut app, dir, "play-phone", 540, 1100);
    app.input(Input::Sheet);
    shot(&mut r, &mut app, dir, "sheet", 1280, 800);
    app.input(Input::Other);
    app.input(Input::Help);
    shot(&mut r, &mut app, dir, "help", 1280, 800);
    app.input(Input::Other);
    play(&mut app, 60_000);
    shot(&mut r, &mut app, dir, "end", 1280, 800);
    shot(&mut r, &mut app, dir, "end-phone", 540, 1100);
    app.input(Input::Cancel);
    shot(&mut r, &mut app, dir, "title-after", 1280, 800);
    shot(&mut r, &mut app, dir, "title-phone", 540, 1100);
    for (i, name) in [
        (2u16, "classes"),
        (3, "codex"),
        (4, "history"),
        (5, "settings"),
    ] {
        app.input(Input::Pick(i));
        if name == "codex" {
            app.input(Input::Move(Dir::S));
            app.input(Input::Move(Dir::S));
        }
        shot(&mut r, &mut app, dir, name, 1280, 800);
        if name == "codex" || name == "classes" {
            shot(&mut r, &mut app, dir, &format!("{name}-phone"), 540, 1100);
        }
        app.input(Input::Cancel);
    }
}
