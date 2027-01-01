//! Matter: a world of live pixels that fall, flow, melt, freeze, dry and
//! burn (ADR-153). It knows nothing of nodes: `ember-scene`'s `Matter2D`
//! steps a [`World`], draws it and gives it to scripts.
//!
//! One pixel is 1/24 m. One [`World::step`] is 1/60 s of play, 4 s of the
//! weather's clock (240 times faster than outside).

mod age;
mod bodies;
mod events;
mod footing;
mod frost;
mod glow;
mod ground;
mod laid;
mod lumps;
pub mod mats;
mod pack;
mod paint;
mod touch;
mod window;
mod world;

pub use bodies::{Cells, Motion, Pushed};
pub use events::{Event, Happening};
pub use footing::{Footing, Hit, STEP};
pub use glow::Glow;
pub use ground::LAYERS;
pub use laid::Log;
pub use paint::{SNOW_BODY, SNOW_LIT, merge};
pub use touch::{Look, NAMES, Stuff, stuff};
pub use window::Edits;
pub use world::{BLOCK, Cell, MELT, Rect, Stats, World};
