//! Every integration test of this crate that can share a program: one
//! module a file, so there is one program to link and start.

#[path = "../common/mod.rs"]
mod common;

mod containers;
mod dialogs;
mod icons;
mod input;
mod layout;
mod layout_cost;
mod options;
mod popups;
mod safe_area;
mod scenes;
mod scroll_text;
mod skins;
mod splitter;
mod styles;
mod text;
mod tooltip;
mod touch_controls;
mod ui_root;
mod widgets;
