//! Node, NodeId, NodeTree, NodeContext, PackedScene. The tree the game
//! lives in.

pub mod animation;
pub mod app_life;
pub mod ase_sprites;
pub mod class_db;
mod collision_view;
mod context;
mod nav_view;
// The player's dev console (v0.4 D2).
pub mod dev_console;
// The profiler (v0.4 D3).
pub mod error;
pub mod profiler;
pub mod replay;
// Engine-typed juice drawn through a RenderingServer (ADR-046, ADR-065).
pub mod fx;
// The built-in 2D node library (ADR-069).
pub mod library;
// Shaders on nodes and on the screen (v0.4 L2, ADR-097).
pub mod material;
mod matter_bodies;
mod matter_touch;
mod matter_window;
pub mod music;
pub mod node;
pub mod node2d;
pub mod packed;
// The safe area and the pretend phone (v0.5 H2, ADR-122).
pub mod safe_area;
pub mod scene;
pub mod scene_change;
pub mod scene_loop;
pub mod signal;
pub mod sound_mix;
mod sound_places;
pub use sound_places::{Hearing, SoundSource};
pub mod sprites;
pub mod tiles;
// Endless tile maps made in chunks, and tile edits (v0.5 T1, ADR-120).
pub mod chunked_tiles;
// A thin layer of snow or sand on a tile map (v0.5 W2, ADR-127).
pub mod surface_layer;
mod tile_collision;
mod tile_grid;
// Touch controls and gestures (v0.5 H1, ADR-115).
pub mod touch;
pub mod tree;
// Easing curves and value tweens (ADR-057).
pub mod tween;
// Tile sets and sprite frames named by path, attached after a build (ADR-067).
mod nav;
mod physics_query;
mod physics_world;
mod resources;
mod rigid_world;
// What a script's `draw` left, and lines as triangles (ADR-166).
mod script_draw;
pub mod strokes;
pub use script_draw::DrawCommand;
// Scripts attached to nodes: the tree's side (ADR-068).
pub mod script;

#[cfg(test)]
mod test_support;

// The crate under its own extern name, so that `#[derive(Node)]`'s
// expansion (`::ember_scene::NodeName`) resolves inside `ember-scene`
// itself, where the node library (ADR-069) is derived. The standard
// self-alias pattern (tokio, bytemuck, serde use it).
extern crate self as ember_scene;

pub use app_life::{AppEvent, AppLife, AppLifeSettings};
pub use chunked_tiles::{
    CellRect, ChunkBuffer, ChunkDropped, ChunkGenerator, ChunkKey, ChunkNeeded, ChunkRequest,
    ChunkStats, ChunkedTileMap, OriginShifted,
};
pub use class_db::{
    BUILTIN_CLASSES, BUILTIN_GROUPS, ClassDbNodes, NodeGroup, builtin_classes, register_builtin,
};
pub use collision_view::{CollisionOutline, OutlineKind};
pub use context::{DrawContext, DrawPass, NodeContext, Servers};
pub use dev_console::DevConsole;
pub use error::SceneError;
pub use library::{
    AnimationPlayer, Area2D, AreaEntered, AreaExited, AudioListener2D, AudioPlayer, BodyEntered,
    BodyExited, Bone2D, Camera2D, CanvasItem, CanvasLayer, CarvableSprite, CollisionObject2D,
    CollisionShape2D, CollisionShapeKind, ConvexShapeSource, Darkness2D, Dissolve2D, EmissionShape,
    Grains2D, GroundHit, HingeJoint2D, JointBroken, KinematicBody2D, Label2D, LayerNoise, Light2D,
    LoadedTexture, Mesh2D, MeshFile, MusicPlayer, NoiseGround, NoiseLayer, NoisePreview,
    NoiseThumb, Occluder2D, Parallax, ParallaxLayer, ParallaxView, Particles2D, ParticlesFinished,
    Path2D, PathEnded, PathFollow2D, PlainNode, PlayOptions, Reach2D, RigidBody2D, Scatter2D,
    ScatterKind, ScatterMarker, ScatterSetup, ScreenEffect, Shape2D, ShapeKind, Skeleton2D, Skin,
    SkinFile, SlideCollision, Spring2D, Sprite, SpriteCarved, SpriteSplit, StaticBody2D, TextAlign,
    Timeout, Timer, Tween, TweenFinished, WeldJoint2D, WorldSeedNode, WorldView,
    load_texture_by_path, preview_procgen, preview_procgen_of, read_images, scatter_setup,
    skeleton_of, to_skeleton, world_seed,
};
// Pixel UI: the 9-slice node and its slicing (v0.5 E1).
pub use library::{
    LoadedFont, NinePatch, SliceFill, SliceMargins, draw_nine_slices, load_font_by_path,
    nine_slices,
};
// Finding a way (ADR-165).
pub use library::{AgentArrived, AgentBlocked, Diagonals, NavAgent2D, NavMap2D, NavMode};
// A script in one of a few states (ADR-166).
pub use library::{StateChanged, StateMachine};
// Lines and shapes through points (ADR-166).
pub use library::{Line2D, Polygon2D};
pub use nav_view::NoWay;
// Live pixels (ADR-153).
pub use library::{Matter2D, MatterEvent};
pub use matter_touch::{IceBroke, IceCreaked};
pub use matter_window::MatterNeeded;
// The winter world (v0.5 W1, ADR-125).
pub use library::{
    Decals2D, FrameTarget, MAX_DECAL_PICTURES, MAX_FLAKES_PER_LAYER, MAX_SNOW_LAYERS, MAX_STARS,
    MAX_WIND_ZONES, Sky2D, SkyLook, SnowLayer, Snowfall2D, Stamp, Wind, WindField, WindZone2D,
    whole_zoom,
};
pub use material::{MaterialName, MaterialParams, MaterialRef, MaterialSlot, Shading};
pub use node::{Node, NodeId, NodeName, PropertyHint, common_property_doc};
pub use node2d::Node2D;
pub use packed::{
    InstanceOrigin, NodeOrigin, NodeOrigins, PackedScene, SceneAssets, SceneConnection, SceneSet,
    SceneSource, TrackedScene,
};
pub use physics_query::QueryOptions;
pub use profiler::{FrameProfile, PIPE_ENV, PIPE_MARK, PIPE_OFF, PIPE_ON, ScriptTime};
pub use resources::{add_autoload, attach_resources};
pub use rigid_world::PhysicsSettings;
pub use scene::{NodeRecord, SceneWriter};
pub use scene_change::{SceneBuilder, SceneChange, SceneLibrary};
pub use scene_loop::{APP_LAST_SEEN_KEY, SceneLoop, VirtualResolution};
pub use script::{
    Callback, Completion, ConsoleReply, ScriptArg, ScriptHost, ScriptRef, ScriptReload,
    ScriptSignal, connect_script, engine_signals, register_signal,
};
pub use signal::{Handler, ScopedConnection, Signal, SignalTable};
pub use sprites::{AnimatedSprite, AnimationFinished, SpriteClip, SpriteFrames};
pub use surface_layer::{
    DRIFT_FULL_WIND, DRIFT_REACH, GroundColumn, SurfaceChanged, SurfaceGenerator, SurfaceGround,
    SurfaceLayer2D, SurfaceNeeded, SurfaceRequest, SurfaceSource, preview_surface_layers,
};
pub use tile_grid::symbol_of as tile_symbol;
pub use tiles::{Autotile, TILE_FIELDS, TILE_SET_FIELDS, Tile, TileMap, TileSet};
pub use touch::{
    TouchControls, TouchFrame, TouchState, TouchZone, TouchZoneKind, route_touch_input,
};
pub use tree::{NodeTree, ProcessMode};

pub mod prelude {
    pub use crate::class_db::ClassDbNodes;
    pub use crate::context::{DrawContext, NodeContext, Servers};
    pub use crate::error::SceneError;
    pub use crate::node::{Node, NodeId, NodeName};
    pub use crate::node2d::Node2D;
    pub use crate::packed::{PackedScene, SceneAssets, SceneSet, SceneSource};
    pub use crate::scene::{NodeRecord, SceneWriter};
    pub use crate::scene_change::{SceneChange, SceneLibrary};
    pub use crate::scene_loop::SceneLoop;
    pub use crate::signal::{ScopedConnection, Signal};
    pub use crate::sprites::{AnimatedSprite, AnimationFinished, SpriteClip, SpriteFrames};
    pub use crate::tiles::{Tile, TileMap, TileSet};
    pub use crate::tree::NodeTree;
    pub use ember_core::Object;
}
