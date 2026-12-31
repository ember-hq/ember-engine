//! Every integration test of this crate that can share a program: one
//! module a file, so there is one program to link and start.

#[path = "../valley/mod.rs"]
mod valley;
#[path = "../yards/mod.rs"]
#[allow(dead_code)]
mod yards;

mod bodies;
mod crust;
mod events;
mod footing;
mod glow;
mod ground;
mod laid;
mod lumps_window;
mod rules;
mod sunny;
mod window;
mod window_ground;
mod world;
