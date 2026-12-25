//! The sound effects, each described as a few layered oscillators.
//!
//! A layer is one oscillator with a pitch that glides from one frequency to
//! another, a quick attack and a decay to silence, and optionally a low-pass
//! filter. Stacking two to four of them (a body, a click of noise, a thump
//! underneath) is what makes a sound read as a hit or a door or a horn and
//! not as a beep.

use notsyncing_ui::Sound;
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Wave {
    Sine,
    Tri,
    Saw,
    Square,
    /// Sample-and-hold noise: a new random level `frequency` times a
    /// second, so the frequency sets how bright the noise is.
    Noise,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layer {
    pub wave: Wave,
    /// Frequency at the start and at the end, in hertz.
    pub from: f32,
    pub to: f32,
    /// When it starts, how long it takes to reach full level, and how long
    /// it lasts, in seconds.
    pub at: f32,
    pub attack: f32,
    pub len: f32,
    pub gain: f32,
    /// Low-pass cutoff in hertz; zero for none.
    pub cutoff: f32,
}

/// The most layers any sound has.
pub(crate) const MAX_LAYERS: usize = 4;

const fn l(wave: Wave, from: f32, to: f32, at: f32, len: f32, gain: f32, cutoff: f32) -> Layer {
    Layer {
        wave,
        from,
        to,
        at,
        attack: 0.004,
        len,
        gain,
        cutoff,
    }
}

/// A layer that swells in over `attack` seconds, for horns and pads.
const fn swell(mut layer: Layer, attack: f32) -> Layer {
    layer.attack = attack;
    layer
}

use Wave::{Noise, Saw, Sine, Square, Tri};

/// A sound's layers, and how much of it goes to the reverb.
pub(crate) fn patch(sound: Sound) -> (&'static [Layer], f32) {
    match sound {
        Sound::MenuMove => (
            const {
                &[
                    l(Tri, 880.0, 880.0, 0.0, 0.045, 0.22, 0.0),
                    l(Sine, 1760.0, 1760.0, 0.0, 0.03, 0.08, 0.0),
                ]
            },
            0.10,
        ),
        Sound::MenuSelect => (
            const {
                &[
                    l(Tri, 660.0, 990.0, 0.0, 0.09, 0.26, 0.0),
                    l(Sine, 1320.0, 1980.0, 0.03, 0.13, 0.12, 0.0),
                ]
            },
            0.20,
        ),
        Sound::MenuBack => (
            const {
                &[
                    l(Tri, 620.0, 410.0, 0.0, 0.11, 0.24, 0.0),
                    l(Sine, 310.0, 205.0, 0.0, 0.11, 0.12, 0.0),
                ]
            },
            0.15,
        ),
        Sound::Step => (
            const {
                &[
                    l(Noise, 1100.0, 500.0, 0.0, 0.035, 0.07, 1200.0),
                    l(Sine, 115.0, 70.0, 0.0, 0.045, 0.10, 0.0),
                ]
            },
            0.08,
        ),
        Sound::Bump => (
            const {
                &[
                    l(Sine, 140.0, 70.0, 0.0, 0.09, 0.38, 0.0),
                    l(Noise, 500.0, 300.0, 0.0, 0.05, 0.10, 800.0),
                ]
            },
            0.10,
        ),
        Sound::Hit => (
            const {
                &[
                    l(Noise, 3200.0, 700.0, 0.0, 0.08, 0.30, 4500.0),
                    l(Saw, 230.0, 90.0, 0.0, 0.13, 0.30, 1900.0),
                    l(Sine, 95.0, 45.0, 0.0, 0.15, 0.50, 0.0),
                ]
            },
            0.22,
        ),
        Sound::Hurt => (
            const {
                &[
                    l(Saw, 185.0, 68.0, 0.0, 0.24, 0.42, 1200.0),
                    l(Square, 98.0, 58.0, 0.0, 0.22, 0.20, 850.0),
                    l(Noise, 1600.0, 280.0, 0.0, 0.16, 0.28, 2200.0),
                ]
            },
            0.25,
        ),
        Sound::Caught => (
            const {
                &[
                    l(Tri, 1200.0, 1800.0, 0.0, 0.10, 0.26, 0.0),
                    l(Sine, 2400.0, 2400.0, 0.04, 0.14, 0.14, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Kill => (
            const {
                &[
                    l(Saw, 540.0, 58.0, 0.0, 0.36, 0.28, 2600.0),
                    l(Noise, 5200.0, 480.0, 0.0, 0.30, 0.22, 5200.0),
                    l(Sine, 900.0, 105.0, 0.0, 0.32, 0.20, 0.0),
                ]
            },
            0.35,
        ),
        Sound::ForkLost => (
            const {
                &[
                    l(Tri, 440.0, 220.0, 0.0, 0.30, 0.28, 0.0),
                    l(Tri, 330.0, 165.0, 0.10, 0.34, 0.24, 0.0),
                ]
            },
            0.35,
        ),
        Sound::Wake => (
            const {
                &[
                    l(Square, 300.0, 450.0, 0.0, 0.08, 0.11, 2000.0),
                    l(Square, 450.0, 620.0, 0.09, 0.09, 0.11, 2400.0),
                ]
            },
            0.20,
        ),
        Sound::Fork => (
            const {
                &[
                    l(Tri, 330.0, 660.0, 0.0, 0.13, 0.28, 0.0),
                    l(Tri, 330.0, 247.0, 0.0, 0.13, 0.22, 0.0),
                    l(Sine, 990.0, 1320.0, 0.07, 0.16, 0.12, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Signal => (
            const {
                &[
                    l(Saw, 1500.0, 290.0, 0.0, 0.17, 0.28, 5200.0),
                    l(Noise, 6500.0, 1800.0, 0.0, 0.06, 0.18, 0.0),
                    l(Sine, 190.0, 80.0, 0.03, 0.14, 0.30, 0.0),
                ]
            },
            0.28,
        ),
        Sound::Sigkill => (
            const {
                &[
                    l(Saw, 2100.0, 75.0, 0.0, 0.32, 0.36, 6000.0),
                    l(Square, 62.0, 38.0, 0.05, 0.34, 0.40, 520.0),
                    l(Noise, 7000.0, 300.0, 0.0, 0.26, 0.30, 0.0),
                ]
            },
            0.40,
        ),
        Sound::Map => (
            const {
                &[
                    l(Sine, 300.0, 900.0, 0.0, 0.19, 0.28, 0.0),
                    l(Tri, 600.0, 1800.0, 0.02, 0.19, 0.13, 0.0),
                    l(Noise, 900.0, 3500.0, 0.0, 0.16, 0.06, 4000.0),
                ]
            },
            0.35,
        ),
        Sound::Shed => (
            const {
                &[
                    l(Saw, 720.0, 150.0, 0.0, 0.26, 0.24, 2100.0),
                    l(Noise, 2200.0, 220.0, 0.0, 0.26, 0.16, 2400.0),
                ]
            },
            0.25,
        ),
        Sound::Nice => (
            const {
                &[
                    l(Tri, 523.3, 523.3, 0.0, 0.13, 0.24, 0.0),
                    l(Tri, 659.3, 659.3, 0.06, 0.13, 0.24, 0.0),
                    l(Tri, 784.0, 784.0, 0.12, 0.20, 0.24, 0.0),
                ]
            },
            0.35,
        ),
        Sound::Lock => (
            const {
                &[
                    l(Square, 210.0, 190.0, 0.0, 0.05, 0.24, 1500.0),
                    l(Square, 150.0, 130.0, 0.07, 0.09, 0.26, 1100.0),
                    l(Noise, 3000.0, 1500.0, 0.07, 0.03, 0.10, 0.0),
                ]
            },
            0.20,
        ),
        Sound::Pipe => (
            const {
                &[
                    l(Sine, 400.0, 1650.0, 0.0, 0.20, 0.28, 0.0),
                    l(Sine, 1650.0, 420.0, 0.11, 0.22, 0.20, 0.0),
                    l(Noise, 1500.0, 6000.0, 0.0, 0.25, 0.07, 6000.0),
                ]
            },
            0.45,
        ),
        Sound::Handler => (
            const {
                &[
                    l(Tri, 880.0, 880.0, 0.0, 0.08, 0.24, 0.0),
                    l(Tri, 1108.7, 1108.7, 0.07, 0.14, 0.24, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Trace => (
            const {
                &[
                    l(Square, 110.0, 220.0, 0.0, 0.32, 0.18, 1200.0),
                    l(Sine, 55.0, 110.0, 0.0, 0.32, 0.30, 0.0),
                    l(Tri, 660.0, 880.0, 0.12, 0.22, 0.10, 0.0),
                ]
            },
            0.35,
        ),
        Sound::Swap => (
            const {
                &[
                    l(Sine, 520.0, 250.0, 0.0, 0.11, 0.26, 0.0),
                    l(Sine, 250.0, 520.0, 0.10, 0.12, 0.26, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Exec => (
            const {
                &[
                    l(Saw, 110.0, 880.0, 0.0, 0.42, 0.26, 3200.0),
                    l(Noise, 500.0, 8000.0, 0.0, 0.42, 0.12, 0.0),
                    l(Sine, 880.0, 880.0, 0.38, 0.34, 0.28, 0.0),
                    l(Sine, 1320.0, 1320.0, 0.38, 0.30, 0.12, 0.0),
                ]
            },
            0.45,
        ),
        Sound::Reap => (
            const {
                &[
                    l(Tri, 392.0, 392.0, 0.0, 0.09, 0.22, 0.0),
                    l(Tri, 523.3, 523.3, 0.07, 0.09, 0.22, 0.0),
                    l(Tri, 659.3, 659.3, 0.14, 0.16, 0.22, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Item => (
            const {
                &[
                    l(Sine, 700.0, 1400.0, 0.0, 0.16, 0.26, 0.0),
                    l(Noise, 4200.0, 2500.0, 0.0, 0.10, 0.09, 0.0),
                    l(Tri, 1400.0, 2100.0, 0.08, 0.16, 0.10, 0.0),
                ]
            },
            0.35,
        ),
        Sound::Denied => (
            const {
                &[
                    l(Square, 165.0, 150.0, 0.0, 0.09, 0.22, 900.0),
                    l(Square, 150.0, 132.0, 0.11, 0.12, 0.22, 800.0),
                ]
            },
            0.12,
        ),
        Sound::Pages => (
            const {
                &[
                    l(Sine, 880.0, 1320.0, 0.0, 0.10, 0.22, 0.0),
                    l(Sine, 1320.0, 1760.0, 0.05, 0.13, 0.18, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Learn => (
            const {
                &[
                    l(Tri, 523.3, 523.3, 0.0, 0.11, 0.22, 0.0),
                    l(Tri, 659.3, 659.3, 0.08, 0.11, 0.22, 0.0),
                    l(Tri, 784.0, 784.0, 0.16, 0.11, 0.22, 0.0),
                    l(Tri, 1046.5, 1046.5, 0.24, 0.30, 0.24, 0.0),
                ]
            },
            0.45,
        ),
        Sound::GotItem => (
            const {
                &[
                    l(Tri, 660.0, 660.0, 0.0, 0.08, 0.22, 0.0),
                    l(Tri, 880.0, 880.0, 0.07, 0.17, 0.22, 0.0),
                    l(Sine, 1760.0, 1760.0, 0.07, 0.22, 0.09, 0.0),
                ]
            },
            0.40,
        ),
        Sound::Perk => (
            const {
                &[
                    l(Tri, 440.0, 440.0, 0.0, 0.12, 0.22, 0.0),
                    l(Tri, 554.4, 554.4, 0.09, 0.12, 0.22, 0.0),
                    l(Tri, 659.3, 659.3, 0.18, 0.12, 0.22, 0.0),
                    l(Tri, 880.0, 880.0, 0.27, 0.45, 0.26, 0.0),
                ]
            },
            0.50,
        ),
        Sound::Teleport => (
            const {
                &[
                    l(Sine, 200.0, 2100.0, 0.0, 0.15, 0.24, 0.0),
                    l(Sine, 2100.0, 220.0, 0.12, 0.22, 0.20, 0.0),
                    l(Noise, 8000.0, 1000.0, 0.10, 0.20, 0.08, 0.0),
                ]
            },
            0.50,
        ),
        Sound::Reclaim => (
            const {
                &[
                    l(Noise, 2600.0, 280.0, 0.0, 0.26, 0.10, 1900.0),
                    l(Sine, 210.0, 58.0, 0.0, 0.26, 0.14, 0.0),
                ]
            },
            0.40,
        ),
        Sound::Pressure => (
            const {
                &[
                    l(Square, 440.0, 440.0, 0.0, 0.12, 0.17, 2500.0),
                    l(Square, 440.0, 440.0, 0.18, 0.12, 0.17, 2500.0),
                    l(Square, 349.2, 349.2, 0.36, 0.32, 0.19, 2200.0),
                ]
            },
            0.35,
        ),
        Sound::OomInvoked => (
            const {
                &[
                    swell(l(Saw, 110.0, 55.0, 0.0, 1.30, 0.40, 700.0), 0.06),
                    swell(l(Square, 220.0, 233.1, 0.0, 1.10, 0.16, 1500.0), 0.10),
                    swell(l(Noise, 320.0, 90.0, 0.0, 1.10, 0.22, 600.0), 0.05),
                    swell(l(Sine, 55.0, 55.0, 0.0, 1.50, 0.50, 0.0), 0.04),
                ]
            },
            0.60,
        ),
        Sound::OomKill => (
            const {
                &[
                    l(Noise, 6500.0, 90.0, 0.0, 0.62, 0.45, 0.0),
                    l(Sine, 125.0, 30.0, 0.0, 0.72, 0.65, 0.0),
                    l(Saw, 310.0, 38.0, 0.0, 0.52, 0.34, 2000.0),
                ]
            },
            0.55,
        ),
        Sound::OomDone => (
            const {
                &[
                    swell(l(Sine, 220.0, 440.0, 0.0, 0.55, 0.20, 0.0), 0.05),
                    swell(l(Tri, 330.0, 660.0, 0.05, 0.55, 0.13, 0.0), 0.05),
                ]
            },
            0.50,
        ),
        Sound::PanicTick => (
            const {
                &[
                    l(Square, 880.0, 880.0, 0.0, 0.07, 0.26, 3500.0),
                    l(Square, 880.0, 880.0, 0.14, 0.07, 0.26, 3500.0),
                    l(Sine, 110.0, 80.0, 0.0, 0.25, 0.30, 0.0),
                ]
            },
            0.30,
        ),
        Sound::Irq => (
            const {
                &[
                    l(Square, 1250.0, 1250.0, 0.0, 0.04, 0.17, 4200.0),
                    l(Square, 1250.0, 1250.0, 0.06, 0.04, 0.17, 4200.0),
                    l(Square, 1660.0, 1660.0, 0.12, 0.06, 0.17, 4800.0),
                ]
            },
            0.25,
        ),
        Sound::Lockup => (
            const {
                &[
                    l(Saw, 82.0, 58.0, 0.0, 0.42, 0.48, 520.0),
                    l(Noise, 850.0, 180.0, 0.0, 0.32, 0.24, 900.0),
                    l(Square, 164.0, 116.0, 0.0, 0.30, 0.14, 700.0),
                ]
            },
            0.35,
        ),
        Sound::Split => (
            const {
                &[
                    l(Tri, 800.0, 1600.0, 0.0, 0.08, 0.20, 0.0),
                    l(Tri, 800.0, 400.0, 0.0, 0.08, 0.20, 0.0),
                ]
            },
            0.30,
        ),
        Sound::GateOpen => (
            const {
                &[
                    swell(l(Saw, 55.0, 110.0, 0.0, 1.10, 0.32, 900.0), 0.08),
                    swell(l(Tri, 220.0, 440.0, 0.30, 0.90, 0.22, 0.0), 0.05),
                    swell(l(Tri, 330.0, 660.0, 0.50, 0.80, 0.18, 0.0), 0.05),
                    l(Noise, 200.0, 3200.0, 0.0, 1.00, 0.08, 3500.0),
                ]
            },
            0.65,
        ),
        Sound::Descend => (
            const {
                &[
                    l(Sine, 620.0, 78.0, 0.0, 0.72, 0.32, 0.0),
                    l(Saw, 310.0, 39.0, 0.0, 0.72, 0.18, 1500.0),
                    l(Noise, 3200.0, 180.0, 0.0, 0.72, 0.13, 3200.0),
                ]
            },
            0.60,
        ),
        Sound::Death => (
            const {
                &[
                    l(Saw, 220.0, 27.0, 0.0, 1.70, 0.40, 1200.0),
                    l(Square, 110.0, 20.0, 0.0, 1.70, 0.26, 600.0),
                    l(Noise, 4200.0, 60.0, 0.0, 1.50, 0.32, 4200.0),
                    l(Sine, 55.0, 20.0, 0.0, 1.90, 0.55, 0.0),
                ]
            },
            0.70,
        ),
        Sound::Panic => (
            const {
                &[
                    l(Square, 440.0, 28.0, 0.0, 2.10, 0.30, 2500.0),
                    l(Noise, 8000.0, 50.0, 0.0, 2.10, 0.42, 0.0),
                    l(Saw, 55.0, 27.0, 0.0, 2.20, 0.40, 700.0),
                    l(Sine, 880.0, 110.0, 0.0, 0.50, 0.18, 0.0),
                ]
            },
            0.70,
        ),
        Sound::Win => (
            const {
                &[
                    l(Tri, 523.3, 523.3, 0.0, 0.30, 0.24, 0.0),
                    l(Tri, 659.3, 659.3, 0.12, 0.30, 0.24, 0.0),
                    l(Tri, 784.0, 784.0, 0.24, 0.34, 0.24, 0.0),
                    l(Tri, 1046.5, 1046.5, 0.36, 1.10, 0.28, 0.0),
                ]
            },
            0.70,
        ),
        Sound::Unlock => (
            const {
                &[
                    l(Sine, 1046.5, 1046.5, 0.0, 0.16, 0.20, 0.0),
                    l(Sine, 1318.5, 1318.5, 0.10, 0.16, 0.20, 0.0),
                    l(Sine, 1568.0, 1568.0, 0.20, 0.16, 0.20, 0.0),
                    l(Sine, 2093.0, 2093.0, 0.30, 0.65, 0.22, 0.0),
                ]
            },
            0.60,
        ),
    }
}

/// How long a sound's layers run for, in seconds.
pub(crate) fn duration(layers: &[Layer]) -> f32 {
    layers.iter().map(|l| l.at + l.len).fold(0.0, f32::max)
}

/// One oscillator's value at a phase in `0.0..1.0`.
pub(crate) fn wave(wave: Wave, phase: f32) -> f32 {
    match wave {
        Wave::Sine => (phase * TAU).sin(),
        Wave::Tri => 4.0 * (phase - 0.5).abs() - 1.0,
        Wave::Saw => 2.0 * phase - 1.0,
        Wave::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        Wave::Noise => 0.0,
    }
}

/// The coefficient of a one-pole low-pass filter with this cutoff.
pub(crate) fn lowpass(cutoff: f32, rate: f32) -> f32 {
    1.0 - (-TAU * cutoff / rate).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_has_a_sane_patch() {
        for sound in Sound::ALL {
            let (layers, send) = patch(sound);
            assert!(
                !layers.is_empty() && layers.len() <= MAX_LAYERS,
                "{sound:?}"
            );
            assert!((0.0..=1.0).contains(&send), "{sound:?}");
            let total = duration(layers);
            assert!((0.02..=2.5).contains(&total), "{sound:?} runs {total}s");
            for layer in layers {
                assert!(layer.from > 15.0 && layer.to > 15.0, "{sound:?}");
                assert!(layer.from < 12_000.0 && layer.to < 12_000.0, "{sound:?}");
                assert!(layer.len > 0.0 && layer.attack > 0.0 && layer.attack < layer.len);
                assert!(layer.gain > 0.0 && layer.gain <= 0.7, "{sound:?}");
            }
        }
    }

    #[test]
    fn waves_stay_within_range() {
        for w in [Wave::Sine, Wave::Tri, Wave::Saw, Wave::Square] {
            for i in 0..100 {
                let v = wave(w, i as f32 / 100.0);
                assert!((-1.0..=1.0).contains(&v), "{w:?} at {i}: {v}");
            }
        }
        // The filter passes more as its cutoff rises, and never overshoots.
        assert!(lowpass(200.0, 48_000.0) < lowpass(4000.0, 48_000.0));
        assert!(lowpass(40_000.0, 48_000.0) <= 1.0);
    }
}
