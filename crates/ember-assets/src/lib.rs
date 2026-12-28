//! `AssetServer`, `Handle<T>`, UID registry. Games never touch the
//! filesystem directly. Textures, fonts, audio clips, scenes and RON
//! data load through it; `reload_changed` hot-reloads edited files
//! (ADR-026, ADR-038). Async loading is deferred.

mod aseprite;
mod asset;
mod error;
mod handle;
mod id;
pub mod persistence;
// Plugins: `plugins/<id>/plugin.ron` and the game's `plugins.ron` (ADR-144).
pub mod plugins;
// A game as a project folder: `game.eproject` (ADR-067).
pub mod project;
mod server;
// Saves with backups, versions and save codes (ADR-094).
pub mod save_kit;
// Key/value saves: files on native, localStorage on web (ADR-058).
pub mod storage;
mod uid_registry;

pub use aseprite::Aseprite;
// What an Aseprite file holds (v0.5 A1), for code that reads clips and slices.
pub use asset::{Asset, AssetLoadContext, AudioClip, Font, RonAsset, Shader, Texture};
pub use ember_aseprite::{AseClip, AseSlice, Direction as AseDirection, NinePatch, SliceKey};
pub use error::AssetError;
pub use handle::{AssetGuard, Handle, WeakHandle};
pub use id::{AssetId, Uid};
pub use server::AssetServer;
pub use uid_registry::UidRegistry;

pub mod prelude {
    pub use crate::{
        Asset, AssetError, AssetServer, AudioClip, Font, Handle, RonAsset, Texture, Uid,
    };
}
