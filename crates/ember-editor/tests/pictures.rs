//! D5 (ADR-100): `ember-editor render` and `play`, pictures made with no
//! window to see.
//!
//! The parsers are tested here as plain tests. The runs draw off-screen,
//! so they need a graphics adapter: they are `#[ignore]`d, and run with
//!
//! ```text
//! cargo test -p ember-editor --test pictures -- --ignored
//! ```

use ember_editor::backend::Which;
use ember_editor::cli::Command;
use ember_editor::pictures::{Control, Hands, InputEvent, InputScript, Shoot, TouchStep};
use ember_input::{ActionMap, GamepadAxis, GamepadButton, Key, MouseButton};
use glam::Vec2;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicU32, Ordering};

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

fn shoot(render: bool, s: &str) -> Result<Shoot, String> {
    Shoot::parse(render, &args(s))
}

#[test]
fn render_and_play_are_commands() {
    let Some(Ok(Command::Pictures(r))) = Command::parse(&args("render games/mila -o a.png")) else {
        panic!("render is a command");
    };
    assert!(r.render);
    assert_eq!(r.project, "games/mila");
    assert_eq!(r.out.as_deref(), Some("a.png"));
    assert!(matches!(
        Command::parse(&args("play games/mila --frames 3")),
        Some(Ok(Command::Pictures(Shoot { render: false, .. })))
    ));
    assert!(matches!(
        Command::parse(&args("play --help")),
        Some(Ok(Command::Help(_)))
    ));
    assert!(matches!(
        Command::parse(&args("render")),
        Some(Err(e)) if e.contains("render takes a game folder")
    ));
    // `./play` still opens a folder of that name.
    assert_eq!(Command::parse(&args("./play")), None);
}

#[test]
fn play_reads_its_options() {
    let s = shoot(
        false,
        "games/mila scenes/hall.escene --frames 120 --snap 30,60,30 --input hands.txt \
         -o shots --size 640x360 --seed 7 --backend wgpu",
    )
    .unwrap();
    assert_eq!(
        s,
        Shoot {
            render: false,
            project: "games/mila".into(),
            scene: Some("scenes/hall.escene".into()),
            frames: Some(120),
            snaps: vec![30, 60],
            input: Some("hands.txt".into()),
            out: Some("shots".into()),
            size: Some((640, 360)),
            seed: 7,
            window: false,
            sound: None,
            backend: Which::Wgpu,
        }
    );
    // What draws, by name (ADR-135).
    let s = shoot(false, "g --backend headless").unwrap();
    assert_eq!(s.backend, Which::Headless);
    let why = shoot(false, "g --backend metal").unwrap_err();
    assert!(
        why.contains("metal") && why.contains("wgpu, headless"),
        "{why}"
    );
    // In a real window, for a person (ADR-139); `render` has none.
    assert!(shoot(false, "g --window").unwrap().window);
    assert!(!shoot(false, "g").unwrap().window);
    assert!(shoot(true, "g --window").unwrap_err().contains("--window"));
    let why = shoot(false, "g --window --snap 5").unwrap_err();
    assert!(why.contains("by hand"), "{why}");
    // `--flag=value`, and `--scene` instead of the second word.
    let s = shoot(false, "g --scene=scenes/a.escene --snap=5 --frames=9").unwrap();
    assert_eq!(s.scene.as_deref(), Some("scenes/a.escene"));
    assert_eq!((s.frames, s.snaps), (Some(9), vec![5]));
    assert_eq!(s.seed, 1, "the seed is 1 unless given");
}

#[test]
fn bad_options_say_what_is_wrong() {
    let err = |render, s| shoot(render, s).unwrap_err();
    assert!(err(false, "g --frames 0").contains("from 1"));
    assert!(err(false, "g --frames ten").contains("whole numbers"));
    assert!(err(false, "g --snap 0").contains("from 1"));
    assert!(err(false, "g --frames 10 --snap 5,20").contains("after the last frame"));
    assert!(err(false, "g --size 640").contains("like 640x360"));
    assert!(err(false, "g --size 0x10").contains("each side 1 to"));
    assert!(err(false, "g --size 9000x10").contains("each side 1 to"));
    assert!(err(false, "g --frames").contains("--frames needs a value"));
    assert!(err(false, "g --wat 3").contains("unknown option --wat"));
    assert!(err(false, "g a.escene --scene b.escene").contains("two scenes"));
    assert!(err(false, "g a.escene b.escene").contains("not b.escene"));
    // render takes one picture: no snaps, no hands.
    assert!(err(true, "g --snap 3").contains("unknown option --snap"));
    assert!(err(true, "g --input f").contains("unknown option --input"));
}

#[test]
fn frames_default_to_what_was_asked() {
    let none = InputScript::default();
    let hands = InputScript::parse("90 tap jump").unwrap();
    assert_eq!(shoot(true, "g").unwrap().frame_count(&none), 1);
    assert_eq!(shoot(true, "g --frames 30").unwrap().frame_count(&none), 30);
    assert_eq!(shoot(false, "g").unwrap().frame_count(&none), 60);
    assert_eq!(
        shoot(false, "g --snap 10,200").unwrap().frame_count(&none),
        200
    );
    assert_eq!(shoot(false, "g --snap 10").unwrap().frame_count(&hands), 90);
    assert_eq!(shoot(false, "g --frames 5").unwrap().frame_count(&hands), 5);
}

#[test]
fn an_input_file_reads_line_by_line() {
    let script = InputScript::parse(
        "# the first room\n\
         \n\
         10 press jump\n\
         20 release jump   # let go\n\
         30 tap key:Space\n\
         40 hold right 25\n\
         50 mouse 160 90.5\n\
         60 click 200 120\n\
         70 type Mila the dog\n\
         80 snap\n",
    )
    .unwrap();
    let got: Vec<(usize, u32, InputEvent)> = script
        .lines
        .iter()
        .map(|l| (l.line, l.frame, l.what.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (3, 10, InputEvent::Press("jump".into())),
            (4, 20, InputEvent::Release("jump".into())),
            (5, 30, InputEvent::Tap("key:Space".into())),
            (6, 40, InputEvent::Hold("right".into(), 25)),
            (7, 50, InputEvent::Mouse(Vec2::new(160.0, 90.5))),
            (8, 60, InputEvent::Click(Vec2::new(200.0, 120.0))),
            (9, 70, InputEvent::Type("Mila the dog".into())),
            (10, 80, InputEvent::Snap),
        ]
    );
    assert_eq!(script.snaps(), vec![80]);
    assert_eq!(script.last_frame(), Some(80));
}

#[test]
fn a_wrong_input_line_is_named() {
    let err = |text: &str| InputScript::parse(text).unwrap_err();
    assert!(err("press jump").starts_with("line 1: `press`: a line starts with its frame"));
    assert!(err("0 press jump").contains("from 1"));
    assert!(err("\n5").starts_with("line 2: what happens"));
    assert!(err("5 pres jump").contains("did you mean `press`?"));
    assert!(err("5 press").contains("`press` takes one name"));
    assert!(err("5 hold right").contains("a name and a number of frames"));
    assert!(err("5 hold right 0").contains("1 frame or more"));
    assert!(err("5 mouse 10").contains("x and y"));
    assert!(err("5 click 10 y").contains("x and y"));
    assert!(err("5 type").contains("the text to type"));
    assert!(err("5 snap now").contains("`snap` takes nothing"));
}

fn map() -> ActionMap {
    ActionMap::from_ron(
        r#"(actions: [
            (name: "jump", keys: [Space, W], gamepad: [South]),
            (name: "fire", gamepad: [RightTrigger]),
            (name: "aim", mouse: [Right]),
            (name: "walk", axes: [LeftStickRight]),
            (name: "dash", swipe: [Left]),
        ])"#,
    )
    .unwrap()
}

#[test]
fn a_name_is_an_action_then_a_key() {
    let map = map();
    let named = |n: &str| Control::named(n, Some(&map));
    // An action holds its first binding: a key, a button, the mouse, a stick.
    assert_eq!(named("jump"), Ok(Control::Key(Key::Space)));
    assert_eq!(named("fire"), Ok(Control::Pad(GamepadButton::RightTrigger)));
    assert_eq!(named("aim"), Ok(Control::Mouse(MouseButton::Right)));
    assert_eq!(
        named("walk"),
        Ok(Control::Axis(GamepadAxis::LeftStickRight))
    );
    assert!(named("dash").unwrap_err().contains("swipes only"));
    // Else a key, as the action map writes it, or with a small letter.
    assert_eq!(named("Left"), Ok(Control::Key(Key::Left)));
    assert_eq!(named("enter"), Ok(Control::Key(Key::Enter)));
    // A prefix names a control directly.
    assert_eq!(named("key:W"), Ok(Control::Key(Key::W)));
    assert_eq!(named("pad:North"), Ok(Control::Pad(GamepadButton::North)));
    assert_eq!(named("mouse:Left"), Ok(Control::Mouse(MouseButton::Left)));
    assert_eq!(
        named("axis:LeftTrigger"),
        Ok(Control::Axis(GamepadAxis::LeftTrigger))
    );
    assert!(
        named("pad:Jump")
            .unwrap_err()
            .contains("no pad is called `Jump`")
    );
    assert!(
        named("foot:Left")
            .unwrap_err()
            .contains("key:, pad:, mouse: or axis:")
    );
    let wrong = named("jmp").unwrap_err();
    assert!(wrong.contains("did you mean `jump`?"), "{wrong}");
    assert!(
        wrong.contains("its actions: jump, fire, aim, walk, dash"),
        "{wrong}"
    );
    assert!(
        Control::named("jump", None)
            .unwrap_err()
            .contains("this game has no actions")
    );
}

#[test]
fn hands_press_hold_and_let_go_frame_by_frame() {
    let script = InputScript::parse(
        "2 press jump\n4 release jump\n3 tap pad:South\n5 hold walk 2\n6 click 10 20\n6 type hé",
    )
    .unwrap();
    let mut hands = Hands::new(&script, Some(&map())).unwrap();
    let frames: Vec<_> = (1..=8).map(|f| hands.input(f)).collect();
    let [f1, f2, f3, f4, f5, f6, f7, f8] = &frames[..] else {
        unreachable!()
    };
    assert!(f1.keys_down.is_empty() && f1.keys_pressed.is_empty());
    assert_eq!(
        (&f2.keys_pressed, &f2.keys_down),
        (&vec![Key::Space], &vec![Key::Space])
    );
    assert!(f3.keys_pressed.is_empty() && f3.keys_down == vec![Key::Space]);
    assert_eq!(f3.gamepad_pressed, vec![GamepadButton::South]);
    assert_eq!(f4.gamepad_released, vec![GamepadButton::South]);
    assert_eq!(
        (&f4.keys_released, f4.keys_down.is_empty()),
        (&vec![Key::Space], true)
    );
    assert_eq!(f5.gamepad_left_stick, Vec2::new(1.0, 0.0));
    assert_eq!(f6.gamepad_left_stick, Vec2::new(1.0, 0.0));
    assert_eq!(
        f7.gamepad_left_stick,
        Vec2::ZERO,
        "held for 2 frames: 5 and 6"
    );
    assert!(f6.mouse_left_pressed && f6.mouse_left_down && f6.mouse_pos == Vec2::new(10.0, 20.0));
    assert_eq!(f6.chars_typed, vec!['h', 'é']);
    assert!(f7.mouse_left_released && !f7.mouse_left_down);
    assert_eq!(
        f8.mouse_pos,
        Vec2::new(10.0, 20.0),
        "the mouse stays where it went"
    );
    let wrong = Hands::new(&InputScript::parse("1 tap jmup").unwrap(), Some(&map()));
    assert!(wrong.unwrap_err().starts_with("line 1: `jmup`"));
}

#[test]
fn touch_lines_read_with_or_without_a_finger_id() {
    let script = InputScript::parse(
        "1 touch down 100 50\n\
         2 touch move 2 110 55.5\n\
         3 touch drag 140 50 8\n\
         4 touch drag 3 10 20 2\n\
         5 touch up\n\
         6 touch cancel 2\n\
         7 touch tap 4 30 40\n\
         8 touch hold 30 40 12\n",
    )
    .unwrap();
    let got: Vec<InputEvent> = script.lines.iter().map(|l| l.what.clone()).collect();
    let v = Vec2::new;
    assert_eq!(
        got,
        vec![
            InputEvent::Touch(1, TouchStep::Down(v(100.0, 50.0))),
            InputEvent::Touch(2, TouchStep::Move(v(110.0, 55.5))),
            InputEvent::Touch(1, TouchStep::Drag(v(140.0, 50.0), 8)),
            InputEvent::Touch(3, TouchStep::Drag(v(10.0, 20.0), 2)),
            InputEvent::Touch(1, TouchStep::Up),
            InputEvent::Touch(2, TouchStep::Cancel),
            InputEvent::Touch(4, TouchStep::Tap(v(30.0, 40.0))),
            InputEvent::Touch(1, TouchStep::Hold(v(30.0, 40.0), 12)),
        ]
    );
}

#[test]
fn a_wrong_touch_line_says_what_it_takes() {
    let err = |text: &str| InputScript::parse(text).unwrap_err();
    assert!(err("5 touch").contains("what the finger does"));
    assert!(err("5 touch dwn 1 2").contains("did you mean `down`?"));
    assert!(err("5 touch down 10").contains("`touch down` takes [id] x y"));
    assert!(err("5 touch down 1 2 3 4").contains("[id] x y"));
    assert!(err("5 touch down 0 10 20").contains("whole number from 1"));
    assert!(err("5 touch down 1.5 10 20").contains("whole number from 1"));
    assert!(err("5 touch move x 20").contains("takes numbers"));
    assert!(err("5 touch drag 10 20").contains("[id] x y frames"));
    assert!(err("5 touch drag 10 20 0").contains("1 frame or more"));
    assert!(err("5 touch up 1 2").contains("at most a finger's id"));
    assert!(err("5 pinch").contains("or touch"));
}

#[test]
fn a_finger_touches_before_it_moves_or_lifts() {
    let wrong = |text: &str| Hands::new(&InputScript::parse(text).unwrap(), None).unwrap_err();
    assert!(
        wrong("1 touch up").starts_with("line 1: finger 1 is not down on frame 1"),
        "{}",
        wrong("1 touch up")
    );
    assert!(
        wrong("3 touch down 1 1\n2 touch move 5 5").starts_with("line 2: finger 1 is not down")
    );
    assert!(wrong("1 touch down 1 1\n2 touch down 2 2").contains("already down (since frame 1)"));
    assert!(wrong("1 touch down 1 1\n1 touch up").contains("the frame it touched"));
    assert!(wrong("1 touch tap 1 1\n2 touch move 3 3").starts_with("line 2: finger 1 is not down"));
    // Lines in any order: frame order decides.
    let fine = "4 touch up\n1 touch down 1 1\n2 touch hold 2 5 5 3\n6 touch tap 9 9";
    assert!(Hands::new(&InputScript::parse(fine).unwrap(), None).is_ok());
}

#[test]
fn fingers_touch_slide_and_lift_frame_by_frame() {
    use ember_input::{TouchPhase as P, TouchPoint};
    let script = InputScript::parse(
        "2 touch down 100 50\n\
         4 touch drag 140 50 4\n\
         7 touch up\n\
         9 touch tap 2 30 40\n",
    )
    .unwrap();
    let mut hands = Hands::new(&script, None).unwrap();
    let frames: Vec<Vec<TouchPoint>> = (1..=11).map(|f| hands.input(f).touch_points).collect();
    let one = |x: f32, phase| vec![TouchPoint::new(1, Vec2::new(x, 50.0), phase)];
    assert!(frames[0].is_empty(), "frame 1: no finger yet");
    assert_eq!(frames[1], one(100.0, P::Started));
    assert_eq!(frames[2], one(100.0, P::Stationary));
    // Over 4 frames (4 to 7), 10 a frame; lifted on 7, where it arrives.
    assert_eq!(frames[3], one(110.0, P::Moved));
    assert_eq!(frames[4], one(120.0, P::Moved));
    assert_eq!(frames[5], one(130.0, P::Moved));
    assert_eq!(frames[6], one(140.0, P::Ended), "arrives, then lifts");
    assert!(frames[7].is_empty());
    let two = |phase| vec![TouchPoint::new(2, Vec2::new(30.0, 40.0), phase)];
    assert_eq!(frames[8], two(P::Started));
    assert_eq!(frames[9], two(P::Ended), "a tap lifts on the next frame");
    assert!(frames[10].is_empty());
    assert_eq!(
        hands.input(12).mouse_pos,
        Vec2::ZERO,
        "the mouse does not follow a finger"
    );
}

#[test]
fn two_fingers_pinch() {
    use ember_input::TouchPhase as P;
    let script = InputScript::parse(
        "1 touch down 1 100 50\n\
         1 touch down 2 140 50\n\
         2 touch drag 1 110 50 2\n\
         2 touch drag 2 130 50 2\n\
         4 touch up 1\n\
         4 touch up 2\n",
    )
    .unwrap();
    let mut hands = Hands::new(&script, None).unwrap();
    let at = |f: &[ember_input::TouchPoint]| -> Vec<(u64, f32, P)> {
        f.iter().map(|t| (t.id, t.position.x, t.phase)).collect()
    };
    let f: Vec<_> = (1..=4).map(|n| hands.input(n).touch_points).collect();
    assert_eq!(
        at(&f[0]),
        vec![(1, 100.0, P::Started), (2, 140.0, P::Started)]
    );
    assert_eq!(at(&f[1]), vec![(1, 105.0, P::Moved), (2, 135.0, P::Moved)]);
    assert_eq!(at(&f[2]), vec![(1, 110.0, P::Moved), (2, 130.0, P::Moved)]);
    assert_eq!(at(&f[3]), vec![(1, 110.0, P::Ended), (2, 130.0, P::Ended)]);
}

// —— Runs (off-screen: need a graphics adapter) ——————————————————————————

fn temp(what: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ember-pictures-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A small lit game: a pixel-art canvas, a box the arrows move, a floor
/// under a lamp in the dark, and a script that prints.
fn lit_game() -> PathBuf {
    let dir = temp("lit");
    write(
        &dir,
        "game.eproject",
        r#"(
    format: 1,
    name: "Lit",
    slug: "lit",
    window: (width: 160, height: 90, virtual_resolution: Some((80, 45)), sharp_pixels: true),
    main_scene: "scenes/main.escene",
    actions: Some("actions.ron"),
)"#,
    );
    write(
        &dir,
        "actions.ron",
        r#"(actions: [(name: "left", keys: [Left]), (name: "right", keys: [Right]), (name: "jump", keys: [Space])])"#,
    );
    write(
        &dir,
        "scenes/main.escene",
        r#"(
    format: 1,
    uid: "uid://lit_main",
    nodes: [
        (name: "World", class: "Node2D", script: "scripts/main.luau"),
        (name: "Floor", class: "Shape2D", parent: ".", properties: {
            "position": Vec2(40.0, 40.0), "size": Vec2(80.0, 10.0),
            "color": Color(0.2, 0.6, 0.3, 1.0),
        }),
        (name: "Box", class: "Shape2D", parent: ".", script: "scripts/box.luau", properties: {
            "position": Vec2(20.0, 20.0), "size": Vec2(10.0, 10.0),
        }),
        (name: "Dark", class: "Darkness2D", parent: "."),
        (name: "Lamp", class: "Light2D", parent: ".", properties: {
            "position": Vec2(40.0, 22.0), "radius": Float(30.0),
            "color": Color(1.0, 0.8, 0.5, 1.0),
        }),
    ],
)"#,
    );
    write(
        &dir,
        "scripts/main.luau",
        "function ready(self)\n  print(\"ready\", math.random(1, 1000))\nend\n",
    );
    write(
        &dir,
        "scripts/box.luau",
        "function physics_process(self, dt)\n  \
           self.position = self.position + vec2(input.axis(\"left\", \"right\"), 0)\n  \
           if input.pressed(\"jump\") then print(\"jump at\", self.position.x) end\n\
         end\n",
    );
    write(&dir, "hands.txt", "1 hold right 20\n10 tap jump\n25 snap\n");
    dir
}

fn editor(args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_ember-editor"))
        .args(args)
        .output()
        .expect("ember-editor runs")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A PNG's size and pixels.
fn picture(path: &Path) -> (u32, u32, Vec<[u8; 4]>) {
    let decoder = png::Decoder::new(std::fs::File::open(path).unwrap());
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let pixels = buf[..info.buffer_size()]
        .chunks(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    (info.width, info.height, pixels)
}

fn colours(pixels: &[[u8; 4]]) -> usize {
    let mut seen: Vec<[u8; 4]> = pixels.to_vec();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

#[test]
fn a_missing_game_or_scene_fails_before_any_window() {
    let out = editor(&["render", "/no/such/game"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a game folder"));
    let dir = lit_game();
    let game = dir.to_str().unwrap();
    let out = editor(&["render", game, "scenes/mian.escene"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("did you mean scenes/main.escene?"), "{err}");
    write(&dir, "bad.txt", "5 tap jmup\n");
    let bad = dir.join("bad.txt");
    let out = editor(&["play", game, "--input", bad.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "a bad input file is a bad command"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("line 1: `jmup`"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn render_and_play_leave_the_game_as_it_was() {
    // No registry yet: the scene's files get uids in memory only.
    let dir = lit_game();
    let _ = std::fs::remove_file(dir.join("uid_registry.ron"));
    let out_dir = temp("out");
    let snapshot = |dir: &Path| {
        let mut all = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    all.push((p.clone(), std::fs::read(&p).unwrap()));
                }
            }
        }
        all.sort();
        all
    };
    let before = snapshot(&dir);
    let game = dir.to_str().unwrap();
    let shot = out_dir.join("shot.png");
    let out = editor(&["render", game, "-o", shot.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    let out = editor(&[
        "play",
        game,
        "--frames",
        "5",
        "-o",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert_eq!(snapshot(&dir), before);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn render_draws_the_scene_as_the_player_does() {
    let dir = lit_game();
    let shot = dir.join("shot.png");
    let out = editor(&[
        "render",
        dir.to_str().unwrap(),
        "-o",
        shot.to_str().unwrap(),
    ]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{log}");
    assert!(
        log.contains(&format!("[1] snap: {}", shot.display())),
        "{log}"
    );
    assert!(log.contains("[0] print: ready"), "{log}");
    assert!(
        log.ends_with("done: 1 frame, 1 picture, 0 errors\n"),
        "{log}"
    );
    let (w, h, pixels) = picture(&shot);
    assert_eq!((w, h), (160, 90), "the game's window size");
    assert!(
        colours(&pixels) > 3,
        "not blank: the floor, the box and the light"
    );
    assert!(
        pixels.iter().all(|p| p[3] == 255),
        "opaque, as the window shows it"
    );
    // The box (white, half lit) is at the top-left, on black; the
    // bottom-left corner, away from the lamp, is dark but not black: the
    // floor's green.
    let at = |x: u32, y: u32| pixels[(y * w + x) as usize];
    let sum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    assert!(sum(at(40, 40)) > 300, "the box: {:?}", at(40, 40));
    assert_eq!(at(150, 10), [0, 0, 0, 255], "nothing drawn there");
    let corner = at(2, 88);
    assert!(
        corner[1] > corner[0] && corner[1] > 0,
        "the floor, darkened: {corner:?}"
    );

    let big = dir.join("big.png");
    let out = editor(&[
        "render",
        dir.to_str().unwrap(),
        "--size",
        "320x240",
        "-o",
        big.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(picture(&big).0, 320);
    assert_eq!(picture(&big).1, 240);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `game.eproject` says how the game's physics and touch work, and the
/// tools play the game by it, as `ember-player` does.
#[test]
fn play_uses_the_projects_settings() {
    for settings in ["physics: (gravity: 0.0), mouse_touch: true,", ""] {
        let dir = temp("settings");
        write(
            &dir,
            "game.eproject",
            &format!(
                r#"(format: 1, name: "S", slug: "s", version: "0.1.0",
    main_scene: "scenes/main.escene", {settings})"#
            ),
        );
        write(
            &dir,
            "scenes/main.escene",
            r#"(format: 1, uid: "uid://settings", nodes: [
    (name: "Main", class: "RigidBody2D", script: "main.luau",
     properties: { "position": Vec2(40.0, 10.0) }),
    (name: "Shape", class: "CollisionShape2D", parent: "."),
])"#,
        );
        write(
            &dir,
            "main.luau",
            r#"local frames = 0
function process(self, dt)
    frames += 1
    if #input.touches() > 0 then print("touch") end
    if frames == 30 then print("y " .. math.floor(self.position.y)) end
end
"#,
        );
        write(&dir, "keys.txt", "5 click 20 20\n");
        let out = editor(&[
            "play",
            dir.to_str().unwrap(),
            "--frames",
            "40",
            "--input",
            dir.join("keys.txt").to_str().unwrap(),
            "--backend",
            "headless",
        ]);
        let log = stdout(&out);
        assert!(log.contains("print: y "), "{log}");
        assert_eq!(log.contains("print: y 10"), !settings.is_empty(), "{log}");
        assert_eq!(log.contains("print: touch"), !settings.is_empty(), "{log}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The headless backend (ADR-135) plays the game with no window and no
/// display: the scripts run and the input script is followed, nothing
/// is drawn, and asking it for a picture is refused before it starts.
#[test]
fn play_runs_with_no_display_on_the_headless_backend() {
    let dir = lit_game();
    let game = dir.to_str().unwrap();
    let keys = dir.join("keys.txt");
    std::fs::write(&keys, "1 hold right 20\n10 tap jump\n").unwrap();
    let out = editor(&[
        "play",
        game,
        "--frames",
        "30",
        "--input",
        keys.to_str().unwrap(),
        "--backend",
        "headless",
    ]);
    let log = stdout(&out);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{log}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(log.contains("[0] print: ready"), "{log}");
    assert!(log.contains("print: jump at"), "{log}");
    assert!(
        !dir.join("shots").exists()
            || std::fs::read_dir(dir.join("shots"))
                .unwrap()
                .next()
                .is_none()
    );

    let out = editor(&["play", game, "--snap", "5", "--backend", "headless"]);
    assert_eq!(out.status.code(), Some(2));
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(why.contains("headless backend draws no pictures"), "{why}");
    let out = editor(&["render", game, "-o", "a.png", "--backend", "headless"]);
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn play_moves_fingers_and_a_drag_swipes() {
    let dir = temp("touch");
    write(
        &dir,
        "game.eproject",
        r#"(
    format: 1,
    name: "Touch",
    slug: "touch",
    window: (width: 160, height: 90, virtual_resolution: Some((80, 45)), sharp_pixels: true),
    main_scene: "scenes/main.escene",
    actions: Some("actions.ron"),
)"#,
    );
    write(
        &dir,
        "actions.ron",
        r#"(actions: [(name: "flick", swipe: [Right])], swipe_distance: 10.0)"#,
    );
    write(
        &dir,
        "scenes/main.escene",
        r#"(format: 1, uid: "uid://touch_main", nodes: [
        (name: "World", class: "Node2D", script: "scripts/main.luau"),
    ])"#,
    );
    write(
        &dir,
        "scripts/main.luau",
        "function physics_process(self, dt)\n  \
           for _, t in ipairs(input.touches()) do\n    \
             print(\"touch\", t.id, t.phase, t.position.x, t.position.y)\n  \
           end\n  \
           if input.pressed(\"flick\") then print(\"flick\") end\n\
         end\n",
    );
    write(
        &dir,
        "hands.txt",
        "2 touch down 100 50\n4 touch drag 140 50 4\n7 touch up\n9 touch tap 2 30 40\n",
    );
    let out = editor(&[
        "play",
        dir.to_str().unwrap(),
        "--frames",
        "11",
        "--input",
        dir.join("hands.txt").to_str().unwrap(),
        "-o",
        dir.join("out").to_str().unwrap(),
    ]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{log}");
    // Window pixels on an 80×45 canvas twice smaller: halved.
    let want = "[2] print: touch\t1\tstarted\t50\t25\n\
                [3] print: touch\t1\theld\t50\t25\n\
                [4] print: touch\t1\tmoved\t55\t25\n\
                [5] print: touch\t1\tmoved\t60\t25\n\
                [5] print: flick\n\
                [6] print: touch\t1\tmoved\t65\t25\n\
                [7] print: touch\t1\tended\t70\t25\n\
                [9] print: touch\t2\tstarted\t15\t20\n\
                [10] print: touch\t2\tended\t15\t20\n\
                done: 11 frames, 0 pictures, 0 errors\n";
    assert!(log.ends_with(want), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn play_follows_the_hands_and_runs_the_same_twice() {
    let dir = lit_game();
    let game = dir.to_str().unwrap();
    let hands = dir.join("hands.txt");
    let run = |out: &Path| {
        editor(&[
            "play",
            game,
            "--snap",
            "1",
            "--input",
            hands.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ])
    };
    let (a, b) = (dir.join("a"), dir.join("b"));
    let first = run(&a);
    let log = stdout(&first);
    assert_eq!(first.status.code(), Some(0), "{log}");
    let lines: Vec<&str> = log.lines().collect();
    assert!(
        lines[0].starts_with("play: scenes/main.escene of Lit"),
        "{log}"
    );
    assert!(lines[0].ends_with("160×90, 25 frames, seed 1"), "{log}");
    assert!(lines[1].starts_with("[0] print: ready\t"), "{log}");
    assert!(log.contains(&format!("[1] snap: {}", a.join("main-0001.png").display())));
    // Held right from frame 1: the box went 1 unit a frame.
    assert!(log.contains("[10] print: jump at\t30\n"), "{log}");
    assert!(log.contains(&format!("[25] snap: {}", a.join("main-0025.png").display())));
    assert!(
        log.ends_with("done: 25 frames, 2 pictures, 0 errors\n"),
        "{log}"
    );
    let second = run(&b);
    assert_eq!(
        stdout(&second).replace(b.to_str().unwrap(), a.to_str().unwrap()),
        log
    );
    for name in ["main-0001.png", "main-0025.png"] {
        let (x, y) = (picture(&a.join(name)), picture(&b.join(name)));
        assert!(x == y, "{name} is the same both times");
    }
    assert!(
        picture(&a.join("main-0001.png")).2 != picture(&a.join("main-0025.png")).2,
        "the box moved"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_script_error_is_logged_with_its_frame_and_fails() {
    let dir = lit_game();
    write(
        &dir,
        "scripts/box.luau",
        "local n = 0\nfunction process(self, dt)\n  n += 1\n  if n == 3 then error(\"boom\") end\nend\n",
    );
    let out = editor(&["play", dir.to_str().unwrap(), "--frames", "5"]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(log.contains("[3] error: "), "{log}");
    assert!(log.contains("boom"), "{log}");
    assert!(
        log.ends_with("done: 5 frames, 0 pictures, 1 error\n"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `perf.frame()` reads real numbers in `play`, with a pixel-art canvas
/// and a snapped camera too (each frame drawn in two passes, v0.5 E1).
#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn perf_reads_the_frames_numbers_in_play() {
    let dir = lit_game();
    write(
        &dir,
        "scenes/main.escene",
        r#"(
    format: 1,
    uid: "uid://lit_main",
    nodes: [
        (name: "World", class: "Node2D", script: "scripts/main.luau"),
        (name: "Box", class: "Shape2D", parent: ".", properties: { "size": Vec2(10.0, 10.0) }),
        (name: "Cam", class: "Camera2D", parent: ".", properties: { "pixel_snap": Bool(true) }),
    ],
)"#,
    );
    write(
        &dir,
        "scripts/main.luau",
        "local n = 0\nfunction process(self, dt)\n  n += 1\n  \
           local s = 0\n  for i = 1, 20000 do s += i end\n  \
           local f = perf.frame()\n  \
           if n == 4 then print(\"perf\", f.scripts > 0, f.process > 0, f.draw > 0, \
             f.total >= f.scripts, f.draw_calls > 0, f.nodes) end\n\
         end\n",
    );
    let out = editor(&["play", dir.to_str().unwrap(), "--frames", "4"]);
    let log = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{log}");
    assert!(
        log.contains("[4] print: perf\ttrue\ttrue\ttrue\ttrue\ttrue\t3"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A white room in the dark with a lamp in the middle: a wall of tiles
/// on its left, a box with `casts_shadow` on its right (v0.4 L3).
fn shadow_game(sharp: bool) -> PathBuf {
    let dir = temp("shadows");
    let canvas = if sharp {
        "virtual_resolution: Some((160, 90)), sharp_pixels: true"
    } else {
        "virtual_resolution: None"
    };
    write(
        &dir,
        "game.eproject",
        &format!(
            r#"(format: 1, name: "Shadows", slug: "shadows", window: (width: 160, height: 90, {canvas}), main_scene: "scenes/main.escene")"#
        ),
    );
    write(
        &dir,
        "tiles/walls.etileset",
        r#"(tile_size: (10.0, 10.0), tiles: [(symbol: '#', name: "wall", color: (0.5, 0.5, 0.5, 1.0))])"#,
    );
    let scene = |script: &str, blur: f32| {
        format!(
            r##"(
    format: 1,
    uid: "uid://shadows_main",
    nodes: [
        (name: "Room", class: "Node2D"{script}),
        (name: "Floor", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(80.0, 45.0), "size": Vec2(160.0, 90.0),
        }}),
        (name: "Wall", class: "TileMap", parent: ".", properties: {{
            "cell_size": Vec2(10.0, 10.0), "collision_layer": Int(1),
            "position": Vec2(50.0, 30.0), "tile_set": String("tiles/walls.etileset"),
            "rows": Array([String("#"), String("#"), String("#")]),
        }}),
        (name: "Box", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(105.0, 45.0), "size": Vec2(6.0, 30.0),
            "color": Color(0.5, 0.5, 0.5, 1.0), "casts_shadow": Bool(true),
        }}),
        (name: "Dark", class: "Darkness2D", parent: ".", properties: {{
            "color": Color(0.0, 0.0, 0.0, 1.0),
        }}),
        (name: "Lamp", class: "Light2D", parent: ".", properties: {{
            "position": Vec2(80.0, 45.0), "radius": Float(75.0), "energy": Float(3.0),
            "shadows": Bool(true), "shadow_blur": Float({blur:?}),
        }}),
    ],
)"##
        )
    };
    write(&dir, "scenes/main.escene", &scene("", 0.0));
    write(
        &dir,
        "scenes/off.escene",
        &scene(r#", script: "scripts/off.luau""#, 0.0),
    );
    write(&dir, "scenes/soft.escene", &scene("", 6.0));
    write(
        &dir,
        "scripts/off.luau",
        "function ready(self)\n  tree.set_shadows(false)\nend\n",
    );
    dir
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn walls_and_shapes_cast_shadows_that_can_be_turned_off() {
    for sharp in [false, true] {
        let dir = shadow_game(sharp);
        let shoot = |scene: &str| {
            let shot = dir.join(format!("{scene}.png"));
            let out = editor(&[
                "render",
                dir.to_str().unwrap(),
                &format!("scenes/{scene}.escene"),
                "-o",
                shot.to_str().unwrap(),
            ]);
            assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
            let (w, _, pixels) = picture(&shot);
            move |x: u32, y: u32| {
                let p = pixels[(y * w + x) as usize];
                u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
            }
        };
        let on = shoot("main");
        let msg = format!("sharp pixels: {sharp}");
        assert!(on(80, 15) > 600, "lit above the lamp ({msg})");
        assert!(
            on(40, 45) < 60,
            "dark behind the wall ({msg}): {}",
            on(40, 45)
        );
        assert!(
            on(125, 45) < 60,
            "dark behind the box ({msg}): {}",
            on(125, 45)
        );
        assert!(
            on(52, 45) > 150,
            "the wall's face is lit ({msg}): {}",
            on(52, 45)
        );
        assert!(on(40, 5) > 150, "beside the shadow ({msg}): {}", on(40, 5));
        let off = shoot("off");
        assert!(off(40, 45) > 300, "no shadow when turned off ({msg})");
        assert!(off(125, 45) > 300, "no shadow when turned off ({msg})");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_blurred_light_softens_its_shadows_edges() {
    // v0.4 L3b (ADR-105): the box's shadow, crossed above its upper edge,
    // goes from dark to lit over more pixels with `shadow_blur`; its core
    // stays dark and the light beside it stays lit.
    for sharp in [false, true] {
        let dir = shadow_game(sharp);
        let shoot = |scene: &str| {
            let shot = dir.join(format!("{scene}.png"));
            let out = editor(&[
                "render",
                dir.to_str().unwrap(),
                &format!("scenes/{scene}.escene"),
                "-o",
                shot.to_str().unwrap(),
            ]);
            assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
            let (w, h, pixels) = picture(&shot);
            (w, h, pixels)
        };
        let msg = format!("sharp pixels: {sharp}");
        // Down the column x = 120 (of 160) from the top to the middle:
        // lit, then the shadow's upper edge, then dark. The steepest step
        // between two pixels is the edge: much gentler when blurred.
        let column = |(w, h, pixels): &(u32, u32, Vec<[u8; 4]>)| {
            let x = 120 * w / 160;
            (0..h / 2)
                .map(|y| {
                    let p = pixels[(y * w + x) as usize];
                    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
                })
                .collect::<Vec<u32>>()
        };
        let steepest = |v: &[u32]| v.windows(2).map(|p| p[0].abs_diff(p[1])).max().unwrap();
        let hard = shoot("main");
        let soft = shoot("soft");
        let (hard_values, soft_values) = (column(&hard), column(&soft));
        let both = format!("{hard_values:?}\n{soft_values:?}");
        assert!(soft_values[0] > 150, "lit above ({msg}): {both}");
        assert!(
            soft_values[0].abs_diff(hard_values[0]) < 30,
            "the same far from the edge ({msg}): {both}"
        );
        assert!(
            steepest(&soft_values) * 2 < steepest(&hard_values),
            "a softer edge ({msg}): {both}"
        );
        assert_eq!(
            soft_values.last(),
            Some(&0),
            "dark behind the box ({msg}): {both}"
        );
        let at = |(w, _, pixels): &(u32, u32, Vec<[u8; 4]>), x: u32, y: u32| {
            let p = pixels[((y * w / 160) * w + x * w / 160) as usize];
            u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
        };
        assert!(at(&soft, 125, 45) < 60, "its core is dark ({msg})");
        assert!(at(&soft, 40, 45) < 60, "the wall's too ({msg})");
        assert!(at(&soft, 80, 15) > 600, "lit above the lamp ({msg})");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A dome under a lamp straight above it (v0.5 A2, ADR-111): with a
/// normal map or without.
fn relief_game(sharp: bool) -> PathBuf {
    let dir = temp("relief");
    let canvas = if sharp {
        "virtual_resolution: Some((160, 90)), sharp_pixels: true"
    } else {
        "virtual_resolution: None"
    };
    write(
        &dir,
        "game.eproject",
        &format!(
            r#"(format: 1, name: "Relief", slug: "relief", window: (width: 160, height: 90, {canvas}), main_scene: "scenes/main.escene")"#
        ),
    );
    let art = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ember-player/litcheck/art");
    for name in ["stone.png", "stone_n.png"] {
        std::fs::create_dir_all(dir.join("art")).unwrap();
        std::fs::copy(art.join(name), dir.join("art").join(name)).unwrap();
    }
    let scene = |normal: &str, light: &str| {
        format!(
            r##"(
    format: 1,
    uid: "uid://relief_main",
    nodes: [
        (name: "Room", class: "Node2D"),
        (name: "Floor", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(80.0, 45.0), "size": Vec2(160.0, 90.0),
        }}),
        (name: "Stone", class: "Sprite", parent: ".", properties: {{
            "texture": String("art/stone.png"), "filter": String("Nearest"),
            "position": Vec2(80.0, 50.0), {normal}
        }}),
        (name: "Dark", class: "Darkness2D", parent: ".", properties: {{
            "color": Color(0.0, 0.0, 0.0, 1.0),
        }}),
        (name: "Lamp", class: "Light2D", parent: ".", properties: {{
            "position": Vec2(80.0, 2.0), "radius": Float(140.0), "energy": Float(1.5), {light}
        }}),
    ],
)"##
        )
    };
    let with = r#""normal_map": String("art/stone_n.png"),"#;
    write(
        &dir,
        "scenes/main.escene",
        &scene(with, r#""height": Float(16.0),"#),
    );
    write(
        &dir,
        "scenes/flat.escene",
        &scene("", r#""height": Float(16.0),"#),
    );
    write(
        &dir,
        "scenes/high.escene",
        &scene(with, r#""height": Float(400.0),"#),
    );
    dir
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_normal_map_shades_a_sprite_by_the_light_and_no_map_changes_nothing() {
    for sharp in [false, true] {
        let dir = relief_game(sharp);
        let shoot = |scene: &str| {
            let shot = dir.join(format!("{scene}.png"));
            let out = editor(&[
                "render",
                dir.to_str().unwrap(),
                &format!("scenes/{scene}.escene"),
                "-o",
                shot.to_str().unwrap(),
            ]);
            assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
            picture(&shot)
        };
        // The mean brightness of a box of the picture (the sprite is 48
        // pixels wide, centred on (80, 50) of 160 × 90).
        let mean = |(w, _, pixels): &(u32, u32, Vec<[u8; 4]>), x: u32, y: u32, size: u32| {
            let (x, y, size) = (x * w / 160, y * w / 160, size * w / 160);
            let sum: u32 = (y..y + size)
                .flat_map(|j| (x..x + size).map(move |i| (i, j)))
                .map(|(i, j)| {
                    let p = pixels[(j * w + i) as usize];
                    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
                })
                .sum();
            sum as f32 / (size * size) as f32
        };
        let msg = format!("sharp pixels: {sharp}");
        let relief = shoot("main");
        let flat = shoot("flat");
        let high = shoot("high");
        // The lamp is above: green up, so the top of the dome faces it.
        let (top, bottom) = (mean(&relief, 70, 33, 20), mean(&relief, 70, 57, 20));
        assert!(
            top > bottom * 1.6,
            "the top faces the lamp ({msg}): {top} {bottom}"
        );
        // Without a map the same sprite is lit by distance alone.
        let (top, bottom) = (mean(&flat, 70, 33, 20), mean(&flat, 70, 57, 20));
        assert!(
            top < bottom * 1.6,
            "flat light has no relief ({msg}): {top} {bottom}"
        );
        // Left and right of the dome are alike: the lamp is above it.
        let (left, right) = (mean(&relief, 58, 40, 12), mean(&relief, 90, 40, 12));
        assert!(
            left.abs_diff_f(right) < 0.1 * left.max(right),
            "{msg}: {left} {right}"
        );
        // A high lamp lights the dome nearly flat: less relief.
        let (top, bottom) = (mean(&high, 70, 33, 20), mean(&high, 70, 57, 20));
        let (ftop, fbottom) = (mean(&relief, 70, 33, 20), mean(&relief, 70, 57, 20));
        assert!(top / bottom < ftop / fbottom, "{msg}: {top} {bottom}");
        // What no normal map covers is lit as before, to a rounding.
        for (x, y) in [(10, 80), (150, 10), (40, 20)] {
            let (a, b) = (mean(&relief, x, y, 4), mean(&flat, x, y, 4));
            assert!(
                a.abs_diff_f(b) < 12.0,
                "the floor at {x},{y} ({msg}): {a} {b}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A PNG of `w × h` pixels where `pixel(x, y)` gives each one.
fn write_png(path: &Path, w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) {
    let mut e = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect();
    e.write_header().unwrap().write_image_data(&data).unwrap();
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn an_opaque_normal_map_covers_only_where_its_sprite_shows() {
    // Over the stone, a sprite that shows only a 4 × 4 corner, with a
    // normal map saved fully opaque and facing down. The stone's relief
    // must still show everywhere else.
    let dir = relief_game(false);
    write_png(&dir.join("art/ghost.png"), 48, 48, |x, y| {
        if x < 4 && y < 4 {
            [90, 90, 90, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    write_png(&dir.join("art/ghost_n.png"), 48, 48, |_, _| {
        [128, 10, 160, 255]
    });
    let main = std::fs::read_to_string(dir.join("scenes/main.escene")).unwrap();
    let ghost = r#"(name: "Ghost", class: "Sprite", parent: ".", properties: {
            "texture": String("art/ghost.png"), "filter": String("Nearest"),
            "position": Vec2(80.0, 50.0), "normal_map": String("art/ghost_n.png"),
        }),
        (name: "Dark""#;
    write(
        &dir,
        "scenes/covered.escene",
        &main.replacen(r#"(name: "Dark""#, ghost, 1),
    );
    let shoot = |scene: &str| {
        let shot = dir.join(format!("{scene}.png"));
        let out = editor(&[
            "render",
            dir.to_str().unwrap(),
            &format!("scenes/{scene}.escene"),
            "-o",
            shot.to_str().unwrap(),
        ]);
        assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
        picture(&shot)
    };
    let mean = |(w, _, pixels): &(u32, u32, Vec<[u8; 4]>), x: u32, y: u32, size: u32| {
        let (x, y, size) = (x * w / 160, y * w / 160, size * w / 160);
        let sum: u32 = (y..y + size)
            .flat_map(|j| (x..x + size).map(move |i| (i, j)))
            .map(|(i, j)| {
                let p = pixels[(j * w + i) as usize];
                u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
            })
            .sum();
        sum as f32 / (size * size) as f32
    };
    let (alone, covered) = (shoot("main"), shoot("covered"));
    for (x, y) in [(70, 33), (70, 57)] {
        let (a, b) = (mean(&alone, x, y, 20), mean(&covered, x, y, 20));
        assert!(
            a.abs_diff_f(b) < 0.08 * a.max(b) + 2.0,
            "the stone's relief at {x},{y} under the clear part: {a} {b}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_shape_drawn_between_normal_maps_leaves_the_next_its_relief() {
    // Two more stones, each of a picture of its own, and a small shape
    // far from all three: drawn before the last stone or before them
    // all, the picture is the same. (The shape is written flat; the
    // stone after it was once written with the shape's numbers.)
    let dir = relief_game(false);
    for copy in ["stone2.png", "stone3.png"] {
        std::fs::copy(dir.join("art/stone.png"), dir.join("art").join(copy)).unwrap();
    }
    let main = std::fs::read_to_string(dir.join("scenes/main.escene")).unwrap();
    let patch = r#"(name: "Patch", class: "Shape2D", parent: ".", properties: {
            "position": Vec2(12.0, 8.0), "size": Vec2(10.0, 6.0),
            "color": Color(0.2, 0.6, 0.3, 1.0),
        }),
        "#;
    let second = r#"(name: "Second", class: "Sprite", parent: ".", properties: {
            "texture": String("art/stone2.png"), "filter": String("Nearest"),
            "position": Vec2(132.0, 50.0), "normal_map": String("art/stone_n.png"),
        }),
        "#;
    let third = r#"(name: "Third", class: "Sprite", parent: ".", properties: {
            "texture": String("art/stone3.png"), "filter": String("Nearest"),
            "position": Vec2(28.0, 50.0), "normal_map": String("art/stone_n.png"),
        }),
        "#;
    let (stone, dark) = (r#"(name: "Stone""#, r#"(name: "Dark""#);
    write(
        &dir,
        "scenes/between.escene",
        &main.replacen(dark, &format!("{second}{patch}{third}{dark}"), 1),
    );
    write(
        &dir,
        "scenes/before.escene",
        &main
            .replacen(stone, &format!("{patch}{stone}"), 1)
            .replacen(dark, &format!("{second}{third}{dark}"), 1),
    );
    let shoot = |scene: &str| {
        let shot = dir.join(format!("{scene}.png"));
        let out = editor(&[
            "render",
            dir.to_str().unwrap(),
            &format!("scenes/{scene}.escene"),
            "-o",
            shot.to_str().unwrap(),
        ]);
        assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
        picture(&shot)
    };
    let (between, before) = (shoot("between"), shoot("before"));
    assert_eq!(between.0, before.0);
    let differing = between
        .2
        .iter()
        .zip(&before.2)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "pixels that depend on when the shape is drawn"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_sprite_with_a_material_covers_the_relief_under_it() {
    // An opaque sprite with the built-in outline material over the stone:
    // the light shades it flat, as it does a plain sprite (the material
    // draw ends in a plain draw, which covers the relief).
    let dir = relief_game(false);
    write_png(&dir.join("art/cover.png"), 48, 48, |_, _| [60, 60, 60, 255]);
    let main = std::fs::read_to_string(dir.join("scenes/main.escene")).unwrap();
    let cover = r#"(name: "Cover", class: "Sprite", parent: ".", properties: {
            "texture": String("art/cover.png"), "filter": String("Nearest"),
            "position": Vec2(80.0, 50.0), "material": String("outline"),
        }),
        (name: "Dark""#;
    write(
        &dir,
        "scenes/covered.escene",
        &main.replacen(r#"(name: "Dark""#, cover, 1),
    );
    let shot = dir.join("covered.png");
    let out = editor(&[
        "render",
        dir.to_str().unwrap(),
        "scenes/covered.escene",
        "-o",
        shot.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    let (w, _, pixels) = picture(&shot);
    let mean = |x: u32, y: u32, size: u32| {
        let (x, y, size) = (x * w / 160, y * w / 160, size * w / 160);
        let sum: u32 = (y..y + size)
            .flat_map(|j| (x..x + size).map(move |i| (i, j)))
            .map(|(i, j)| {
                let p = pixels[(j * w + i) as usize];
                u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
            })
            .sum();
        sum as f32 / (size * size) as f32
    };
    let (top, bottom) = (mean(70, 33, 20), mean(70, 57, 20));
    assert!(
        top > 0.0 && bottom > 0.0,
        "the cover is lit: {top} {bottom}"
    );
    assert!(
        top < bottom * 1.6,
        "no relief under the cover: {top} {bottom}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// —— A5: the pixel-perfect camera ————————————————————————————————————

/// A 16 × 9 canvas in a `width` × `height` window, with sharp pixels: a
/// red 1-pixel bar at canvas x 4 and a green one 1.4 further right (it
/// stands between two pixels), on a dark floor. `camera` is the
/// `Camera2D` properties, or empty for none.
fn camera_game(width: u32, height: u32, scale: &str) -> PathBuf {
    let dir = temp("pixelcam");
    write(
        &dir,
        "game.eproject",
        &format!(
            r#"(format: 1, name: "Cam", slug: "cam", window: (width: {width}, height: {height}, virtual_resolution: Some((16, 9)), sharp_pixels: true{scale}), main_scene: "scenes/main.escene")"#
        ),
    );
    dir
}

fn camera_scene(dir: &Path, name: &str, camera: &str) {
    let cam = if camera.is_empty() {
        String::new()
    } else {
        format!(r#"(name: "Cam", class: "Camera2D", parent: ".", properties: {{ {camera} }}),"#)
    };
    write(
        dir,
        &format!("scenes/{name}.escene"),
        &format!(
            r##"(
    format: 1,
    uid: "uid://cam_{name}",
    nodes: [
        (name: "World", class: "Node2D"),
        (name: "Floor", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(20.0, 4.5), "size": Vec2(60.0, 9.0), "color": Color(0.1, 0.1, 0.1, 1.0),
        }}),
        (name: "A", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(4.5, 4.5), "size": Vec2(1.0, 4.0), "color": Color(1.0, 0.0, 0.0, 1.0),
        }}),
        (name: "B", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(5.9, 4.5), "size": Vec2(1.0, 4.0), "color": Color(0.0, 1.0, 0.0, 1.0),
        }}),
        {cam}
    ],
)"##
        ),
    );
}

/// Render `scene` of `dir`; the picture's pixels and width.
fn shoot_scene(dir: &Path, scene: &str) -> (u32, Vec<[u8; 4]>) {
    let shot = dir.join(format!("{scene}.png"));
    let out = editor(&[
        "render",
        dir.to_str().unwrap(),
        &format!("scenes/{scene}.escene"),
        "-o",
        shot.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    if let Ok(keep) = std::env::var("EMBER_A5_PICTURES") {
        let _ = std::fs::create_dir_all(&keep);
        let _ = std::fs::copy(&shot, Path::new(&keep).join(format!("{scene}.png")));
    }
    let (w, _, pixels) = picture(&shot);
    (w, pixels)
}

/// The first screen x of the row where red / green stands out.
fn bar_left(w: u32, pixels: &[[u8; 4]], y: u32, red: bool) -> Option<u32> {
    (0..w).find(|&x| {
        let p = pixels[(y * w + x) as usize];
        if red {
            p[0] > 200 && p[1] < 60
        } else {
            p[1] > 200 && p[0] < 60
        }
    })
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_snapped_camera_keeps_pixels_together_and_a_loose_one_lets_them_swim() {
    // 160 × 90 window: the 16 × 9 canvas at 10 screen pixels a pixel.
    let dir = camera_game(160, 90, ", scale: Integer");
    // The camera centre moves 8.0 → 8.3 → 8.6 in tenths of a pixel.
    let cases = [("0", "8.0"), ("3", "8.3"), ("6", "8.6")];
    let mut gaps_loose = Vec::new();
    let mut lefts_smooth = Vec::new();
    let mut lefts_classic = Vec::new();
    for (tag, x) in cases {
        let at = format!(r#""position": Vec2({x}, 4.5)"#);
        for (kind, extra) in [
            ("loose", ""),
            ("smooth", r#", "pixel_snap": Bool(true)"#),
            (
                "classic",
                r#", "pixel_snap": Bool(true), "smooth_scroll": Bool(false)"#,
            ),
        ] {
            let name = format!("{kind}{tag}");
            camera_scene(&dir, &name, &format!("{at}{extra}"));
            let (w, px) = shoot_scene(&dir, &name);
            let (a, b) = (bar_left(w, &px, 45, true), bar_left(w, &px, 45, false));
            match kind {
                "loose" => gaps_loose.push(b.zip(a).map(|(b, a)| b as i64 - a as i64)),
                "smooth" => lefts_smooth.push((a, b)),
                _ => lefts_classic.push((a, b)),
            }
        }
    }
    // Classic: the picture moves by whole canvas pixels (10 screen
    // pixels): 8.0 and 8.3 are the same, and the bars stay 10 apart.
    assert_eq!(lefts_classic[0], lefts_classic[1]);
    for (a, b) in &lefts_classic {
        assert_eq!(a.unwrap() % 10, 0, "a whole canvas pixel");
        assert_eq!(b.unwrap() - a.unwrap(), 10, "the same gap every time");
    }
    assert_eq!(
        lefts_classic[2].0.unwrap() + 10,
        lefts_classic[0].0.unwrap()
    );
    // Smooth: the same whole-pixel pictures, shown moved by the part of
    // a pixel the snap took (whole screen pixels): the gap holds, and
    // 8.3 sits 3 screen pixels left of 8.0, 8.6 sits 6 left.
    for (a, b) in &lefts_smooth {
        assert_eq!(b.unwrap() - a.unwrap(), 10, "the same gap every time");
    }
    let base = lefts_smooth[0].0.unwrap() as i64;
    assert_eq!(lefts_smooth[1].0.unwrap() as i64, base - 3);
    assert_eq!(lefts_smooth[2].0.unwrap() as i64, base - 6);
    // Loose: the two bars slide against each other as the camera moves.
    let gaps: Vec<i64> = gaps_loose.into_iter().flatten().collect();
    assert!(
        gaps.windows(2).any(|g| g[0] != g[1]),
        "no camera snap: the gap changes, {gaps:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_whole_number_scale_makes_every_pixel_the_same_size_with_bars_around() {
    // 175 × 100: fit would give 10.9 times, whole gives 10, bars of 7
    // and 5 screen pixels.
    let dir = camera_game(175, 100, ", scale: Integer");
    camera_scene(&dir, "main", "");
    let (w, px) = shoot_scene(&dir, "main");
    let at = |x: u32, y: u32| px[(y * w + x) as usize];
    let black = [0, 0, 0, 255];
    assert_eq!(at(6, 50), black, "a bar left of the canvas");
    assert_ne!(at(7, 50), black, "the canvas starts on a whole pixel");
    assert_ne!(at(166, 50), black);
    assert_eq!(at(167, 50), black, "a bar right of it");
    assert_eq!(at(80, 4), black);
    assert_ne!(at(80, 5), black);
    assert_ne!(at(80, 94), black);
    assert_eq!(at(80, 95), black);
    // The red bar is exactly 10 screen pixels wide: a whole pixel.
    let red: Vec<u32> = (0..w)
        .filter(|&x| {
            let p = at(x, 50);
            p[0] > 200 && p[1] < 60
        })
        .collect();
    assert_eq!(red.len(), 10, "{red:?}");
    assert_eq!(red[0], 7 + 4 * 10);
    // The old fit scale is unchanged by default.
    let fit = camera_game(175, 100, "");
    camera_scene(&fit, "main", "");
    let (w, px) = shoot_scene(&fit, "main");
    let wide = (0..w)
        .filter(|&x| {
            let p = px[(50 * w + x) as usize];
            p[0] > 200 && p[1] < 60
        })
        .count();
    assert!((10..=11).contains(&wide), "10.9 times: {wide}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&fit);
}

trait AbsDiff {
    fn abs_diff_f(self, other: f32) -> f32;
}

impl AbsDiff for f32 {
    fn abs_diff_f(self, other: f32) -> f32 {
        (self - other).abs()
    }
}

// —— Screen passes and the palette swap (v0.5 A5, ADR-112) ———————————————

/// A pixel-art canvas of 80 × 45 shown at 2 × on a 160 × 90 window: a ramp
/// from black to white on top; below it a grey patch, a dark square on
/// white, and a three-band sprite (red, green, and a cyan that no palette
/// has). Each effect is one more node over it.
struct Passes {
    dir: PathBuf,
}

const PAL_RED: [u8; 4] = [200, 40, 40, 255];
const PAL_GREEN: [u8; 4] = [40, 160, 60, 255];
const PAL_CYAN: [u8; 4] = [10, 200, 200, 255];

impl Passes {
    fn new() -> Self {
        let dir = temp("passes");
        write(
            &dir,
            "game.eproject",
            r#"(format: 1, name: "Passes", slug: "passes", window: (width: 160, height: 90, virtual_resolution: Some((80, 45)), sharp_pixels: true), main_scene: "scenes/base.escene")"#,
        );
        std::fs::create_dir_all(dir.join("art")).unwrap();
        // A ramp: grey 0 to 255 across, a colour wash under it.
        write_png(&dir.join("art/ramp.png"), 80, 20, |x, y| {
            let g = (x * 255 / 79) as u8;
            if y < 10 {
                [g, g, g, 255]
            } else {
                [g, (y * 25) as u8, 128, 255]
            }
        });
        // A palette: two colours wide, three rows (the sprite's, night, dawn).
        let rows = [
            [PAL_RED, PAL_GREEN],
            [[40, 60, 200, 255], [240, 220, 60, 255]],
            [[30, 30, 30, 255], [90, 90, 90, 255]],
        ];
        write_png(&dir.join("art/palette.png"), 2, 3, |x, y| {
            rows[y as usize][x as usize]
        });
        write_png(&dir.join("art/bands.png"), 16, 8, |x, _| match x {
            0..=4 => PAL_RED,
            5..=9 => PAL_GREEN,
            _ => PAL_CYAN,
        });
        // Colour tables of 16 × 16 squares: the same one, and red with blue
        // swapped. Red goes right inside a square, green down, blue along.
        let table = |swap: bool| {
            move |x: u32, y: u32| {
                let (r, g, b) = (x % 16 * 17, y * 17, x / 16 * 17);
                let (r, b) = if swap { (b, r) } else { (r, b) };
                [r as u8, g as u8, b as u8, 255]
            }
        };
        write_png(&dir.join("art/lut_same.png"), 256, 16, table(false));
        write_png(&dir.join("art/lut_swap.png"), 256, 16, table(true));
        let p = Self { dir };
        p.scene("base", "");
        p
    }

    fn scene(&self, name: &str, effect: &str) {
        let text = format!(
            r##"(
    format: 1,
    uid: "uid://passes_{name}",
    nodes: [
        (name: "World", class: "Node2D"),
        (name: "Ramp", class: "Sprite", parent: ".", properties: {{
            "texture": String("art/ramp.png"), "filter": String("Nearest"),
            "position": Vec2(40.0, 10.0),
        }}),
        (name: "Grey", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(15.0, 34.0), "size": Vec2(30.0, 20.0),
            "color": Color(0.5, 0.5, 0.5, 1.0),
        }}),
        (name: "White", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(50.0, 34.0), "size": Vec2(24.0, 20.0),
            "color": Color(1.0, 1.0, 1.0, 1.0),
        }}),
        (name: "Dark", class: "Shape2D", parent: ".", properties: {{
            "position": Vec2(50.0, 34.0), "size": Vec2(12.0, 12.0),
            "color": Color(0.1, 0.1, 0.1, 1.0),
        }}),
        (name: "Bands", class: "Sprite", parent: ".", properties: {{
            "texture": String("art/bands.png"), "filter": String("Nearest"),
            "position": Vec2(72.0, 34.0),
        }}),
        {effect}
    ],
)"##,
        );
        write(&self.dir, &format!("scenes/{name}.escene"), &text);
    }

    /// `effect`: the properties of a ScreenEffect over everything.
    fn shoot(&self, name: &str, material: &str, params: &str) -> Picture {
        let effect = if material.is_empty() {
            String::new()
        } else {
            format!(
                r#"(name: "Fx", class: "ScreenEffect", parent: ".", properties: {{
            "material": String("{material}"), "material_params": Map({{{params}}}),
        }}),"#
            )
        };
        self.scene(name, &effect);
        self.render(name)
    }

    /// The sprite with a palette swap on it, in place of an effect.
    fn shoot_palette(&self, name: &str, params: &str) -> Picture {
        let mut text = std::fs::read_to_string(self.dir.join("scenes/base.escene")).unwrap();
        text = text.replacen(
            r#""position": Vec2(72.0, 34.0),"#,
            &format!(
                r#""position": Vec2(72.0, 34.0), "material": String("palette_swap"), "material_params": Map({{{params}}}),"#
            ),
            1,
        );
        write(&self.dir, &format!("scenes/{name}.escene"), &text);
        self.render(name)
    }

    fn render(&self, name: &str) -> Picture {
        let shot = self.dir.join(format!("{name}.png"));
        let out = editor(&[
            "render",
            self.dir.to_str().unwrap(),
            &format!("scenes/{name}.escene"),
            "-o",
            shot.to_str().unwrap(),
        ]);
        assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
        // `EMBER_A5_PICTURES=<folder>` keeps each picture there to look at.
        if let Ok(keep) = std::env::var("EMBER_A5_PICTURES") {
            std::fs::create_dir_all(&keep).unwrap();
            std::fs::copy(&shot, Path::new(&keep).join(format!("{name}.png"))).unwrap();
        }
        let (w, h, pixels) = picture(&shot);
        assert_eq!((w, h), (160, 90));
        Picture(pixels)
    }
}

/// A 160 × 90 picture; canvas pixel `(x, y)` is the 2 × 2 block at
/// `(2x, 2y)`.
struct Picture(Vec<[u8; 4]>);

impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.0[(y * 2 * 160 + x * 2) as usize]
    }

    fn rgb(&self, x: u32, y: u32) -> [i32; 3] {
        let p = self.at(x, y);
        [i32::from(p[0]), i32::from(p[1]), i32::from(p[2])]
    }

    /// The most any channel of any pixel differs from `other`'s.
    fn most_different_from(&self, other: &Picture) -> i32 {
        self.0
            .iter()
            .zip(&other.0)
            .flat_map(|(a, b)| (0..3).map(move |c| (i32::from(a[c]) - i32::from(b[c])).abs()))
            .max()
            .unwrap()
    }
}

fn near(a: [i32; 3], b: [u8; 4], within: i32) -> bool {
    (0..3).all(|c| (a[c] - i32::from(b[c])).abs() <= within)
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn passes_change_nothing_until_a_scene_asks_for_one() {
    let p = Passes::new();
    let base = p.render("base");
    // A ScreenEffect with no material, and one that only tints by one.
    assert_eq!(p.shoot("none", "", "").most_different_from(&base), 0);
    let same = p.shoot("grade_default", "grade", "");
    assert!(same.most_different_from(&base) <= 1);
    // An identity colour table gives the same picture, to a rounding.
    let table = p.shoot(
        "grade_same",
        "grade",
        r#""lut": String("art/lut_same.png")"#,
    );
    assert!(
        table.most_different_from(&base) <= 3,
        "{}",
        table.most_different_from(&base)
    );
    // Grain with none of it, dither with 256 levels, edges that see nothing.
    for (name, material, params) in [
        ("grain0", "grain", r#""amount": Float(0.0)"#),
        (
            "dither256",
            "dither",
            r#""levels": Float(256.0), "strength": Float(0.0)"#,
        ),
        ("edges_off", "edges", r#""threshold": Float(2.0)"#),
    ] {
        let shot = p.shoot(name, material, params);
        assert!(
            shot.most_different_from(&base) <= 1,
            "{name}: {}",
            shot.most_different_from(&base)
        );
    }
    let _ = std::fs::remove_dir_all(&p.dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_colour_table_changes_colours_and_strength_blends() {
    let p = Passes::new();
    let base = p.render("base");
    let swapped = p.shoot("swap", "grade", r#""lut": String("art/lut_swap.png")"#);
    // Red and blue trade places: the red band is blue, the grey stays grey.
    let (red, blue) = (base.rgb(66, 34), swapped.rgb(66, 34));
    assert!(near(red, PAL_RED, 1));
    assert!(
        (blue[0] - i32::from(PAL_RED[2])).abs() <= 6
            && (blue[2] - i32::from(PAL_RED[0])).abs() <= 6,
        "the red band turned blue: {blue:?}"
    );
    assert!(near(swapped.rgb(15, 34), base.at(15, 34), 4), "grey stays");
    // Half strength lies between.
    let half = p.shoot(
        "swap_half",
        "grade",
        r#""lut": String("art/lut_swap.png"), "strength": Float(0.5)"#,
    );
    let mid = half.rgb(66, 34);
    assert!(
        mid[0] < red[0] - 20 && mid[0] > blue[0] + 20 && mid[2] > red[2] + 20,
        "{mid:?}"
    );
    // Saturation 0 is grey: every channel alike.
    let grey = p.shoot("desat", "grade", r#""saturation": Float(0.0)"#);
    let c = grey.rgb(66, 34);
    assert!(
        (c[0] - c[1]).abs() <= 2 && (c[1] - c[2]).abs() <= 2,
        "{c:?}"
    );
    // A tint multiplies: a half tint halves the white.
    let tint = p.shoot("tint", "grade", r#""tint": Color(0.5, 0.5, 0.5, 1.0)"#);
    assert!(
        near(tint.rgb(40, 40), [128, 128, 128, 255], 2),
        "{:?}",
        tint.rgb(40, 40)
    );
    let _ = std::fs::remove_dir_all(&p.dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn dither_cuts_to_levels_in_a_still_pattern() {
    let p = Passes::new();
    let shot = p.shoot("dither2", "dither", r#""levels": Float(2.0)"#);
    // Two levels: every colour channel is black or full.
    for y in 0..45 {
        for x in 0..80 {
            let c = shot.rgb(x, y);
            assert!(c.iter().all(|v| *v == 0 || *v == 255), "({x},{y}) {c:?}");
        }
    }
    // The ramp gets whiter to the right, by the share of lit dots.
    let lit = |from: u32, to: u32| {
        let n = (from..to)
            .flat_map(|x| (0..8).map(move |y| (x, y)))
            .filter(|(x, y)| shot.rgb(*x, *y)[0] == 255)
            .count();
        n as f32 / ((to - from) * 8) as f32
    };
    let (a, b, c) = (lit(0, 16), lit(32, 48), lit(64, 80));
    assert!(a < 0.3 && c > 0.7 && (0.3..0.7).contains(&b), "{a} {b} {c}");
    // Mid grey (the patch) is half lit, and the 4 × 4 pattern repeats.
    let patch = (4..28)
        .flat_map(|x| (26..42).map(move |y| (x, y)))
        .filter(|(x, y)| shot.rgb(*x, *y)[0] == 255)
        .count() as f32
        / (24.0 * 16.0);
    assert!((0.4..0.6).contains(&patch), "{patch}");
    for (x, y) in [(6, 28), (9, 30), (12, 33)] {
        assert_eq!(
            shot.rgb(x, y),
            shot.rgb(x + 4, y + 4),
            "repeats at ({x},{y})"
        );
    }
    // A bigger pattern, 8 across, repeats at 8 and not always at 4.
    let big = p.shoot(
        "dither8",
        "dither",
        r#""levels": Float(2.0), "matrix_size": Int(8)"#,
    );
    assert!((6..20).all(|x| big.rgb(x, 30) == big.rgb(x + 8, 30)));
    let _ = std::fs::remove_dir_all(&p.dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn grain_adds_noise_that_keeps_the_average() {
    let p = Passes::new();
    let base = p.render("base");
    let shot = p.shoot("grain", "grain", r#""amount": Float(0.2)"#);
    let values: Vec<f32> = (6..26)
        .flat_map(|x| (26..42).map(move |y| (x, y)))
        .map(|(x, y)| shot.rgb(x, y)[0] as f32)
        .collect();
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    let spread =
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt();
    assert!((mean - 128.0).abs() < 6.0, "the average stays: {mean}");
    assert!(spread > 15.0, "the grain shows: {spread}");
    assert!(
        near(base.rgb(10, 30), [128, 128, 128, 255], 1),
        "the base is flat"
    );
    // A coarser grain: neighbours in a 4 × 4 square are alike.
    let coarse = p.shoot(
        "grain4",
        "grain",
        r#""amount": Float(0.2), "size": Float(4.0)"#,
    );
    assert_eq!(coarse.rgb(8, 28), coarse.rgb(9, 29));
    assert_ne!(coarse.rgb(8, 28), coarse.rgb(12, 28));
    let _ = std::fs::remove_dir_all(&p.dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn edges_draw_a_line_on_the_lighter_side() {
    let p = Passes::new();
    let shot = p.shoot(
        "edges",
        "edges",
        r#""color": Color(1.0, 0.0, 0.0, 1.0), "threshold": Float(0.3)"#,
    );
    // The dark square is 44..56 × 28..40 on white: the line is the white
    // pixel just outside, one pixel wide, and the square itself is as it was.
    assert!(
        near(shot.rgb(43, 34), [255, 0, 0, 255], 2),
        "{:?}",
        shot.rgb(43, 34)
    );
    assert!(near(shot.rgb(50, 27), [255, 0, 0, 255], 2));
    assert!(near(shot.rgb(50, 34), [26, 26, 26, 255], 2), "inside stays");
    assert!(
        near(shot.rgb(41, 34), [255, 255, 255, 255], 2),
        "one pixel only"
    );
    // The ramp is smooth: no line along it.
    assert!(shot.rgb(30, 3)[1] > 60);
    let wide = p.shoot(
        "edges2",
        "edges",
        r#""color": Color(1.0, 0.0, 0.0, 1.0), "threshold": Float(0.3), "width": Float(2.0)"#,
    );
    assert!(
        near(wide.rgb(42, 34), [255, 0, 0, 255], 2),
        "two pixels wide"
    );
    let _ = std::fs::remove_dir_all(&p.dir);
}

#[test]
#[ignore = "needs a graphics adapter: run with -- --ignored"]
fn a_palette_swap_changes_the_sprites_palette_row_by_row() {
    let p = Passes::new();
    let base = p.render("base");
    // Variant 0 is the sprite as drawn; 1 and 2 are the rows below.
    let zero = p.shoot_palette(
        "pal0",
        r#""palette": String("art/palette.png"), "variant": Float(0.0)"#,
    );
    assert_eq!(zero.most_different_from(&base), 0);
    let one = p.shoot_palette(
        "pal1",
        r#""palette": String("art/palette.png"), "variant": Float(1.0)"#,
    );
    assert!(
        near(one.rgb(66, 34), [40, 60, 200, 255], 1),
        "{:?}",
        one.rgb(66, 34)
    );
    assert!(near(one.rgb(72, 34), [240, 220, 60, 255], 1));
    assert!(
        near(one.rgb(78, 34), PAL_CYAN, 1),
        "a colour not in it stays"
    );
    // Between two rows it blends them; the rest of the picture is the same.
    let half = p.shoot_palette(
        "pal15",
        r#""palette": String("art/palette.png"), "variant": Float(1.5)"#,
    );
    assert!(
        near(half.rgb(66, 34), [35, 45, 115, 255], 2),
        "{:?}",
        half.rgb(66, 34)
    );
    assert!(near(half.rgb(15, 34), base.at(15, 34), 0));
    // No palette: no change.
    let none = p.shoot_palette("pal_none", r#""variant": Float(1.0)"#);
    assert_eq!(none.most_different_from(&base), 0);
    let _ = std::fs::remove_dir_all(&p.dir);
}

/// Two holds on one control: it stays down until the longer one ends.
#[test]
fn the_longer_of_two_holds_wins() {
    let script = InputScript::parse("1 hold jump 4\n2 hold jump 1\n6 hold jump 1").unwrap();
    let mut hands = Hands::new(&script, Some(&map())).unwrap();
    let down: Vec<bool> = (1..=7)
        .map(|f| !hands.input(f).keys_down.is_empty())
        .collect();
    assert_eq!(down, [true, true, true, true, false, true, false]);
}
