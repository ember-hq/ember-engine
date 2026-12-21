//! Ember's own reader for Aseprite files (`.ase`, `.aseprite`), written
//! from the open file format (`docs/ase-file-specs.md` in the Aseprite
//! source). No Aseprite program and no other crate but a zlib decoder.
//!
//! [`AseFile::parse`] reads a file and draws every frame: the visible
//! layers laid over each other with their blend mode and opacity, into
//! a plain RGBA picture. What the artist drew on top (tags, slices,
//! user data) comes as data:
//!
//! - **tags** become [`AseClip`]s: a frame list in play order, with the
//!   time of each frame in milliseconds ([`AseFile::clips`]);
//! - **slices** are named rectangles that move from frame to frame, with
//!   an optional nine-patch centre ([`NinePatch`]) and pivot;
//! - [`AseFile::sheet`] puts all the frames in one picture, in a grid.
//!
//! What it leaves out, on purpose: tilemap layers and cels, the four
//! hue / saturation / colour / luminosity blend modes (drawn as Normal),
//! group blend modes (a group's opacity and hidden flag do apply), and
//! the colour profile (colours are taken as they are).
//!
//! The [`builder`] writes small files of the same format, for tests.

pub mod builder;
mod error;
mod model;
mod reader;
mod render;

pub use error::AseError;
pub use model::{
    AseClip, AseFile, AseFrame, AseLayer, AseSlice, AseTag, BlendMode, ColorDepth, Direction,
    LayerKind, NinePatch, Sheet, SliceKey, sheet_columns, sheet_size,
};

/// Frames that fit side by side in this width make a one-row sheet, as
/// Aseprite exports it. Wider sets are packed in a near-square grid.
pub const SHEET_MAX_WIDTH: u32 = 2048;

/// The longest side of a sheet. A file whose frames would not fit is
/// refused with a message: a bigger texture draws blank on many GPUs.
pub const SHEET_MAX_SIDE: u32 = 8192;
