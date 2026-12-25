use super::*;
use notsyncing_core::Region;
use notsyncing_ui::{AppConfig, Input};

const RATE: u32 = 44_100;

/// A mixer with the music off and the level settled, so that only effects
/// are heard.
fn effects_only() -> Mixer {
    let mut mixer = Mixer::new(RATE);
    mixer.set_levels(3, false);
    // The music fades out over a moment, and the room rings on a little.
    let mut warm = vec![0.0; 4 * RATE as usize];
    mixer.fill(&mut warm);
    let settled = &warm[warm.len() - RATE as usize..];
    assert!(
        settled.iter().all(|s| s.abs() < 1e-3),
        "nothing playing yet"
    );
    mixer
}

fn render(mixer: &mut Mixer, seconds: f32) -> Vec<f32> {
    let mut out = vec![0.0; (seconds * RATE as f32) as usize * 2];
    mixer.fill(&mut out);
    out
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum()
}

fn sides(samples: &[f32]) -> (f32, f32) {
    let left = samples.iter().step_by(2).map(|s| s * s).sum();
    let right = samples.iter().skip(1).step_by(2).map(|s| s * s).sum();
    (left, right)
}

#[test]
fn every_sound_is_heard_stays_in_range_and_ends() {
    for sound in Sound::ALL {
        let mut mixer = effects_only();
        mixer.play(Cue::centre(sound));
        assert_eq!(mixer.voices(), 1, "{sound:?}");
        let out = render(&mut mixer, 3.0);
        assert!(
            out.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
            "{sound:?}"
        );
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.02, "{sound:?} is inaudible: peak {peak}");
        assert!(peak < 0.95, "{sound:?} is too hot: peak {peak}");
        assert_eq!(mixer.voices(), 0, "{sound:?} never ends");
        // And once it has ended, with its echo, there is silence again.
        let tail = render(&mut mixer, 4.0);
        let last = &tail[tail.len() - RATE as usize..];
        assert!(last.iter().all(|s| s.abs() < 2e-3), "{sound:?} rings on");
    }
}

#[test]
fn sounds_come_from_where_they_happened() {
    let hear = |pan: i8| {
        let mut mixer = effects_only();
        mixer.play(Cue {
            sound: Sound::Hit,
            pan,
        });
        // Only the dry sound: the room's tail is on both sides.
        sides(&render(&mut mixer, 0.15))
    };
    let (l, r) = hear(-100);
    assert!(l > r * 8.0, "left: {l} vs {r}");
    let (l, r) = hear(100);
    assert!(r > l * 8.0, "right: {l} vs {r}");
    let (l, r) = hear(0);
    assert!((l / r - 1.0).abs() < 0.2, "middle: {l} vs {r}");
    // As loud at the side as in the middle.
    let (cl, cr) = hear(0);
    let (sl, sr) = hear(-100);
    assert!(((sl + sr) / (cl + cr) - 1.0).abs() < 0.25);
}

#[test]
fn a_burst_of_the_same_event_is_one_sound_and_a_pile_up_never_clips() {
    let mut mixer = effects_only();
    for _ in 0..50 {
        mixer.play(Cue::centre(Sound::Reclaim));
    }
    assert_eq!(mixer.voices(), 1);
    // After a moment it can be heard again.
    render(&mut mixer, 0.06);
    mixer.play(Cue::centre(Sound::Reclaim));
    assert_eq!(mixer.voices(), 2);

    // Everything at once, over and over, with the music at full tilt.
    let mut mixer = Mixer::new(RATE);
    mixer.set_levels(3, true);
    mixer.set_scene(Scene {
        mood: Mood::Floor(Region::Irq),
        pressure: 1000,
        hunted: true,
        boss: true,
        paused: false,
    });
    let mut peak = 0.0f32;
    for round in 0..40 {
        for sound in Sound::ALL {
            mixer.play(Cue {
                sound,
                pan: (round * 7 % 200 - 100) as i8,
            });
        }
        assert!(mixer.voices() <= MAX_VOICES);
        let out = render(&mut mixer, 0.1);
        assert!(out.iter().all(|s| s.is_finite()));
        peak = out.iter().fold(peak, |m, s| m.max(s.abs()));
    }
    assert!(peak <= 1.0, "peak {peak}");
    assert!(peak > 0.5, "and it is loud: {peak}");
}

#[test]
fn off_is_silent_and_the_level_setting_scales_everything() {
    let loudness = |level: u8| {
        let mut mixer = Mixer::new(RATE);
        mixer.set_levels(level, true);
        mixer.set_scene(Scene {
            mood: Mood::Floor(Region::Slab),
            pressure: 700,
            hunted: false,
            boss: false,
            paused: false,
        });
        render(&mut mixer, 1.0);
        mixer.play(Cue::centre(Sound::Kill));
        energy(&render(&mut mixer, 2.0))
    };
    assert_eq!(loudness(0), 0.0);
    let (low, medium, high) = (loudness(1), loudness(2), loudness(3));
    assert!(
        low > 0.0 && low < medium && medium < high,
        "{low} {medium} {high}"
    );
    // An out-of-range setting is the loudest, not a crash.
    assert_eq!(loudness(200), high);

    // Turning it off mid-sound fades out and then costs nothing.
    let mut mixer = Mixer::new(RATE);
    mixer.set_levels(3, true);
    render(&mut mixer, 1.0);
    mixer.play(Cue::centre(Sound::Death));
    mixer.set_levels(0, true);
    let fade = render(&mut mixer, 1.0);
    assert!(energy(&fade[..2000]) > 0.0, "it fades, it does not cut");
    let after = render(&mut mixer, 3.0);
    assert_eq!(energy(&after), 0.0);
    assert_eq!(mixer.voices(), 0, "sounds still run out while muted");
}

#[test]
fn music_can_be_turned_off_on_its_own() {
    let mut mixer = Mixer::new(RATE);
    mixer.set_levels(3, false);
    render(&mut mixer, 1.0);
    let quiet = render(&mut mixer, 2.0);
    assert!(energy(&quiet) < 1e-3, "no music: {}", energy(&quiet));
    mixer.play(Cue::centre(Sound::Fork));
    assert!(
        energy(&render(&mut mixer, 0.5)) > 0.1,
        "but effects still play"
    );

    mixer.set_levels(3, true);
    render(&mut mixer, 0.5);
    assert!(energy(&render(&mut mixer, 4.0)) > 1.0, "and it comes back");
}

#[test]
fn the_same_input_gives_the_same_samples() {
    let run = || {
        let mut mixer = Mixer::new(48_000);
        mixer.set_levels(2, true);
        mixer.set_scene(Scene {
            mood: Mood::Floor(Region::Stack),
            pressure: 820,
            hunted: true,
            boss: false,
            paused: false,
        });
        let mut all = Vec::new();
        for sound in [Sound::Hit, Sound::OomInvoked, Sound::Step, Sound::Signal] {
            mixer.play(Cue { sound, pan: -40 });
            let mut out = vec![0.0; 4096];
            mixer.fill(&mut out);
            all.extend(out);
        }
        all
    };
    assert_eq!(run(), run());
}

#[test]
fn sixteen_bit_output_matches_and_odd_buffers_are_safe() {
    let mut a = Mixer::new(RATE);
    let mut b = Mixer::new(RATE);
    for m in [&mut a, &mut b] {
        m.set_levels(3, true);
        m.play(Cue::centre(Sound::Win));
    }
    let mut floats = vec![0.0f32; 8192];
    let mut ints = vec![0i16; 8192];
    a.fill(&mut floats);
    b.fill_i16(&mut ints);
    for (f, i) in floats.iter().zip(&ints) {
        assert_eq!(*i, (f * f32::from(i16::MAX)) as i16);
    }
    assert!(ints.iter().any(|s| s.unsigned_abs() > 1000));

    // An odd length, an empty buffer and an absurd sample rate do not panic.
    let mut odd = vec![1.0f32; 7];
    a.fill(&mut odd);
    assert_eq!(odd[6], 0.0);
    a.fill(&mut []);
    b.fill_i16(&mut []);
    for rate in [0, 1, 8_000, 96_000, u32::MAX] {
        let mut mixer = Mixer::new(rate);
        mixer.play(Cue::centre(Sound::Exec));
        let mut out = vec![0.0; 2048];
        mixer.fill(&mut out);
        assert!(
            out.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
            "{rate}"
        );
        assert!((8_000..=192_000).contains(&mixer.sample_rate()));
    }
}

#[test]
fn it_is_fast_enough_to_run_live() {
    let mut mixer = Mixer::new(48_000);
    mixer.set_levels(3, true);
    mixer.set_scene(Scene {
        mood: Mood::Floor(Region::Irq),
        pressure: 1000,
        hunted: true,
        boss: true,
        paused: false,
    });
    let start = std::time::Instant::now();
    let mut out = vec![0.0; 9600];
    for i in 0..100 {
        if i % 3 == 0 {
            for sound in Sound::ALL.iter().take(20) {
                mixer.play(Cue::centre(*sound));
            }
        }
        mixer.fill(&mut out);
    }
    // Ten seconds of audio. Even unoptimised it must not take longer to
    // make than to play.
    let took = start.elapsed().as_secs_f32();
    assert!(took < 10.0, "ten seconds of sound took {took}s to make");
}

#[test]
fn the_game_drives_it_through_the_app() {
    let mut app = App::new(AppConfig {
        seed: 3,
        today: 20_000,
        profile: None,
    });
    let mut mixer = Mixer::new(RATE);
    assert_eq!(app.scene().mood, Mood::Menu);

    // Moving about the title menu and starting a run are both heard.
    app.input(Input::Move(notsyncing_core::Dir::S));
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuMove)]);
    app.input(Input::Move(notsyncing_core::Dir::N));
    app.input(Input::Confirm);
    let cues = app.take_cues();
    assert_eq!(
        cues.last(),
        Some(&Cue::centre(Sound::MenuSelect)),
        "{cues:?}"
    );
    assert!(matches!(app.scene().mood, Mood::Floor(Region::Heap)));
    assert!(app.scene().pressure > 300);

    // A fork is heard, and so is the pause menu opening and closing.
    app.input(Input::Sys(notsyncing_core::Syscall::Fork));
    assert!(app.take_cues().iter().any(|c| c.sound == Sound::Fork));
    app.input(Input::Cancel);
    assert!(app.scene().paused);
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuSelect)]);
    app.input(Input::Cancel);
    assert_eq!(app.take_cues(), vec![Cue::centre(Sound::MenuBack)]);
    assert!(!app.scene().paused);

    // Nothing is queued twice, and a frontend that never collects does not
    // let the queue grow without limit.
    assert!(app.take_cues().is_empty());
    for _ in 0..500 {
        app.input(Input::Wait);
        app.input(Input::Sys(notsyncing_core::Syscall::Madvise));
    }
    assert!(app.take_cues().len() <= 48);

    // And the mixer takes the lot in one call.
    app.input(Input::Sys(notsyncing_core::Syscall::Madvise));
    mixer.sync(&mut app);
    assert!(app.take_cues().is_empty());
    let out = render(&mut mixer, 1.0);
    assert!(energy(&out) > 0.0);
}
