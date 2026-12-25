//! Sound for Not Syncing.
//!
//! Everything heard is made here from oscillators and noise: there are no
//! sound files. A [`Mixer`] takes the cues the game queues and the scene it
//! describes, and fills buffers of stereo samples on demand. It knows
//! nothing about sound devices: the desktop program hands those buffers to
//! the system's audio output, the Android app to an `AudioTrack`, and the
//! tests just look at the numbers.

mod fx;
mod music;
mod patch;

use fx::Reverb;
use music::Music;
use notsyncing_ui::App;
pub use notsyncing_ui::{Cue, Mood, Scene, Sound};
use patch::{Layer, MAX_LAYERS, Wave, duration, lowpass, patch, wave};

/// Effects that can sound at once. Beyond this the oldest gives way.
const MAX_VOICES: usize = 20;
/// The same effect is not started twice within this long: a burst of
/// identical events is one sound, not a buzz.
const REPEAT_SECONDS: f32 = 0.045;
/// Master level for each setting of the sound option: off, low, medium, high.
const LEVELS: [f32; 4] = [0.0, 0.45, 0.72, 1.0];

/// One effect being played.
struct Voice {
    layers: &'static [Layer],
    frame: u32,
    frames: u32,
    phase: [f32; MAX_LAYERS],
    held: [f32; MAX_LAYERS],
    lp: [f32; MAX_LAYERS],
    rng: u32,
    left: f32,
    right: f32,
    send: f32,
}

impl Voice {
    fn new(cue: Cue, rate: f32, seed: u32) -> Voice {
        let (layers, send) = patch(cue.sound);
        // Equal power, so a sound is as loud at the side as in the middle.
        let angle = (f32::from(cue.pan) / 100.0 + 1.0) * std::f32::consts::FRAC_PI_4;
        Voice {
            layers,
            frame: 0,
            frames: (duration(layers) * rate) as u32,
            phase: [0.0; MAX_LAYERS],
            held: [0.0; MAX_LAYERS],
            lp: [0.0; MAX_LAYERS],
            rng: seed | 1,
            left: angle.cos(),
            right: angle.sin(),
            send,
        }
    }

    fn done(&self) -> bool {
        self.frame >= self.frames
    }

    fn next(&mut self, rate: f32) -> f32 {
        let t = self.frame as f32 / rate;
        self.frame += 1;
        let mut out = 0.0;
        for (i, layer) in self.layers.iter().enumerate() {
            let local = t - layer.at;
            if local < 0.0 || local >= layer.len {
                continue;
            }
            let x = local / layer.len;
            let level = (local / layer.attack).min(1.0) * (1.0 - x) * (1.0 - x);
            let freq = layer.from * (layer.to / layer.from).powf(x);
            let before = self.phase[i];
            self.phase[i] = (before + freq / rate).fract();
            let raw = if layer.wave == Wave::Noise {
                // A new random level each time the phase wraps.
                if self.phase[i] < before || local == 0.0 {
                    self.rng ^= self.rng << 13;
                    self.rng ^= self.rng >> 17;
                    self.rng ^= self.rng << 5;
                    self.held[i] = (self.rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
                }
                self.held[i]
            } else {
                wave(layer.wave, self.phase[i])
            };
            let sample = if layer.cutoff > 0.0 {
                self.lp[i] += lowpass(layer.cutoff, rate) * (raw - self.lp[i]);
                self.lp[i]
            } else {
                raw
            };
            out += sample * level * layer.gain;
        }
        out
    }
}

/// Turns cues and a scene into stereo samples.
pub struct Mixer {
    rate: f32,
    voices: Vec<Voice>,
    music: Music,
    reverb: Reverb,
    /// When each sound was last started, in frames.
    last: [u64; Sound::ALL.len()],
    frames: u64,
    level: f32,
    level_goal: f32,
    music_level: f32,
    music_goal: f32,
    scratch: Vec<f32>,
}

impl Mixer {
    /// A mixer producing samples at `sample_rate` hertz.
    pub fn new(sample_rate: u32) -> Mixer {
        let rate = sample_rate.clamp(8_000, 192_000) as f32;
        Mixer {
            rate,
            voices: Vec::with_capacity(MAX_VOICES),
            music: Music::new(rate),
            reverb: Reverb::new(rate),
            last: [u64::MAX; Sound::ALL.len()],
            frames: 0,
            level: 0.0,
            level_goal: LEVELS[2],
            music_level: 1.0,
            music_goal: 1.0,
            scratch: Vec::new(),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate as u32
    }

    /// How many effects are sounding.
    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    /// Starts an effect.
    pub fn play(&mut self, cue: Cue) {
        let index = Sound::ALL.iter().position(|s| *s == cue.sound).unwrap_or(0);
        let since = self.frames.wrapping_sub(self.last[index]);
        if self.last[index] != u64::MAX && (since as f32) < REPEAT_SECONDS * self.rate {
            return;
        }
        self.last[index] = self.frames;
        if self.voices.len() >= MAX_VOICES {
            // The one nearest its end is the one least missed.
            let nearest = self
                .voices
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| v.frames.saturating_sub(v.frame))
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.voices.swap_remove(nearest);
        }
        let seed = (self.frames as u32).wrapping_mul(2_654_435_761) ^ (index as u32 + 1) << 16;
        self.voices.push(Voice::new(cue, self.rate, seed));
    }

    /// Tells the soundtrack what is going on.
    pub fn set_scene(&mut self, scene: Scene) {
        self.music.set_scene(scene);
    }

    /// The sound option (0 is off, 3 the loudest) and whether music plays.
    pub fn set_levels(&mut self, sound: u8, music: bool) {
        self.level_goal = LEVELS[usize::from(sound).min(LEVELS.len() - 1)];
        self.music_goal = if music { 1.0 } else { 0.0 };
    }

    /// Takes everything the app has queued since last time: its cues, its
    /// scene and its sound settings.
    pub fn sync(&mut self, app: &mut App) {
        for cue in app.take_cues() {
            self.play(cue);
        }
        self.set_scene(app.scene());
        self.set_levels(app.sound_level(), app.music_on());
    }

    /// Fills `out` with interleaved stereo samples in `-1.0..=1.0`: left,
    /// right, left, right. A trailing odd sample is left silent.
    pub fn fill(&mut self, out: &mut [f32]) {
        let rate = self.rate;
        // With the sound off there is nothing to work out, only time to pass.
        if self.level_goal == 0.0 && self.level < 1e-4 {
            self.level = 0.0;
            out.fill(0.0);
            self.frames += (out.len() / 2) as u64;
            for voice in &mut self.voices {
                voice.frame = voice.frame.saturating_add((out.len() / 2) as u32);
            }
            self.voices.retain(|v| !v.done());
            return;
        }
        let glide = 1.0 / (0.05 * rate);
        for frame in out.chunks_mut(2) {
            self.level += (self.level_goal - self.level) * glide;
            self.music_level += (self.music_goal - self.music_level) * glide;

            let (mut left, mut right, mut send) = (0.0f32, 0.0f32, 0.0f32);
            for voice in &mut self.voices {
                let sample = voice.next(rate);
                left += sample * voice.left;
                right += sample * voice.right;
                send += sample * voice.send;
            }
            if self.music_level > 1e-4 {
                let (l, r, s) = self.music.next();
                left += l * self.music_level * 0.8;
                right += r * self.music_level * 0.8;
                send += s * self.music_level * 0.8;
            }
            let (wet_l, wet_r) = self.reverb.next(send * 0.5);
            left = soft_clip((left + wet_l) * self.level);
            right = soft_clip((right + wet_r) * self.level);

            self.frames += 1;
            match frame {
                [l, r] => (*l, *r) = (left, right),
                [odd] => *odd = 0.0,
                _ => {}
            }
        }
        self.voices.retain(|v| !v.done());
    }

    /// The same as [`Mixer::fill`], as 16-bit samples.
    pub fn fill_i16(&mut self, out: &mut [i16]) {
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.resize(out.len(), 0.0);
        self.fill(&mut scratch);
        for (o, s) in out.iter_mut().zip(&scratch) {
            *o = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        }
        self.scratch = scratch;
    }
}

/// Rounds off anything loud and keeps everything within range, so that a
/// pile-up of sounds gets thicker and never crackles.
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    (x * (27.0 + x * x) / (27.0 + 9.0 * x * x)).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests;
