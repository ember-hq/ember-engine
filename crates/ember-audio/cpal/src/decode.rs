//! Clip bytes to samples: WAV, Ogg Vorbis and MP3, by symphonia, which
//! tells them apart by their first bytes.

use std::io::Cursor;

use ember_servers::mixer::Pcm;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Decode a whole clip to 16-bit samples at its own rate. One or two
/// channels play. A frame the decoder cannot make sense of is skipped,
/// as players do; a file whose container is damaged (an Ogg page whose
/// checksum is wrong) is an error.
pub fn decode(bytes: &[u8]) -> Result<Pcm, String> {
    // A file made to break a decoder must not take the game with it:
    // an unoptimised build checks its arithmetic, and a header of
    // absurd numbers panics inside the library where an optimised one
    // gives an error.
    std::panic::catch_unwind(|| decode_whole(bytes))
        .unwrap_or_else(|_| Err("audio: the decoder gave up on this clip".to_string()))
}

fn decode_whole(bytes: &[u8]) -> Result<Pcm, String> {
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "audio: not a WAV, Ogg Vorbis or MP3 clip".to_string())?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("audio: no audio track")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("audio: no audio parameters")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| format!("audio decoder: {e}"))?;

    let mut pcm: Vec<i16> = Vec::new();
    let mut chunk: Vec<i16> = Vec::new();
    let mut spec: Option<(u32, usize)> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(e) => return Err(format!("audio read: {e}")),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let s = buf.spec();
                spec.get_or_insert((s.rate(), s.channels().count()));
                chunk.resize(buf.samples_interleaved(), 0);
                buf.copy_to_slice_interleaved(&mut chunk);
                pcm.extend_from_slice(&chunk);
            }
            Err(Error::DecodeError(_)) => {}
            Err(e) => return Err(format!("audio decode: {e}")),
        }
    }
    let (rate, channels) = spec.ok_or("audio: no audio frames")?;
    if !(1..=2).contains(&channels) {
        return Err(format!(
            "audio: {channels} channels (only mono and stereo play)"
        ));
    }
    Pcm::new(rate, channels as u16, pcm).ok_or_else(|| "audio: a rate of 0".to_string())
}

/// A 16-bit PCM WAV file of `samples`, for the tests of this crate.
#[cfg(test)]
pub(crate) fn wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_comes_back_sample_for_sample() {
        let samples: Vec<i16> = (0..2000)
            .map(|i| (i * 37 % 65_536 - 32_768) as i16)
            .collect();
        let mono = decode(&wav(&samples, 22_050, 1)).unwrap();
        assert_eq!(
            (mono.rate(), mono.channels(), mono.frames()),
            (22_050, 1, 2000)
        );
        assert_eq!(mono, Pcm::new(22_050, 1, samples.clone()).unwrap());
        let stereo = decode(&wav(&samples, 48_000, 2)).unwrap();
        assert_eq!((stereo.channels(), stereo.frames()), (2, 1000));
        assert_eq!(stereo, Pcm::new(48_000, 2, samples).unwrap());
    }

    #[test]
    fn what_is_no_clip_is_an_error_not_a_panic() {
        for bytes in [&b""[..], b"not a sound", &[0u8; 64], b"RIFF\0\0\0\0WAVE"] {
            assert!(decode(bytes).is_err(), "{bytes:?}");
        }
    }

    /// A header of absurd numbers makes the WAV reader overflow, which
    /// an unoptimised build turns into a panic: an error all the same.
    #[test]
    fn a_wav_made_to_break_the_reader_is_an_error() {
        let mut bytes = wav(&[0; 8], 44_100, 1);
        bytes[22..24].copy_from_slice(&40_000u16.to_le_bytes());
        assert!(decode(&bytes).is_err());
    }

    /// A real clip named by an environment variable, skipped when it is
    /// unset: the repository ships no Ogg Vorbis and no MP3. `before`
    /// is put in front of the file's bytes.
    fn a_real_clip(variable: &str, before: &[u8]) {
        let Some(path) = std::env::var_os(variable).filter(|p| !p.is_empty()) else {
            return;
        };
        let mut bytes = before.to_vec();
        bytes.extend(std::fs::read(&path).expect("the variable names a readable file"));
        let clip = decode(&bytes).unwrap();
        assert!((8_000..=96_000).contains(&clip.rate()), "{}", clip.rate());
        assert!(clip.seconds() > 0.05, "{} s", clip.seconds());
        eprintln!(
            "{variable}: {} kB, {:.2} s at {} Hz, {} channels",
            bytes.len() / 1024,
            clip.seconds(),
            clip.rate(),
            clip.channels()
        );
    }

    #[test]
    fn a_real_ogg_vorbis_decodes() {
        a_real_clip("EMBER_TEST_OGG", &[]);
    }

    #[test]
    fn a_real_mp3_decodes() {
        a_real_clip("EMBER_TEST_MP3", &[]);
    }

    /// Music files carry their cover picture in a tag at the front,
    /// often over a megabyte: it is stepped over, not searched through
    /// for the sound (which gives up after a megabyte).
    #[test]
    fn a_real_mp3_behind_a_large_tag_decodes() {
        let size: u32 = 3 * 1024 * 1024;
        // An ID3v2.4 tag of nothing but padding; its size is written
        // seven bits to a byte.
        let mut tag = b"ID3\x04\x00\x00".to_vec();
        tag.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7f) as u8));
        tag.resize(10 + size as usize, 0);
        a_real_clip("EMBER_TEST_MP3", &tag);
    }
}
