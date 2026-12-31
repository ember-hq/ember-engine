//! A PNG reloaded while the game runs gets a new texture; the nodes that
//! draw it must follow (they kept the old id, which the reload destroyed).

use ember_assets::AssetServer;
use ember_core::math::Rect;
use ember_core::{MainLoop, Variant};
use ember_scene::prelude::*;
use ember_scene::{Sprite, TileMap, TileSet};
use ember_servers::{MockAudio, MockRenderer, RecordedCall, TextureFilter, TextureId};
use glam::Vec2;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const PIXEL: &[u8] = include_bytes!("../../../../assets/test_fixtures/pixel.png");

struct Game {
    l: SceneLoop<MockRenderer, MockAudio>,
    assets: Arc<AssetServer>,
    png: PathBuf,
}

fn game(node: impl ember_scene::Node) -> Game {
    let dir = std::env::temp_dir()
        .join(format!("ember-scene-texreload-{}", std::process::id()))
        .join(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("pixel.png");
    std::fs::write(&png, PIXEL).unwrap();
    let assets = Arc::new(AssetServer::new(&dir).unwrap());
    let mut l = SceneLoop::new(
        NodeTree::with_root(node),
        MockRenderer::new(),
        MockAudio::new(),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    )
    .with_assets(Arc::clone(&assets));
    assert!(l.init());
    Game { l, assets, png }
}

impl Game {
    /// Save the PNG again and run a reload and a frame.
    fn reload(&mut self) {
        self.l.rendering_mut().clear_calls();
        std::fs::write(&self.png, PIXEL).unwrap();
        let f = std::fs::File::options()
            .write(true)
            .open(&self.png)
            .unwrap();
        f.set_modified(SystemTime::now() + Duration::from_secs(300))
            .unwrap();
        let done = self
            .assets
            .reload_changed(Some(self.l.rendering_mut()), None);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        self.l.process(0.016);
    }

    /// The texture of the last sprite drawn, and whether the renderer was
    /// told to draw it sharp since the last `reload`.
    fn drawn(&mut self) -> (TextureId, bool) {
        self.l.draw();
        let calls = self.l.rendering().calls();
        let tex = calls
            .iter()
            .rev()
            .find_map(|c| match c {
                RecordedCall::DrawSprite { texture, .. } => Some(*texture),
                _ => None,
            })
            .expect("a sprite is drawn");
        let sharp = calls.contains(&RecordedCall::SetTextureFilter(tex, TextureFilter::Nearest));
        (tex, sharp)
    }
}

#[test]
fn a_sprite_follows_its_reloaded_texture() {
    let mut s = Sprite::new("pixel.png");
    s.filter = TextureFilter::Nearest;
    let mut g = game(s);
    let (before, _) = g.drawn();
    g.reload();
    let (after, sharp) = g.drawn();
    assert_ne!(before, after, "the reload made a new texture");
    assert!(sharp, "and it is drawn sharp, as the node asked");
}

#[test]
fn an_animated_sprite_follows_its_reloaded_sheet() {
    let frames = SpriteFrames::from_ron(
        r#"(texture: "pixel.png", filter: Nearest, frame_size: (1.0, 1.0), clips: [(name: "a", frames: [0], fps: 1.0)])"#,
    )
    .unwrap();
    let mut s = AnimatedSprite::new(Arc::new(frames));
    s.set_property("playing", &Variant::Bool(true));
    let mut g = game(s);
    let (before, _) = g.drawn();
    g.reload();
    let (after, sharp) = g.drawn();
    assert_ne!(before, after);
    assert!(sharp);
}

#[test]
fn a_tile_map_follows_its_reloaded_atlas() {
    let set = TileSet::from_ron(
        r#"(texture: "pixel.png", filter: Nearest, tile_size: (1.0, 1.0), tiles: [(symbol: '#', name: "wall", atlas: Some((0, 0)))])"#,
    )
    .unwrap();
    let mut map = TileMap::new(1, 1, Vec2::splat(8.0)).with_tile_set(Arc::new(set));
    map.set_cell(0, 0, Some('#'));
    let mut g = game(map);
    let (before, _) = g.drawn();
    g.reload();
    let (after, sharp) = g.drawn();
    assert_ne!(before, after);
    assert!(sharp);
}
