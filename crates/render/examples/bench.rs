//! Times frame drawing. Usage: cargo run -p notsyncing-render --release --example bench
use notsyncing_render::Renderer;
use notsyncing_ui::{App, AppConfig, Input};

fn main() {
    let mut app = App::new(AppConfig {
        seed: 3,
        today: 1,
        profile: None,
    });
    let mut r = Renderer::new();
    for (name, w, h) in [
        ("title 1280x800", 1280, 800),
        ("title 1920x1080", 1920, 1080),
    ] {
        let start = std::time::Instant::now();
        for _ in 0..30 {
            r.update(&app, 33);
            r.draw(&app, w, h);
        }
        println!(
            "{name}: {:.1} ms per frame",
            start.elapsed().as_secs_f64() * 1000.0 / 30.0
        );
    }
    app.input(Input::Confirm);
    for (name, w, h) in [
        ("play 1280x800", 1280, 800),
        ("play 1920x1080", 1920, 1080),
        ("play 2560x1440", 2560, 1440),
        ("play phone 540x1100", 540, 1100),
    ] {
        let start = std::time::Instant::now();
        for _ in 0..30 {
            r.update(&app, 33);
            r.draw(&app, w, h);
        }
        println!(
            "{name}: {:.1} ms per frame",
            start.elapsed().as_secs_f64() * 1000.0 / 30.0
        );
    }
}
