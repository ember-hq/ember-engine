//! The resources a built-in node names by path, attached after a scene
//! is built (ADR-067): a `TileMap`'s tile set and an `AnimatedSprite`'s
//! frames, loaded through the `AssetServer`. A game that attaches its own
//! (Moon Gate's procedural tile set) is left alone: only nodes with a
//! path and nothing attached are filled in.
//!
//! The data only. Atlas and sheet textures need a `RenderingServer`;
//! they come with the node library (ADR-069, round N1).

use std::sync::Arc;

use ember_assets::AssetServer;

use crate::{
    AnimatedSprite, ChunkedTileMap, NodeId, NodeTree, PackedScene, SceneError, SpriteFrames,
    TileMap, TileSet,
};
use ember_core::ClassDB;

/// Build `text`, the scene file at the game path `path`, beside the
/// running scene and keep it through every scene change: what a plugin
/// starts the game with (its `autoload`, ADR-144). The scene's root
/// becomes a persistent node (ADR-059), so any scene finds it by name
/// with `tree.persistent`. With `assets` its `instance:` entries are
/// resolved and its tile sets and sprite frames attached. Errors name
/// `path`; a failed build leaves the tree as it was.
pub fn add_autoload(
    tree: &mut NodeTree,
    classes: &ClassDB,
    assets: Option<&AssetServer>,
    path: &str,
    text: &str,
) -> Result<NodeId, SceneError> {
    let named = |e: SceneError| match e {
        SceneError::Parse(m) => SceneError::Parse(format!("{path}: {m}")),
        SceneError::DuplicatePersistent(name) => SceneError::Parse(format!(
            "{path}: its root is named `{name}`, as another scene the game starts with is; \
             rename one"
        )),
        other => SceneError::Parse(format!("{path}: {other}")),
    };
    let scene = PackedScene::from_ron(text).map_err(named)?;
    let root = match assets {
        Some(assets) => scene.instantiate_with(classes, assets, tree),
        None => scene.instantiate(classes, tree),
    }
    .map_err(named)?;
    if let Err(e) = tree.make_persistent(root) {
        let _ = tree.remove(root);
        return Err(named(e));
    }
    if let Some(assets) = assets {
        for failed in attach_resources(tree, root, assets) {
            ember_core::log_warn!("⚠️  {path}: {failed}");
        }
    }
    Ok(root)
}

/// Attach what `root` and its descendants name, through `assets`.
/// Returns the paths that failed, with why; the nodes stay without.
pub fn attach_resources(tree: &mut NodeTree, root: NodeId, assets: &AssetServer) -> Vec<String> {
    let ids: Vec<NodeId> = std::iter::once(root)
        .chain(tree.descendants(root))
        .collect();
    let mut failed = Vec::new();
    for id in ids {
        if let Some(map) = tree.get_as::<TileMap>(id)
            && map.tile_set().is_none()
            && !map.tile_set_path.is_empty()
        {
            let path = map.tile_set_path.clone();
            match assets.load::<TileSet>(&path) {
                Ok(set) => {
                    let set = Arc::new(set.get().clone());
                    if let Some(map) = tree.get_as_mut::<TileMap>(id) {
                        map.set_tile_set(set);
                    }
                }
                Err(e) => failed.push(format!("{path}: {e}")),
            }
        }
        if let Some(map) = tree.get_as::<ChunkedTileMap>(id)
            && map.tile_set().is_none()
            && !map.tile_set_path.is_empty()
        {
            let path = map.tile_set_path.clone();
            match assets.load::<TileSet>(&path) {
                Ok(set) => {
                    let set = Arc::new(set.get().clone());
                    if let Some(map) = tree.get_as_mut::<ChunkedTileMap>(id) {
                        map.set_tile_set(set);
                    }
                }
                Err(e) => failed.push(format!("{path}: {e}")),
            }
        }
        if let Some(sprite) = tree.get_as::<AnimatedSprite>(id)
            && sprite.frames().is_none()
            && !sprite.frames_path.is_empty()
            // An Aseprite file brings its sheet: the node loads it in `ready`.
            && !crate::ase_sprites::is_aseprite_path(&sprite.frames_path)
        {
            let path = sprite.frames_path.clone();
            match assets.load::<SpriteFrames>(&path) {
                Ok(frames) => {
                    let frames = Arc::new(frames.get().clone());
                    if let Some(sprite) = tree.get_as_mut::<AnimatedSprite>(id) {
                        sprite.attach_frames(frames);
                    }
                }
                Err(e) => {
                    failed.push(format!("{path}: {e}"));
                    if let Some(sprite) = tree.get_as_mut::<AnimatedSprite>(id) {
                        sprite.frames_failed();
                    }
                }
            }
        }
    }
    failed
}
