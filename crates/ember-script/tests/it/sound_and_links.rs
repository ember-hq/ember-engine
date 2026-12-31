//! A sound `audio.play` gives back, `disconnect` and `has_property`.

use ember_assets::AssetServer;
use ember_assets::project::MemorySource;
use ember_core::Variant;
use ember_input::Input;
use ember_scene::{
    AudioListener2D, AudioPlayer, Node2D, NodeId, NodeTree, ScriptHost, ScriptRef, Servers,
    Shape2D, builtin_classes,
};
use ember_script::LuaHost;
use ember_servers::{LinearPhysics, MockAudio, MockRenderer};
use std::sync::Arc;

const DT: f32 = 0.25;

struct Game {
    tree: NodeTree,
    host: LuaHost,
    assets: Option<Arc<AssetServer>>,
    render: MockRenderer,
    audio: MockAudio,
    physics: LinearPhysics,
    input: Input,
}

impl Game {
    /// A game over a project in memory: scripts, scenes and sounds
    /// through one `AssetServer`.
    fn project(tree: NodeTree, files: &[(&str, &[u8])]) -> Self {
        let mut source = MemorySource::new();
        for (path, bytes) in files {
            source.insert(path, bytes.to_vec());
        }
        let assets = Arc::new(AssetServer::from_source(source).unwrap());
        let host = LuaHost::with_assets(assets.clone())
            .unwrap()
            .with_classes(Arc::new(builtin_classes()));
        Self::with_host(tree, host, Some(assets))
    }

    fn with_host(tree: NodeTree, host: LuaHost, assets: Option<Arc<AssetServer>>) -> Self {
        Self {
            tree,
            host,
            assets,
            render: MockRenderer::new(),
            audio: MockAudio::new(),
            physics: LinearPhysics::new(),
            input: Input::default(),
        }
    }

    fn servers(&mut self) -> Servers<'_> {
        Servers {
            rendering: &mut self.render,
            audio: &mut self.audio,
            physics: &mut self.physics,
            input: &self.input,
            assets: self.assets.as_deref(),
            scripts: Some(&self.host),
        }
    }

    fn frames(&mut self, n: usize) {
        let mut tree = std::mem::take(&mut self.tree);
        tree.flush(&mut self.servers());
        for _ in 0..n {
            tree.process(&mut self.servers(), DT);
        }
        self.tree = tree;
    }

    fn move_to(&mut self, id: NodeId, x: f32, y: f32) {
        let node = self.tree.get_mut(id).unwrap();
        node.transform_mut().unwrap().position = [x, y].into();
    }

    fn field(&self, id: NodeId, key: &str) -> Option<Variant> {
        let instance = self.tree.script(id)?.instance()?;
        self.host.export(instance, key)
    }

    fn errors(&mut self) -> Vec<String> {
        self.tree.take_script_errors()
    }
}

/// The smallest WAV a project can hold: a few frames of silence.
fn wav() -> Vec<u8> {
    let data = [0u8; 16];
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(8000u32.to_le_bytes());
    w.extend(16000u32.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}

/// A game of one node `A` running `script`.
fn one(script: &str) -> (Game, NodeId) {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let id = tree.insert(Shape2D::default().named("A"));
    tree.attach(id, root).unwrap();
    tree.set_script(id, ScriptRef::new("a.luau"));
    let wav = wav();
    let game = Game::project(tree, &[("a.luau", script.as_bytes()), ("s.wav", &wav)]);
    (game, id)
}

#[test]
fn a_sound_can_be_turned_down_and_stopped() {
    let (mut g, id) = one("export = { was = false, is = true }
         function ready(self)
           local s = audio.play(\"s.wav\")
           s:set_volume(0.5)
           self.was = s:is_playing()
           s:stop()
           self.is = s:is_playing()
         end");
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "was"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "is"), Some(Variant::Bool(false)));
}

#[test]
fn a_connection_can_be_taken_back() {
    let (mut g, id) = one("signals = { \"ping\" }
         export = { heard = 0, first = false, second = true }
         function hear(self) self.heard += 1 end
         function ready(self)
           self:connect(self, \"ping\", \"hear\")
           self:emit(\"ping\")
         end
         function process(self)
           if self.heard == 1 and not self.first then
             self.first = self:disconnect(self, \"ping\", \"hear\")
             self.second = self:disconnect(self, \"ping\", \"hear\")
             self:emit(\"ping\")
           end
         end");
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "heard"), Some(Variant::Int(1)));
    assert_eq!(g.field(id, "first"), Some(Variant::Bool(true)));
    assert_eq!(g.field(id, "second"), Some(Variant::Bool(false)));
}

#[test]
fn a_node_says_what_properties_it_has() {
    let (mut g, id) = one("export = { hp = 3, got = \"\" }
         function ready(self)
           self.got = table.concat({
             tostring(self:has_property(\"position\")),
             tostring(self:has_property(\"hp\")),
             tostring(self:has_property(\"nothing\")),
           }, \" \")
         end");
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(id, "got"),
        Some(Variant::String("true true false".into()))
    );
}

#[test]
fn a_script_asks_if_a_sound_is_ready() {
    let (mut g, id) = one("export = { ready_ = false }
         function ready(self) self.ready_ = audio.is_ready(\"s.wav\") end");
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "ready_"), Some(Variant::Bool(true)));
}

#[test]
fn a_kept_node_outlives_the_scene() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let id = tree.insert(Shape2D::default().named("Music"));
    tree.attach(id, root).unwrap();
    tree.set_script(id, ScriptRef::new("a.luau"));
    let mut g = Game::project(
        tree,
        &[
            (
                "a.luau",
                b"export = { ticks = 0, found = false }
function ready(self) tree.keep(self) end
function process(self)
  self.ticks += 1
  if self.ticks == 2 then tree.change_scene(\"next.escene\") end
  if self.ticks == 4 then self.found = tree.kept(\"Nothing\") == nil end
end",
            ),
            (
                "next.escene",
                br#"(format: 1, uid: "uid://next", nodes: [(name: "Next", class: "Node2D")])"#,
            ),
        ],
    );
    g.frames(2);
    assert!(g.tree.is_persistent(id), "{:?}", g.errors());
    g.frames(1);
    let classes = builtin_classes();
    let mut tree = std::mem::take(&mut g.tree);
    let assets = g.assets.clone().unwrap();
    let library = ember_scene::SceneLibrary::new(Some(&classes), Some(&assets));
    let changed = tree.apply_scene_change(&mut g.servers(), &library);
    g.tree = tree;
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new(), "{changed:?}");
    assert_eq!(g.tree.find_persistent("Music"), Some(id));
    assert_eq!(g.field(id, "found"), Some(Variant::Bool(true)));
}

#[test]
fn a_script_asks_where_the_view_is() {
    let mut tree = NodeTree::with_root(Node2D::default());
    let root = tree.root().unwrap();
    let mut camera = ember_scene::Camera2D::new().named("Cam");
    camera.offset = glam::Vec2::new(10.0, 0.0);
    camera.nudge = glam::Vec2::new(0.0, 4.0);
    let id = tree.insert(camera.at(glam::Vec2::new(100.0, 50.0)));
    tree.attach(id, root).unwrap();
    tree.set_script(id, ScriptRef::new("a.luau"));
    let mut g = Game::project(
        tree,
        &[(
            "a.luau",
            b"export = { got = vec2(0, 0) }
function process(self)
  local c = self:shown_center()
  if c then self.got = c end
end",
        )],
    );
    g.frames(3);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(
        g.field(id, "got"),
        Some(Variant::Vec2(glam::Vec2::new(110.0, 54.0)))
    );
}

#[test]
fn a_script_plays_in_a_group_and_turns_it_down() {
    let (mut g, id) = one("export = { music = 0.25, cave = 0.25 }
         function ready(self)
           audio.set_group_volume(\"cave\", 0.5)
           self.cave = audio.group_volume(\"cave\")
           self.music = audio.group_volume(\"music\")
           audio.play(\"s.wav\", 0.8, 1, { group = \"cave\" })
           audio.play(\"s.wav\")
         end");
    let cave = ember_servers::SoundGroup::new("cave").volume(0.5);
    let mix = ember_servers::Mix::new(vec![cave], vec![("s.wav".into(), "voice".into())]).unwrap();
    ember_servers::AudioServer::set_mix(&mut g.audio, &mix);
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.field(id, "cave"), Some(Variant::Float(0.5)));
    let sound = ember_servers::SoundId::new(1);
    assert_eq!(g.audio.sound_group(sound), Some("cave"));
    assert_eq!(g.audio.heard_volume(sound), Some(0.8 * 0.5 * 0.5));
    // Asked nothing, the mix file says.
    let other = ember_servers::SoundId::new(2);
    assert_eq!(g.audio.sound_group(other), Some("voice"));
}

#[test]
fn a_group_or_an_option_that_is_not_there_is_said() {
    for (line, said) in [
        (
            "audio.play(\"s.wav\", 1, 1, { group = \"musics\" })",
            "no group `musics`",
        ),
        (
            "audio.set_group_volume(\"sfx\", 1)",
            "there are: music, effects, voice",
        ),
        (
            "audio.play(\"s.wav\", 1, 1, { loud = true })",
            "no option `loud`",
        ),
    ] {
        let (mut g, _) = one(&format!("function ready(self) {line} end"));
        g.frames(1);
        let errors = g.errors().join("\n");
        assert!(errors.contains(said), "{line}: {errors}");
    }
}

/// The view is 320 by 180 from the world's origin: heard from (160, 90),
/// and 160 to a side is all the way over.
fn placed(script: &str) -> (Game, NodeId) {
    let (mut g, id) = one(script);
    let view = ember_core::math::Rect::new(0.0, 0.0, 320.0, 180.0);
    ember_servers::RenderingServer::begin_frame(&mut g.render, view);
    (g, id)
}

fn sound(n: u64) -> ember_servers::SoundId {
    ember_servers::SoundId::new(n)
}

#[test]
fn a_sound_at_a_place_is_quieter_far_off_and_to_its_side() {
    let (mut g, _) = placed(
        "export = { step = 0 }
         function ready(self)
           self.drip = audio.play(\"s.wav\", 1, 1, { at = vec2(240, 90), near = 20, reach = 180 })
           audio.play(\"s.wav\")
         end
         function process(self)
           self.step += 1
           if self.step == 2 then self.drip:set_position(vec2(0, 90)) end
         end",
    );
    g.frames(1);
    assert_eq!(g.errors(), Vec::<String>::new());
    // 80 from the ear: 60 of the 160 between near and reach are gone.
    assert_eq!(g.audio.placement(sound(1)), Some((0.625, 0.5)));
    assert_eq!(g.audio.placement(sound(2)), None);
    g.frames(2);
    assert_eq!(g.errors(), Vec::<String>::new());
    assert_eq!(g.audio.placement(sound(1)), Some((0.125, -1.0)));
}

#[test]
fn a_player_is_heard_from_its_node_by_the_listener() {
    let (mut g, _) = placed("");
    let root = g.tree.root().unwrap();
    let ember = g.tree.insert(Node2D::default().named("Fire"));
    g.tree.attach(ember, root).unwrap();
    let wav = ember_servers::AudioServer::load_clip(&mut g.audio, &wav()).unwrap();
    let mut player = AudioPlayer::default().with_clip(wav);
    (player.autoplay, player.sound_reach) = (true, 100.0);
    let player = g.tree.insert(player);
    g.tree.attach(player, ember).unwrap();
    g.move_to(ember, 60.0, 90.0);
    g.frames(1);
    // 100 from the middle of the view: just out of reach.
    assert_eq!(g.audio.placement(sound(1)), Some((0.0, -0.625)));
    g.move_to(ember, 110.0, 90.0);
    g.frames(1);
    assert_eq!(g.audio.placement(sound(1)), Some((0.5, -0.3125)));
    // A listener takes the view's place.
    let ear = g.tree.insert(AudioListener2D::default());
    g.tree.attach(ear, root).unwrap();
    g.move_to(ear, 110.0, 90.0);
    g.frames(1);
    assert_eq!(g.audio.placement(sound(1)), Some((1.0, 0.0)));
}

#[test]
fn a_place_with_no_distance_is_said() {
    for (line, said) in [
        (
            "audio.play(\"s.wav\", 1, 1, { at = vec2(0, 0) })",
            "needs a distance",
        ),
        (
            "audio.play(\"s.wav\"):set_position(vec2(0, 0))",
            "has no place",
        ),
        ("audio.play(\"s.wav\", 1, 1, { at = 3 })", "`at` is a vec2"),
    ] {
        let (mut g, _) = one(&format!("function ready(self) {line} end"));
        g.frames(1);
        let errors = g.errors().join("\n");
        assert!(errors.contains(said), "{line}: {errors}");
    }
}
