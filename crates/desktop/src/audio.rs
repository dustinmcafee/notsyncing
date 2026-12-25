//! The desktop's sound output: the synthesiser's samples, handed to
//! whatever the system's default output device is.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use notsyncing_audio::Mixer;
use notsyncing_ui::App;
use std::sync::{Arc, Mutex};

/// Frames per buffer asked of the device on Linux, about a twelfth of a
/// second. Left to choose, or asked for less, PulseAudio's ALSA bridge runs
/// dry dozens of times a second; measured here, this is the smallest
/// power of two that never does. Other systems pick well on their own.
const LINUX_BUFFER_FRAMES: u32 = 4096;

/// An open output stream and the mixer feeding it. Dropping it stops the
/// sound.
pub struct Audio {
    mixer: Arc<Mutex<Mixer>>,
    _stream: Stream,
}

impl Audio {
    /// Opens the default output device. A machine with no sound device, or
    /// one that will not open, is not an error worth stopping for: the
    /// caller plays on in silence.
    pub fn start() -> Result<Audio, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("no sound output device")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("no usable sound format: {e}"))?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let mixer = Arc::new(Mutex::new(Mixer::new(config.sample_rate)));
        let open_as = |config: StreamConfig| match format {
            SampleFormat::F32 => open::<f32>(&device, config, mixer.clone()),
            SampleFormat::I16 => open::<i16>(&device, config, mixer.clone()),
            SampleFormat::U16 => open::<u16>(&device, config, mixer.clone()),
            SampleFormat::I32 => open::<i32>(&device, config, mixer.clone()),
            SampleFormat::I8 => open::<i8>(&device, config, mixer.clone()),
            SampleFormat::U8 => open::<u8>(&device, config, mixer.clone()),
            other => Err(format!("unsupported sound format {other:?}")),
        };
        let sized = StreamConfig {
            buffer_size: cpal::BufferSize::Fixed(LINUX_BUFFER_FRAMES),
            ..config
        };
        // A device that will not take that size gets its own choice.
        let stream = if cfg!(target_os = "linux") {
            open_as(sized).or_else(|_| open_as(config))
        } else {
            open_as(config)
        }?;
        stream
            .play()
            .map_err(|e| format!("could not start sound: {e}"))?;
        Ok(Audio {
            mixer,
            _stream: stream,
        })
    }

    /// Hands the mixer what the app has queued: its cues, scene and levels.
    pub fn sync(&self, app: &mut App) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.sync(app);
        }
    }
}

/// Opens a stream of samples of type `T`, fed from the mixer.
fn open<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mixer: Arc<Mutex<Mixer>>,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut stereo: Vec<f32> = Vec::new();
    let mut reported = 0;
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                stereo.resize(out.len() / channels * 2, 0.0);
                match mixer.lock() {
                    Ok(mut mixer) => mixer.fill(&mut stereo),
                    Err(_) => stereo.fill(0.0),
                }
                spread(&stereo, channels, out);
            },
            move |err| {
                // Say what is wrong, but not hundreds of times.
                if reported < 3 {
                    reported += 1;
                    eprintln!("notsyncing: sound: {err}");
                }
            },
            None,
        )
        .map_err(|e| format!("could not open sound: {e}"))
}

/// Lays stereo frames out for a device with any number of channels: mixed
/// down for one, left and right for two, and silence on any others.
fn spread<T: cpal::Sample + FromSample<f32>>(stereo: &[f32], channels: usize, out: &mut [T]) {
    for (frame, pair) in out.chunks_mut(channels).zip(stereo.chunks(2)) {
        let (left, right) = (pair[0], pair.get(1).copied().unwrap_or(pair[0]));
        for (channel, sample) in frame.iter_mut().enumerate() {
            let value = match (channels, channel) {
                (1, _) => (left + right) * 0.5,
                (_, 0) => left,
                (_, 1) => right,
                _ => 0.0,
            };
            *sample = T::from_sample(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_is_laid_out_for_any_number_of_channels() {
        let stereo = [0.5, -0.5, 1.0, 0.0];
        let mut mono = [9.0f32; 2];
        spread(&stereo, 1, &mut mono);
        assert_eq!(mono, [0.0, 0.5]);
        let mut two = [9.0f32; 4];
        spread(&stereo, 2, &mut two);
        assert_eq!(two, stereo);
        let mut six = [9.0f32; 12];
        spread(&stereo, 6, &mut six);
        assert_eq!(six[..6], [0.5, -0.5, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(six[6..], [1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        // Other sample types are converted, not reinterpreted.
        let mut ints = [0i16; 4];
        spread(&stereo, 2, &mut ints);
        assert!(ints[0] > 16_000 && ints[1] < -16_000 && ints[2] == i16::MAX && ints[3] == 0);
    }
}
