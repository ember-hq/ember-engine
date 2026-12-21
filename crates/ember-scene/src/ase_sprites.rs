//! An Aseprite file as the frames an `AnimatedSprite` plays (v0.5 A1,
//! ADR-104): the sheet is the file's own, the clips are its tags.
//!
//! A clip of `SpriteFrames` has one speed, but an Aseprite frame has its
//! own time. A tag is turned into a clip that ticks at the biggest step
//! that divides every frame time (100, 100 and 200 ms tick at 10 a
//! second, and the long frame comes twice), so the times are kept
//! exactly. Times that share no step over 10 ms are rounded to the
//! nearest 10 ms.

use crate::{SpriteClip, SpriteFrames};
use ember_assets::{AseClip, Aseprite};
use ember_servers::TextureFilter;
use glam::Vec2;

/// Whether `path` names an Aseprite file, by its extension.
pub fn is_aseprite_path(path: &str) -> bool {
    path.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .is_some_and(|ext| ext == "ase" || ext == "aseprite")
}

/// The most ticks a clip may have.
const MAX_TICKS: usize = 1 << 20;

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// A tag as a clip.
pub fn clip_from(c: &AseClip) -> SpriteClip {
    let times: Vec<u32> = c.durations_ms.iter().map(|&d| d.max(1)).collect();
    let mut step = times.iter().copied().fold(0, gcd).max(1);
    let times: Vec<u32> = if step < 10 {
        step = 10;
        times.iter().map(|&t| ((t + 5) / 10).max(1) * 10).collect()
    } else {
        times
    };
    let mut frames = Vec::new();
    'frames: for (&frame, &time) in c.frames.iter().zip(&times) {
        for _ in 0..(time / step).max(1) {
            // Long times on many frames stop here, not in gigabytes.
            if frames.len() >= MAX_TICKS {
                break 'frames;
            }
            frames.push(frame);
        }
    }
    SpriteClip {
        looping: c.looping,
        ..SpriteClip::new(&c.name, frames, 1000.0 / step as f32)
    }
}

/// The frames of `file`: its sheet (already in the renderer) and a clip
/// for each tag.
pub fn frames_from_aseprite(file: &Aseprite) -> SpriteFrames {
    SpriteFrames {
        texture: String::new(),
        frame_size: Vec2::new(file.frame_width as f32, file.frame_height as f32),
        columns: file.columns,
        spacing: 0.0,
        margin: 0.0,
        clips: file.clips.iter().map(clip_from).collect(),
        filter: TextureFilter::Nearest,
        texture_id: Some(file.texture),
    }
}
