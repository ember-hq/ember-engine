//! What a backend makes of the engine's draws before the GPU sees them
//! (ADR-139): the sprites of a frame gathered into few draw calls, the
//! triangles of a batch of circles and of a light with its shadows, and
//! where a clip or a line of text lands on the pixels. No GPU is named here: every backend uses the
//! same code, so every backend draws the same thing.

pub mod circles;
pub mod lights;
pub mod place;
pub mod queue;
pub mod shapes;
