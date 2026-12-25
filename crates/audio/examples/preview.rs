//! Writes a minute and a half of the game's sound to a WAV file, so it can
//! be listened to without playing: the title music, a quiet floor, pressure
//! building, the OOM killer, a guardian, a death and an escape.
//!
//! Usage: cargo run -p notsyncing-audio --release --example preview [FILE]

use notsyncing_audio::{Cue, Mixer, Mood, Scene, Sound};
use notsyncing_core::Region;
use std::io::Write;

const RATE: u32 = 48_000;

struct Tape {
    mixer: Mixer,
    samples: Vec<i16>,
}

impl Tape {
    fn scene(&mut self, mood: Mood, pressure: u16, hunted: bool, boss: bool) {
        self.mixer.set_scene(Scene {
            mood,
            pressure,
            hunted,
            boss,
            paused: false,
        });
    }

    fn run(&mut self, seconds: f32) {
        let mut out = vec![0i16; (seconds * RATE as f32) as usize * 2];
        self.mixer.fill_i16(&mut out);
        self.samples.extend(out);
    }

    /// Plays these sounds one after another, `gap` seconds apart.
    fn play(&mut self, gap: f32, sounds: &[(Sound, i8)]) {
        for &(sound, pan) in sounds {
            self.mixer.play(Cue { sound, pan });
            self.run(gap);
        }
    }
}

fn main() -> std::io::Result<()> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "notsyncing-preview.wav".to_string());
    let mut tape = Tape {
        mixer: Mixer::new(RATE),
        samples: Vec::new(),
    };
    tape.mixer.set_levels(3, true);

    // The title, and a walk through its menu.
    tape.scene(Mood::Menu, 0, false, false);
    tape.run(6.0);
    tape.play(
        0.35,
        &[
            (Sound::MenuMove, 0),
            (Sound::MenuMove, 0),
            (Sound::MenuSelect, 0),
        ],
    );

    // A quiet first floor.
    let heap = Mood::Floor(Region::Heap);
    tape.scene(heap, 450, false, false);
    tape.run(5.0);
    tape.play(
        0.45,
        &[
            (Sound::Step, 0),
            (Sound::Step, 0),
            (Sound::Wake, 60),
            (Sound::Signal, 60),
            (Sound::Hit, 40),
            (Sound::Hurt, 0),
            (Sound::Hit, 30),
            (Sound::Kill, 30),
            (Sound::Pages, 0),
            (Sound::Learn, 0),
            (Sound::Fork, 0),
            (Sound::Map, -50),
        ],
    );

    // Pressure climbs, the map starts to go, and then it arrives.
    for pressure in [600u16, 700, 800, 880] {
        tape.scene(heap, pressure, false, false);
        tape.play(1.2, &[(Sound::Reclaim, -70), (Sound::Reclaim, 50)]);
        if pressure == 800 {
            tape.play(1.0, &[(Sound::Pressure, 0)]);
        }
    }
    tape.scene(heap, 930, true, false);
    tape.play(8.0, &[(Sound::OomInvoked, 80)]);
    tape.play(
        0.5,
        &[(Sound::Shed, 0), (Sound::Shed, 0), (Sound::OomDone, 0)],
    );

    // Down, to a guardian.
    tape.play(1.5, &[(Sound::Descend, 0)]);
    tape.scene(Mood::Floor(Region::Gate), 520, false, true);
    tape.run(6.0);
    tape.play(
        0.5,
        &[
            (Sound::Hit, -20),
            (Sound::Hurt, 0),
            (Sound::Sigkill, -20),
            (Sound::Kill, -20),
        ],
    );
    tape.play(2.5, &[(Sound::GateOpen, 0)]);

    // A death.
    tape.play(0.3, &[(Sound::Hurt, 0), (Sound::Hurt, 0)]);
    tape.mixer.play(Cue::centre(Sound::Death));
    tape.scene(Mood::Ended { won: false }, 0, false, false);
    tape.run(6.0);

    // And an escape.
    tape.scene(Mood::Floor(Region::Ring), 700, false, true);
    tape.run(5.0);
    tape.mixer.play(Cue::centre(Sound::Win));
    tape.scene(Mood::Ended { won: true }, 0, false, false);
    tape.run(8.0);

    // A plain 16-bit stereo WAV.
    let data_len = (tape.samples.len() * 2) as u32;
    let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + data_len).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?; // PCM
    file.write_all(&2u16.to_le_bytes())?; // channels
    file.write_all(&RATE.to_le_bytes())?;
    file.write_all(&(RATE * 4).to_le_bytes())?; // bytes a second
    file.write_all(&4u16.to_le_bytes())?; // bytes a frame
    file.write_all(&16u16.to_le_bytes())?; // bits a sample
    file.write_all(b"data")?;
    file.write_all(&data_len.to_le_bytes())?;
    for sample in &tape.samples {
        file.write_all(&sample.to_le_bytes())?;
    }
    file.flush()?;

    let seconds = tape.samples.len() as f32 / 2.0 / RATE as f32;
    let peak = tape
        .samples
        .iter()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    println!(
        "{path}: {seconds:.0} s, peak {:.0}% of full scale",
        f32::from(peak) / 327.67
    );
    Ok(())
}
