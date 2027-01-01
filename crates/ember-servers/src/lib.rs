//! Trait definitions for Ember's server subsystems.
//!
//! Three traits, one shared error type, one shared set of opaque handles.
//! Backends (`ember-render-wgpu`, `ember-audio-cpal`, `ember-audio-web`)
//! implement these; `ember_scene` and `ember_ui`
//! consume them through `&mut dyn Trait`.
//!
//! ## Testing
//!
//! `MockRenderer` and `MockAudio` are recording backends for integration
//! tests. They live in the public API because every crate above this one
//! uses them. See `tests/contract.rs` for the trait-shape verification.

pub mod audio;
pub mod backend;
mod buses;
// The window, its frame and its input, as the engine sees them (ADR-136).
pub mod host;
// Fonts measured and rasterized by the engine (ADR-137).
pub mod text;
// Bitmap pixel fonts: BMFont .fnt metrics, drawn as sprites (v0.5 E1).
pub mod bitmap_font;
pub mod bounds;
pub mod camera;
pub mod canvas;
pub mod clip;
pub mod error;
pub mod looks;
pub mod mesh;
pub mod mixer;
pub mod mock;
pub mod physics;
pub mod rendering;
pub mod rounded;
pub mod shader;
pub mod sound;
pub mod stats;
pub mod transform;
pub mod types;

pub use audio::AudioServer;
pub use backend::{Backend, Headless};
pub use bitmap_font::{BitmapFont, BitmapFontData};
pub use bounds::BoundsRecorder;
pub use buses::{Bus, Buses, Duck, Graph};
pub use camera::Camera2d;
pub use canvas::Canvas;
pub use clip::ClipStack;
pub use error::ServerError;
pub use host::{FetchStep, Fetched, FrameDriver, Host, HostWindow, WindowConfig, WindowIcon};
pub use looks::{BlendMode, LIGHT_HEIGHT, Light, Outlines, Picture, SpriteFx};
pub use mock::{DrawnMesh, MockAudio, MockRenderer, RecordedAudioCall, RecordedCall};
pub use physics::{
    CollisionMask, EmberRigid, LinearPhysics, PhysicsServer, RayHit, RigidServer,
    Shape as PhysicsShape,
};
pub use rendering::RenderingServer;
pub use rounded::RoundedMesh;
pub use shader::{
    Builtin, Material, ParamKind, ShaderCode, ShaderError, ShaderId, ShaderParam, ShaderRef,
    ShaderTarget, ShaderVariant,
};
pub use sound::{Ducking, Levels, MAX_EFFECTS, Mix, PlayOptions, SoundEffect, SoundGroup};
pub use stats::RenderStats;
pub use transform::TransformStack;
pub use types::{
    AudioClipId, AudioFeature, Circle, ColorVertex, FontId, MeshVertex, RenderFeature, SoundId,
    TextMetrics, TextureFilter, TextureId, average_color,
};
