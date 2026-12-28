//! The system's sound device, through cpal: the only file that names
//! it. A stream asks the [`Feed`] for frames on a thread of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::feed::Feed;

/// Frames mixed at once in the callback; a longer buffer is filled in
/// pieces.
const PIECE: usize = 2048;

/// A playing stream on the default output device.
pub(crate) struct Output {
    _stream: Stream,
    /// Set by the stream when it can no longer play and must be opened
    /// again (the device was taken away).
    broken: Arc<AtomicBool>,
    pub rate: u32,
}

impl Output {
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }
}

/// Open the default output device and start playing `feed`, whose
/// mixer is set to the device's rate. An error where there is no
/// device, or none this can play on.
pub(crate) fn open(feed: &Arc<Mutex<Feed>>) -> Result<Output, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("audio: no sound device")?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("audio device: {e}"))?;
    let (format, config) = (supported.sample_format(), supported.config());
    let rate = config.sample_rate;
    if let Ok(mut feed) = feed.lock() {
        feed.mixer.set_rate(rate);
    }
    let broken = Arc::new(AtomicBool::new(false));
    let (f, b) = (feed.clone(), broken.clone());
    let stream = match format {
        SampleFormat::F32 => stream::<f32>(&device, config, f, b),
        SampleFormat::I16 => stream::<i16>(&device, config, f, b),
        SampleFormat::U16 => stream::<u16>(&device, config, f, b),
        SampleFormat::I32 => stream::<i32>(&device, config, f, b),
        SampleFormat::U8 => stream::<u8>(&device, config, f, b),
        SampleFormat::I8 => stream::<i8>(&device, config, f, b),
        SampleFormat::U32 => stream::<u32>(&device, config, f, b),
        SampleFormat::F64 => stream::<f64>(&device, config, f, b),
        other => return Err(format!("audio device: samples of {other} are not played")),
    }
    .map_err(|e| format!("audio device: {e}"))?;
    stream.play().map_err(|e| format!("audio device: {e}"))?;
    Ok(Output {
        _stream: stream,
        broken,
        rate,
    })
}

fn stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    feed: Arc<Mutex<Feed>>,
    broken: Arc<AtomicBool>,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut frames = vec![[0.0f32; 2]; PIECE];
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            // Nobody else holds the lock but for an instant, when a
            // stream is opened again or a tap reads.
            let Ok(mut feed) = feed.lock() else {
                data.fill(T::EQUILIBRIUM);
                return;
            };
            for out in data.chunks_mut(PIECE * channels) {
                let piece = &mut frames[..out.len() / channels];
                feed.fill(piece);
                spread(out, channels, piece);
            }
        },
        move |error| {
            // Three kinds say the stream plays on: it followed the
            // default device to another one, it was late once, or it
            // was refused a faster thread. After any other it may be
            // dead for good (WASAPI's thread ends on every error it
            // reports), and a stream wrongly opened again costs a
            // second of silence where a dead one kept costs all of it.
            if !matches!(
                error.kind(),
                ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied
            ) {
                broken.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

/// Write stereo `frames` to a device's buffer of `channels` channels:
/// one channel gets the mean of the two sides, more than two get
/// silence past the second.
fn spread<T>(out: &mut [T], channels: usize, frames: &[[f32; 2]])
where
    T: Sample + FromSample<f32>,
{
    for (to, frame) in out.chunks_mut(channels).zip(frames) {
        match to {
            [one] => *one = T::from_sample((frame[0] + frame[1]) * 0.5),
            [left, right, rest @ ..] => {
                *left = T::from_sample(frame[0]);
                *right = T::from_sample(frame[1]);
                rest.fill(T::EQUILIBRIUM);
            }
            [] => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_spread_over_a_devices_channels() {
        let frames = [[0.5, -0.5], [1.0, 0.0]];
        let mut stereo = [9.0f32; 4];
        spread(&mut stereo, 2, &frames);
        assert_eq!(stereo, [0.5, -0.5, 1.0, 0.0]);
        let mut mono = [9.0f32; 2];
        spread(&mut mono, 1, &frames);
        assert_eq!(mono, [0.0, 0.5]);
        let mut four = [9.0f32; 8];
        spread(&mut four, 4, &frames);
        assert_eq!(four, [0.5, -0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_device_of_whole_numbers_gets_them() {
        let frames = [[1.0, -1.0], [0.0, 0.5]];
        let mut signed = [7i16; 4];
        spread(&mut signed, 2, &frames);
        assert_eq!(signed[2], 0);
        assert!(signed[0] >= 32_766 && signed[1] <= -32_766, "{signed:?}");
        assert!((16_383..=16_384).contains(&signed[3]), "{signed:?}");
        // Unsigned: silence is the middle.
        let mut unsigned = [7u16; 6];
        spread(&mut unsigned, 3, &frames);
        assert_eq!(
            (unsigned[2], unsigned[3], unsigned[5]),
            (32_768, 32_768, 32_768)
        );
        assert!(unsigned[0] > 65_000 && unsigned[1] < 500, "{unsigned:?}");
    }
}
