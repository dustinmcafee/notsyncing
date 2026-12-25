//! The soundtrack, made up as it goes.
//!
//! Nothing here is recorded or written down in advance. A step sequencer
//! runs sixteen steps to the bar and, on each one, decides what to play:
//! a pad holding a chord, a bass, a melody that wanders up and down a scale,
//! and drums that only join once things are getting tight. Every region has
//! its own key, scale and pace. Memory pressure is the conductor: as it
//! climbs the tempo rises, the filter opens, the melody gets busier and the
//! drums come in; when the OOM killer is after you a heartbeat and a sour
//! high note sit on top of everything.

use crate::fx::PingPong;
use crate::patch::lowpass;
use notsyncing_core::Region;
use notsyncing_ui::{Mood, Scene};
use std::f32::consts::TAU;

const PENTATONIC: &[i32] = &[0, 3, 5, 7, 10];
const AEOLIAN: &[i32] = &[0, 2, 3, 5, 7, 8, 10];
const DORIAN: &[i32] = &[0, 2, 3, 5, 7, 9, 10];
const PHRYGIAN: &[i32] = &[0, 1, 3, 5, 7, 8, 10];
const HARMONIC: &[i32] = &[0, 2, 3, 5, 7, 8, 11];
const LOCRIAN: &[i32] = &[0, 1, 3, 5, 6, 8, 10];
const MAJOR: &[i32] = &[0, 2, 4, 7, 9];

/// What a mood sounds like before pressure has its say.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Key {
    /// The home note, as a MIDI note number.
    root: i32,
    scale: &'static [i32],
    bpm: f32,
    /// How likely the melody is to play on any one step.
    busy: f32,
    /// How open the pad's filter is, 0 to 1.
    bright: f32,
}

fn key_of(mood: Mood) -> Key {
    let k = |root, scale, bpm, busy, bright| Key {
        root,
        scale,
        bpm,
        busy,
        bright,
    };
    match mood {
        Mood::Menu => k(45, AEOLIAN, 66.0, 0.28, 0.35),
        Mood::Floor(Region::Heap) => k(50, PENTATONIC, 76.0, 0.34, 0.45),
        Mood::Floor(Region::Stack) => k(52, PHRYGIAN, 84.0, 0.38, 0.40),
        Mood::Floor(Region::Libs) => k(45, DORIAN, 88.0, 0.44, 0.55),
        Mood::Floor(Region::PageCache) => k(54, AEOLIAN, 92.0, 0.44, 0.45),
        Mood::Floor(Region::Gate) => k(48, HARMONIC, 100.0, 0.48, 0.50),
        Mood::Floor(Region::Slab) => k(55, PENTATONIC, 96.0, 0.50, 0.50),
        Mood::Floor(Region::Irq) => k(47, LOCRIAN, 116.0, 0.60, 0.60),
        Mood::Floor(Region::Ring) => k(49, HARMONIC, 108.0, 0.54, 0.55),
        Mood::Ended { won: true } => k(48, MAJOR, 84.0, 0.62, 0.80),
        Mood::Ended { won: false } => k(41, AEOLIAN, 52.0, 0.0, 0.15),
    }
}

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// The scale degrees the four bars of a phrase sit on.
const PHRASE: [usize; 4] = [0, 0, 3, 4];
const STEPS: u32 = 16;
/// Notes of the melody that can sound at once.
const PLUCKS: usize = 4;

#[derive(Clone, Copy, Default)]
struct Pluck {
    freq: f32,
    phase: f32,
    level: f32,
    lp: f32,
    pan: f32,
}

pub(crate) struct Music {
    rate: f32,
    key: Key,
    scene: Scene,
    // Smoothed versions of what the scene asks for, so nothing jumps.
    pressure: f32,
    hunted: f32,
    boss: f32,
    paused: f32,
    // The sequencer.
    until_step: f32,
    step: u32,
    bar: u32,
    rng: u32,
    walk: i32,
    // The pad: three notes, two slightly detuned saws each.
    pad_freq: [f32; 3],
    pad_goal: [f32; 3],
    pad_phase: [f32; 6],
    pad_lp: [f32; 2],
    lfo: f32,
    // The bass.
    bass_freq: f32,
    bass_phase: f32,
    bass_level: f32,
    // The drums.
    kick_t: f32,
    kick_phase: f32,
    hat_level: f32,
    hat_lp: f32,
    // The melody and its echo.
    plucks: [Pluck; PLUCKS],
    next_pluck: usize,
    echo: PingPong,
    // The sour note that means you are being hunted.
    dread_phase: f32,
}

/// One frame of music: left, right, and what to send to the reverb.
pub(crate) type Frame = (f32, f32, f32);

impl Music {
    pub(crate) fn new(rate: f32) -> Music {
        let scene = Scene {
            mood: Mood::Menu,
            pressure: 0,
            hunted: false,
            boss: false,
            paused: false,
        };
        let key = key_of(scene.mood);
        let mut music = Music {
            rate,
            key,
            scene,
            pressure: 0.0,
            hunted: 0.0,
            boss: 0.0,
            paused: 0.0,
            until_step: 0.0,
            step: STEPS - 1,
            bar: 3,
            rng: 0x9E37_79B9,
            walk: 4,
            pad_freq: [0.0; 3],
            pad_goal: [0.0; 3],
            pad_phase: [0.0, 0.31, 0.62, 0.17, 0.48, 0.79],
            pad_lp: [0.0; 2],
            lfo: 0.0,
            bass_freq: hz(key.root as f32 - 12.0),
            bass_phase: 0.0,
            bass_level: 0.0,
            kick_t: f32::MAX,
            kick_phase: 0.0,
            hat_level: 0.0,
            hat_lp: 0.0,
            plucks: [Pluck::default(); PLUCKS],
            next_pluck: 0,
            echo: PingPong::new(rate, 0.36, 0.42),
            dread_phase: 0.0,
        };
        music.chord();
        music.pad_freq = music.pad_goal;
        music
    }

    pub(crate) fn set_scene(&mut self, scene: Scene) {
        if scene.mood != self.scene.mood {
            // A new place: its key takes over from the next step, and the
            // phrase starts again.
            self.key = key_of(scene.mood);
            self.bar = 3;
            self.step = STEPS - 1;
            self.walk = self.key.scale.len() as i32;
        }
        self.scene = scene;
    }

    /// How fast it is going right now, in beats a minute.
    pub(crate) fn tempo(&self) -> f32 {
        self.key.bpm * (1.0 + 0.35 * self.pressure) * (1.0 + 0.06 * self.boss)
    }

    fn random(&mut self) -> f32 {
        // xorshift32
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The MIDI note of a scale degree, counting up through the octaves.
    fn degree(&self, degree: i32) -> i32 {
        let n = self.key.scale.len() as i32;
        self.key.root + 12 * degree.div_euclid(n) + self.key.scale[degree.rem_euclid(n) as usize]
    }

    /// Points the pad at this bar's chord.
    fn chord(&mut self) {
        let n = self.key.scale.len();
        let home = (PHRASE[(self.bar % 4) as usize] % n) as i32;
        // Stacked thirds in a seven-note scale; in a five-note one the
        // neighbouring notes already sound open.
        let (third, fifth) = if n >= 7 { (2, 4) } else { (1, 3) };
        self.pad_goal = [
            hz(self.degree(home) as f32 - 12.0),
            hz(self.degree(home + third) as f32),
            hz(self.degree(home + fifth) as f32),
        ];
        self.bass_freq = hz(self.degree(home) as f32 - 24.0);
    }

    /// Decides what plays on a step.
    fn on_step(&mut self) {
        self.step = (self.step + 1) % STEPS;
        if self.step == 0 {
            self.bar = (self.bar + 1) % 4;
            self.chord();
        }
        let step = self.step;
        let (p, hunted, boss) = (self.pressure, self.hunted > 0.5, self.boss > 0.5);
        let silent = self.key.busy == 0.0;

        // Bass: the root on the bar, more of it as pressure builds.
        let bass = match step {
            0 => true,
            10 => !silent,
            6 => p > 0.35,
            3 | 13 => p > 0.7 || boss,
            _ => false,
        };
        if bass && !silent {
            self.bass_level = 1.0;
        }

        // Kick: four to the floor once it is tense; a heartbeat when hunted.
        let kick = if hunted {
            matches!(step, 0 | 3 | 8 | 11)
        } else {
            (p > 0.6 || boss) && step.is_multiple_of(4)
        };
        if kick && !silent {
            self.kick_t = 0.0;
            self.kick_phase = 0.0;
        }

        // Hats: off-beats from the middle of the range, every step near the top.
        let hat = (p > 0.45 && step % 4 == 2) || p > 0.82;
        if hat && !silent {
            self.hat_level = if step.is_multiple_of(2) { 1.0 } else { 0.55 };
        }

        // The melody: a walk up and down the scale, busier under pressure,
        // always landing on the home note at the top of a phrase.
        let busy = self.key.busy + 0.38 * p + 0.1 * self.boss;
        let play = !silent && (self.random() < busy || (step == 0 && self.bar == 0));
        if play {
            let n = self.key.scale.len() as i32;
            let jump = [-2, -1, -1, 1, 1, 2, 3][(self.random() * 7.0) as usize % 7];
            self.walk = (self.walk + jump).clamp(0, 2 * n + 2);
            if step == 0 && self.bar == 0 {
                self.walk = n;
            }
            let note = self.degree(self.walk) + 12;
            let pan = self.random() * 1.2 - 0.6;
            self.plucks[self.next_pluck] = Pluck {
                freq: hz(note as f32),
                phase: 0.0,
                level: if step.is_multiple_of(4) { 1.0 } else { 0.7 },
                lp: 0.0,
                pan,
            };
            self.next_pluck = (self.next_pluck + 1) % PLUCKS;
        }
    }

    pub(crate) fn next(&mut self) -> Frame {
        let rate = self.rate;
        // Ease towards what the scene asks for.
        let ease = |now: &mut f32, goal: f32, seconds: f32| {
            *now += (goal - *now) / (seconds * rate);
        };
        ease(
            &mut self.pressure,
            f32::from(self.scene.pressure) / 1000.0,
            1.5,
        );
        ease(
            &mut self.hunted,
            f32::from(u8::from(self.scene.hunted)),
            0.4,
        );
        ease(&mut self.boss, f32::from(u8::from(self.scene.boss)), 0.8);
        ease(
            &mut self.paused,
            f32::from(u8::from(self.scene.paused)),
            0.25,
        );
        let p = self.pressure;

        self.until_step -= 1.0;
        if self.until_step <= 0.0 {
            self.until_step += rate * 60.0 / self.tempo() / 4.0;
            self.on_step();
        }

        // --- pad
        self.lfo = (self.lfo + 0.07 / rate).fract();
        let wobble = (self.lfo * TAU).sin();
        let mut pad = 0.0;
        for note in 0..3 {
            self.pad_freq[note] += (self.pad_goal[note] - self.pad_freq[note]) / (0.12 * rate);
            for (voice, detune) in [(note * 2, 0.997), (note * 2 + 1, 1.004)] {
                let phase = &mut self.pad_phase[voice];
                *phase = (*phase + self.pad_freq[note] * detune / rate).fract();
                pad += 2.0 * *phase - 1.0;
            }
        }
        let open = (self.key.bright + 0.5 * p).min(1.0) * (1.0 - 0.6 * self.paused);
        let cutoff = 220.0 + 2600.0 * open * open + 180.0 * wobble;
        let a = lowpass(cutoff, rate);
        self.pad_lp[0] += a * (pad / 6.0 - self.pad_lp[0]);
        self.pad_lp[1] += a * (self.pad_lp[0] - self.pad_lp[1]);
        let pad = self.pad_lp[1] * 0.42;

        // --- bass
        self.bass_phase = (self.bass_phase + self.bass_freq / rate).fract();
        self.bass_level *= 1.0 - 5.0 / rate;
        let body = (self.bass_phase * TAU).sin();
        let bass = (body + 0.3 * (self.bass_phase * 2.0 * TAU).sin()) * self.bass_level * 0.30;

        // --- kick
        let mut kick = 0.0;
        if self.kick_t < 0.28 {
            let freq = 46.0 + 110.0 * (-self.kick_t * 38.0).exp();
            self.kick_phase += freq / rate;
            kick = (self.kick_phase * TAU).sin() * (1.0 - self.kick_t / 0.28).powi(2) * 0.55;
            self.kick_t += 1.0 / rate;
        }

        // --- hat
        let noise = self.random() * 2.0 - 1.0;
        self.hat_lp += lowpass(5200.0, rate) * (noise - self.hat_lp);
        let hat = (noise - self.hat_lp) * self.hat_level * 0.10;
        self.hat_level *= 1.0 - 38.0 / rate;

        // --- melody
        let (mut lead_l, mut lead_r) = (0.0, 0.0);
        for pluck in &mut self.plucks {
            if pluck.level < 0.001 {
                continue;
            }
            pluck.phase = (pluck.phase + pluck.freq / rate).fract();
            let raw =
                0.65 * (4.0 * (pluck.phase - 0.5).abs() - 1.0) + 0.35 * (2.0 * pluck.phase - 1.0);
            // The filter closes as the note dies, like a plucked string.
            let cut = lowpass(500.0 + 5200.0 * pluck.level * (0.5 + 0.5 * open), rate);
            pluck.lp += cut * (raw - pluck.lp);
            let out = pluck.lp * pluck.level * 0.20;
            pluck.level *= 1.0 - 4.2 / rate;
            lead_l += out * (0.5 - 0.5 * pluck.pan);
            lead_r += out * (0.5 + 0.5 * pluck.pan);
        }
        let (echo_l, echo_r) = self.echo.next((lead_l + lead_r) * 0.5);

        // --- dread
        self.dread_phase = (self.dread_phase + hz(self.key.root as f32 + 25.0) / rate).fract();
        let tremble = 0.6 + 0.4 * (self.lfo * 85.0 * TAU).sin();
        let dread = (self.dread_phase * TAU).sin() * self.hunted * tremble * 0.07;

        // A menu over the game pulls the whole thing back.
        let duck = 1.0 - 0.45 * self.paused;
        let centre = bass + kick + dread;
        let left = (pad + centre + hat * 0.8 + lead_l + echo_l * 0.6) * duck;
        let right = (pad + centre + hat * 1.2 + lead_r + echo_r * 0.6) * duck;
        let send = (pad * 0.5 + (lead_l + lead_r) * 0.6 + hat * 0.3) * duck;
        (left, right, send)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(mood: Mood, pressure: u16) -> Scene {
        Scene {
            mood,
            pressure,
            hunted: false,
            boss: false,
            paused: false,
        }
    }

    fn play(music: &mut Music, seconds: f32) -> (f32, f32) {
        let (mut energy, mut peak) = (0.0f32, 0.0f32);
        for _ in 0..(seconds * music.rate) as usize {
            let (l, r, send) = music.next();
            assert!(l.is_finite() && r.is_finite() && send.is_finite());
            energy += l * l + r * r;
            peak = peak.max(l.abs()).max(r.abs());
        }
        (energy, peak)
    }

    #[test]
    fn every_mood_has_a_key_in_a_playable_range() {
        let mut moods = vec![
            Mood::Menu,
            Mood::Ended { won: true },
            Mood::Ended { won: false },
        ];
        moods.extend(Region::ALL.map(Mood::Floor));
        let mut keys = Vec::new();
        for mood in moods {
            let key = key_of(mood);
            assert!((36..=60).contains(&key.root), "{mood:?}");
            assert!((45.0..=130.0).contains(&key.bpm), "{mood:?}");
            assert!(key.scale[0] == 0 && key.scale.windows(2).all(|w| w[0] < w[1]));
            assert!(key.scale.iter().all(|s| (0..12).contains(s)));
            keys.push((key.root, key.scale.as_ptr(), key.bpm as u32));
        }
        // No two regions sound alike on paper.
        let floors = &keys[3..];
        for (i, a) in floors.iter().enumerate() {
            for b in &floors[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn notes_climb_the_scale_through_the_octaves() {
        let music = Music::new(48_000.0);
        let n = music.key.scale.len() as i32;
        assert_eq!(music.degree(0), music.key.root);
        assert_eq!(music.degree(n), music.key.root + 12);
        assert_eq!(
            music.degree(-1),
            music.key.root - 12 + music.key.scale[n as usize - 1]
        );
        for d in -8..20 {
            assert!(music.degree(d) < music.degree(d + 1));
        }
        assert!((hz(69.0) - 440.0).abs() < 0.01);
        assert!((hz(57.0) - 220.0).abs() < 0.01);
    }

    #[test]
    fn it_plays_and_stays_in_range_in_every_mood() {
        for region in Region::ALL {
            let mut music = Music::new(44_100.0);
            music.set_scene(Scene {
                mood: Mood::Floor(region),
                pressure: 1000,
                hunted: true,
                boss: true,
                paused: false,
            });
            let (energy, peak) = play(&mut music, 6.0);
            assert!(energy > 1.0, "{region:?} is silent");
            assert!(peak < 1.6, "{region:?} peaks at {peak}");
        }
    }

    #[test]
    fn pressure_speeds_it_up_and_fills_it_out() {
        let mut calm = Music::new(44_100.0);
        calm.set_scene(scene(Mood::Floor(Region::Heap), 0));
        let mut tense = Music::new(44_100.0);
        tense.set_scene(scene(Mood::Floor(Region::Heap), 1000));
        let (quiet, _) = play(&mut calm, 12.0);
        let (loud, _) = play(&mut tense, 12.0);
        assert!(tense.tempo() > calm.tempo() * 1.25);
        assert!(loud > quiet * 1.3, "{loud} vs {quiet}");
    }

    #[test]
    fn a_new_region_changes_key_and_a_pause_pulls_it_back() {
        let mut music = Music::new(44_100.0);
        music.set_scene(scene(Mood::Floor(Region::Heap), 500));
        play(&mut music, 2.0);
        let heap = music.key;
        music.set_scene(scene(Mood::Floor(Region::Irq), 500));
        assert_ne!(music.key, heap);
        assert!(music.tempo() > heap.bpm);

        let (open, _) = play(&mut music, 8.0);
        music.set_scene(Scene {
            paused: true,
            ..scene(Mood::Floor(Region::Irq), 500)
        });
        play(&mut music, 1.0);
        let (ducked, _) = play(&mut music, 8.0);
        assert!(ducked < open * 0.6, "{ducked} vs {open}");
    }

    #[test]
    fn a_death_leaves_only_a_low_drone() {
        let mut music = Music::new(44_100.0);
        music.set_scene(scene(Mood::Ended { won: false }, 0));
        play(&mut music, 3.0);
        assert!(music.plucks.iter().all(|p| p.level < 0.001), "no melody");
        assert!(music.bass_level < 0.001 && music.hat_level < 0.001);
        let (energy, _) = play(&mut music, 2.0);
        assert!(energy > 0.01, "but the pad is still there");
    }

    #[test]
    fn the_same_scene_always_plays_the_same_music() {
        let run = || {
            let mut music = Music::new(48_000.0);
            music.set_scene(scene(Mood::Floor(Region::Libs), 640));
            (0..48_000).map(|_| music.next().0).collect::<Vec<f32>>()
        };
        assert_eq!(run(), run());
    }
}
