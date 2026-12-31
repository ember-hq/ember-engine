//! Sound from a place (ADR-157): how far and to which side each placed
//! sound is, worked out here once for every backend.

use crate::library::AudioListener2D;
use crate::{NodeId, NodeTree};
use ember_servers::{AudioClipId, AudioServer, PlayOptions, RenderingServer, SoundId};
use glam::Vec2;

/// Where a sound comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundSource {
    /// A node, followed as it moves: its place is that of the nearest
    /// `Node2D` at or above it.
    Node(NodeId),
    /// A point of the world.
    At(Vec2),
}

/// How a sound being started is to be heard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hearing {
    pub source: SoundSource,
    /// The sound's own `(near, reach)`; a reach of 0 says nothing.
    pub own: (f32, f32),
    /// Whether its group's distances count when it has none of its own.
    pub of_group: bool,
}

/// The one who hears: a point of the world, and half the width of what
/// is seen, which is what "far to the left" is measured by.
#[derive(Debug, Clone, Copy)]
struct Ear {
    at: Vec2,
    half: f32,
}

struct Placed {
    sound: SoundId,
    source: SoundSource,
    /// Where it was last: kept when its node is gone.
    at: Vec2,
    near: f32,
    reach: f32,
    /// What the server was last told.
    told: (f32, f32),
}

/// The sounds that have a place.
#[derive(Default)]
pub(crate) struct Places(Vec<Placed>);

/// `(volume factor, pan)` of a sound at `at`: full within `near`, gone
/// from `reach` on, on a straight line between.
fn heard(ear: Ear, at: Vec2, near: f32, reach: f32) -> (f32, f32) {
    let far = at.distance(ear.at);
    let gain = if far <= near {
        1.0
    } else if far >= reach {
        0.0
    } else {
        1.0 - (far - near) / (reach - near)
    };
    let pan = if ear.half > 0.0 {
        ((at.x - ear.at.x) / ear.half).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (gain, pan)
}

impl NodeTree {
    /// The listener: an `AudioListener2D`, else the middle of the view.
    fn ear(&self, rendering: &dyn RenderingServer) -> Ear {
        let canvas = rendering.viewport();
        let size = Vec2::new(canvas.w, canvas.h);
        let camera = match self.view() {
            Some(view) => view.camera(size),
            None => rendering.camera(),
        };
        let middle = camera.screen_to_world(Vec2::new(canvas.x, canvas.y) + size / 2.0);
        let listener = self
            .iter()
            .find(|(_, n)| n.as_any().is::<AudioListener2D>())
            .map(|(id, _)| self.global_position(id));
        Ear {
            at: listener.unwrap_or(middle),
            half: size.x / 2.0 / camera.zoom.max(f32::EPSILON),
        }
    }

    fn source_at(&self, source: SoundSource) -> Option<Vec2> {
        match source {
            SoundSource::Node(id) => self.parent(id).map(|_| self.global_position(id)).or_else(
                // The root has no parent and is there all the same.
                || (self.root() == Some(id)).then(|| self.global_position(id)),
            ),
            SoundSource::At(at) => Some(at),
        }
    }

    /// Play `clip` as `options` says, from a place when it has one: its
    /// own distances, else (with `of_group`) its group's. It is followed
    /// until it ends.
    pub fn play_sound(
        &mut self,
        audio: &mut dyn AudioServer,
        rendering: &dyn RenderingServer,
        clip: AudioClipId,
        options: PlayOptions,
        hearing: Hearing,
    ) -> SoundId {
        let (mut near, mut reach) = hearing.own;
        if reach <= 0.0 && hearing.of_group {
            (near, reach) = audio.mix().map_or((0.0, 0.0), |mix| {
                mix.hearing(mix.group_of(options.group, options.path, options.looped))
            });
        }
        let at = self.source_at(hearing.source);
        let (Some(at), true) = (at, reach > 0.0) else {
            return audio.play_with(clip, &options);
        };
        let told = heard(self.ear(rendering), at, near, reach);
        let sound = audio.play_with(clip, &options.placement(Some(told)));
        self.places.0.push(Placed {
            sound,
            source: hearing.source,
            at,
            near,
            reach,
            told,
        });
        sound
    }

    /// Move a placed sound to a point of the world. `false` for a sound
    /// with no place.
    pub fn move_sound(&mut self, sound: SoundId, to: Vec2) -> bool {
        match self.places.0.iter_mut().find(|p| p.sound == sound) {
            Some(placed) => {
                placed.source = SoundSource::At(to);
                true
            }
            None => false,
        }
    }

    /// Once a frame, after everything has moved: tell the server where
    /// each placed sound is heard from now.
    pub(crate) fn update_sounds(
        &mut self,
        audio: &mut dyn AudioServer,
        rendering: &dyn RenderingServer,
    ) {
        if self.places.0.is_empty() {
            return;
        }
        let ear = self.ear(rendering);
        let mut places = std::mem::take(&mut self.places.0);
        places.retain_mut(|p| {
            if !audio.is_playing(p.sound) {
                return false;
            }
            p.at = self.source_at(p.source).unwrap_or(p.at);
            let now = heard(ear, p.at, p.near, p.reach);
            if (now.0 - p.told.0).abs() > 0.002 || (now.1 - p.told.1).abs() > 0.002 {
                audio.set_placement(p.sound, now.0, now.1);
                p.told = now;
            }
            true
        });
        self.places.0 = places;
    }
}
