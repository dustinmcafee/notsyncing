//! The desktop build of Not Syncing: the game in its own window.

// On Windows, do not open a console window behind the game.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;

use notsyncing_core::Dir;
use notsyncing_render::Renderer;
use notsyncing_ui::cli::{self, Args, Parsed, parse_keys};
use notsyncing_ui::storage::{self, Storage};
use notsyncing_ui::{App, AppConfig, Input};
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

const FRAME: Duration = Duration::from_millis(33);
const DEFAULT_SIZE: (u32, u32) = (1280, 800);

const USAGE: &str = "\
notsyncing - a roguelike where you are a process in a dying kernel

USAGE:
    notsyncing [OPTIONS]

OPTIONS:
    --seed <N>           Seed for the first run (decimal or 0x hex). Default: from the clock.
    --replay <FILE>      Play back a recorded run. The last run is always saved
                         as last.replay in the data directory.
    --size <WxH>         Window size in pixels. Default: 1280x800.
    --fullscreen         Start full screen. F11 toggles it.
    --data-dir <DIR>     Where the profile and recordings are kept.
                         Default: the platform's per-user data directory.
    --no-save            Do not read or write the profile or any recording.
    --mute               No sound, whatever the settings say.
    --screenshot <FILE>  Do not open a window. Apply --keys, write one frame
                         to FILE as a PNG and exit. Implies --no-save.
    --keys <KEYS>        Input script for --screenshot. Ordinary keys are typed
                         as-is; {enter} {esc} {tab} and {cell:X,Y} are also understood.
    --print-data-dir     Print the data directory and exit.
    -h, --help           Show this help.
    -V, --version        Show the version.
";

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn key_input(key: &Key) -> Option<Input> {
    Some(match key {
        Key::Named(named) => match named {
            NamedKey::ArrowUp => Input::Move(Dir::N),
            NamedKey::ArrowDown => Input::Move(Dir::S),
            NamedKey::ArrowLeft => Input::Move(Dir::W),
            NamedKey::ArrowRight => Input::Move(Dir::E),
            NamedKey::Home => Input::Move(Dir::NW),
            NamedKey::PageUp => Input::Move(Dir::NE),
            NamedKey::End => Input::Move(Dir::SW),
            NamedKey::PageDown => Input::Move(Dir::SE),
            NamedKey::Enter => Input::Confirm,
            NamedKey::Escape => Input::Cancel,
            NamedKey::Tab => Input::NextPanel,
            NamedKey::Space => Input::Wait,
            NamedKey::F1 => Input::Help,
            NamedKey::Backspace | NamedKey::Delete | NamedKey::Insert => Input::Other,
            _ => return None,
        },
        Key::Character(text) => {
            let c = text.chars().next()?;
            Input::from_char(c).unwrap_or(Input::Other)
        }
        _ => return None,
    })
}

struct Shell {
    app: App,
    renderer: Renderer,
    storage: Storage,
    args: Args,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    last: Instant,
    next_frame: Instant,
    cursor: (f32, f32),
    /// Whether Shift is held, which turns a move into a run.
    shift: bool,
    /// The sound output, if the machine has one and it is wanted.
    audio: Option<audio::Audio>,
    error: Option<String>,
}

impl Shell {
    fn persist(&mut self) {
        if let Some(profile) = self.app.take_save() {
            self.storage.save_profile(&profile);
        }
        if let Some(replay) = self.app.take_replay() {
            self.storage.save_replay(&replay);
        }
    }

    fn redraw(&mut self) -> Result<(), String> {
        let (Some(window), Some(surface)) = (self.window.as_ref(), self.surface.as_mut()) else {
            return Ok(());
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(()); // Minimised.
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_millis().min(250) as u32;
        self.last = now;
        self.app.tick(dt);
        match &self.audio {
            Some(audio) => audio.sync(&mut self.app),
            // Nobody to play them: let them go.
            None => drop(self.app.take_cues()),
        }
        self.renderer.update(&self.app, dt);
        self.renderer.draw(&self.app, size.width, size.height);

        surface.resize(w, h).map_err(|e| e.to_string())?;
        let mut buffer = surface.buffer_mut().map_err(|e| e.to_string())?;
        self.renderer.canvas().to_xrgb(&mut buffer);
        window.pre_present_notify();
        buffer.present().map_err(|e| e.to_string())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: String) {
        self.error.get_or_insert(error);
        event_loop.exit();
    }
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let (w, h) = self.args.size.unwrap_or(DEFAULT_SIZE);
        let mut attributes = Window::default_attributes()
            .with_title("Not Syncing")
            .with_inner_size(LogicalSize::new(f64::from(w), f64::from(h)))
            .with_min_inner_size(LogicalSize::new(480.0, 360.0));
        if self.args.fullscreen {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Rc::new(window),
            Err(e) => return self.fail(event_loop, format!("could not open a window: {e}")),
        };
        let surface = softbuffer::Context::new(window.clone())
            .and_then(|context| softbuffer::Surface::new(&context, window.clone()));
        match surface {
            Ok(surface) => self.surface = Some(surface),
            Err(e) => {
                return self.fail(
                    event_loop,
                    format!("could not create a drawing surface: {e}"),
                );
            }
        }
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(input) = self.renderer.input_at(self.cursor.0, self.cursor.1) {
                    self.app.input(input);
                }
            }
            WindowEvent::Touch(touch) if touch.phase == winit::event::TouchPhase::Started => {
                let (x, y) = (touch.location.x as f32, touch.location.y as f32);
                if let Some(input) = self.renderer.input_at(x, y) {
                    self.app.input(input);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if event.logical_key == Key::Named(NamedKey::F11) {
                    if let Some(window) = &self.window {
                        let next = window
                            .fullscreen()
                            .is_none()
                            .then_some(Fullscreen::Borderless(None));
                        window.set_fullscreen(next);
                    }
                } else if let Some(input) = key_input(&event.logical_key) {
                    self.app.input(input.with_shift(self.shift));
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.shift = modifiers.state().shift_key();
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw() {
                    self.fail(event_loop, format!("could not draw: {e}"));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.persist();
        if self.app.should_quit() {
            event_loop.exit();
            return;
        }
        // Something on screen is always moving a little, so keep a steady,
        // modest frame rate rather than waiting for input.
        let now = Instant::now();
        if now >= self.next_frame {
            self.next_frame = now + FRAME;
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
    }
}

/// Plays a key script with no window and writes the resulting frame.
fn screenshot(app: &mut App, args: &Args, path: &std::path::Path) -> Result<(), String> {
    let (w, h) = args.size.unwrap_or(DEFAULT_SIZE);
    let mut renderer = Renderer::new();
    let settle = |app: &mut App, renderer: &mut Renderer| {
        // A third of a second of frames: enough for motion to come to rest.
        for _ in 0..20 {
            app.tick(16);
            renderer.update(app, 16);
        }
    };
    renderer.draw(app, w, h);
    for input in parse_keys(&args.keys)? {
        app.input(input);
        settle(app, &mut renderer);
        renderer.draw(app, w, h);
    }
    settle(app, &mut renderer);
    renderer.draw(app, w, h);
    renderer.save_png(path)
}

fn fail(message: String) -> ExitCode {
    eprintln!("notsyncing: {message}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args = match cli::parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Run(args)) => args,
        Ok(Parsed::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Version) => {
            println!("notsyncing {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(e) => return fail(format!("{e}\nTry 'notsyncing --help'.")),
    };
    if args.print_data_dir {
        return match args.data_dir.clone().or_else(storage::default_dir) {
            Some(dir) => {
                println!("{}", dir.display());
                ExitCode::SUCCESS
            }
            None => fail("no data directory could be determined".to_string()),
        };
    }
    let headless = args.screenshot.is_some();
    let dir = if args.no_save || headless {
        None
    } else {
        args.data_dir.clone().or_else(storage::default_dir)
    };
    let mut storage = Storage::new(dir);
    let mut app = App::new(AppConfig {
        seed: args
            .seed
            .unwrap_or_else(|| notsyncing_core::rng::mix(now().as_nanos() as u64)),
        // A screenshot must not depend on the day it is taken.
        today: if headless {
            0
        } else {
            (now().as_secs() / 86_400) as u32
        },
        profile: storage.load_profile(),
    });
    if let Some(path) = &args.replay {
        let json = match storage::read_recording(path) {
            Ok(json) => json,
            Err(e) => return fail(e),
        };
        if let Err(e) = app.load_replay(&json) {
            return fail(format!("{}: {e}", path.display()));
        }
    }
    if let Some(path) = args.screenshot.clone() {
        return match screenshot(&mut app, &args, &path) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(e),
        };
    }

    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(e) => return fail(format!("could not start: {e}")),
    };
    // No sound device is no reason not to play.
    let audio = if args.mute {
        None
    } else {
        audio::Audio::start()
            .map_err(|e| eprintln!("notsyncing: playing without sound: {e}"))
            .ok()
    };
    let mut shell = Shell {
        app,
        renderer: Renderer::new(),
        storage,
        args,
        window: None,
        surface: None,
        last: Instant::now(),
        next_frame: Instant::now(),
        cursor: (0.0, 0.0),
        shift: false,
        audio,
        error: None,
    };
    let result = event_loop.run_app(&mut shell);
    shell.persist();
    if let Some(problem) = shell.storage.problem() {
        eprintln!("notsyncing: {problem}");
    }
    match (shell.error, result) {
        (Some(e), _) => fail(e),
        (None, Err(e)) => fail(e.to_string()),
        (None, Ok(())) => ExitCode::SUCCESS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::SmolStr;

    #[test]
    fn keys_translate_to_inputs() {
        assert_eq!(
            key_input(&Key::Named(NamedKey::ArrowUp)),
            Some(Input::Move(Dir::N))
        );
        assert_eq!(
            key_input(&Key::Named(NamedKey::PageDown)),
            Some(Input::Move(Dir::SE))
        );
        assert_eq!(
            key_input(&Key::Named(NamedKey::Enter)),
            Some(Input::Confirm)
        );
        assert_eq!(
            key_input(&Key::Named(NamedKey::Escape)),
            Some(Input::Cancel)
        );
        assert_eq!(key_input(&Key::Named(NamedKey::Space)), Some(Input::Wait));
        assert_eq!(key_input(&Key::Named(NamedKey::Shift)), None);
        assert_eq!(
            key_input(&Key::Character(SmolStr::new("h"))),
            Some(Input::Move(Dir::W))
        );
        assert_eq!(
            key_input(&Key::Character(SmolStr::new("?"))),
            Some(Input::Help)
        );
        assert_eq!(
            key_input(&Key::Character(SmolStr::new("Z"))),
            Some(Input::Other)
        );
    }
}
