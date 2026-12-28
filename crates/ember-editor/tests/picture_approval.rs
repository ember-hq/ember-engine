//! Q6: approved pictures of every demo and kit game.
//!
//! Each case draws a game with `ember-editor play` (the same headless
//! path as `ember render`: fixed frame count, seed 1, one physics step
//! per frame, so no time or random) and compares the picture with the
//! approved one in `tests/approved/`. A difference fails the test and
//! writes three files to `target/picture-diffs/` (or `$EMBER_PICTURE_OUT`):
//! `<name>.actual.png`, `<name>.expected.png` and `<name>.diff.png`
//! (differing pixels red on a dimmed copy of the expected picture).
//!
//! The runs open a hidden window, so they need a display: they are
//! `#[ignore]`d like the other picture runs, and run with
//! `make pictures` (on Linux with no display, under `xvfb-run`).
//!
//! * `make pictures-approve` (`EMBER_PICTURE_APPROVE=1`) writes the
//!   approved pictures again after an intended change.
//! * `EMBER_PICTURE_STRICT=1` asks for an exact match (no tolerance).
//! * `EMBER_PICTURE_ONLY=a,b` draws only the cases named.
//! * `EMBER_BACKEND=wgpu` draws with the wgpu backend, the cases it
//!   draws so far ([`WGPU_DRAWS`]).
//!
//! See `docs/guides/picture-tests.md`.

use std::path::{Path, PathBuf};

/// A pixel differs when one of its channels is off by more than this
/// (0 to 255). Tolerance, because the approved pictures come from macOS
/// (Apple's OpenGL) and CI also draws on Linux (Mesa software GL), which
/// may round blending and sampling a step differently.
const CHANNEL_THRESHOLD: u8 = 8;

/// The picture fails when more than this share of its pixels differ
/// (here 0.1%, 57 of 57 600). Small on purpose: recolouring the
/// platformer's whole player is only 192 pixels (0.33%), and must fail.
/// On Linux CI the demo's title differs by 28 pixels (0.05%): edge pixels
/// of lit shapes. This leaves it room.
const MAX_DIFFERING: f64 = 0.001;

/// For the web check's picture: 0.5% (288 pixels). Its corridor is drawn
/// with slanted polygons, and Linux's software GL (Mesa) and Apple's GL
/// decide differently which pixels on the slanted edges belong to a
/// polygon. The first Linux CI run showed 155 pixels (0.27%), all on the
/// two slanted wall edges, none inside a surface. Not time or random:
/// the same machine draws it the same every run.
const WEBCHECK_MAX_DIFFERING: f64 = 0.005;

/// For the winter check's night picture: 1.2% (691 pixels). Its camera
/// pulls back to frame the tall pine, so the pines' pixel art is drawn
/// smaller than it is, with the nearest texel: which texels are left out
/// is the GL's to decide, and Mesa's software GL and Apple's choose
/// differently. Linux CI shows 509 pixels (0.88%), all on the pines,
/// none on the sky, the ground or the lantern's light. The two pictures
/// of the same game at the camera's own zoom match to the pixel.
const WINTER_NIGHT_MAX_DIFFERING: f64 = 0.012;

/// For the safe area check: 0.3% (172 pixels). Its labels are laid out
/// at half pixels (centred text), and the two GLs give the column on
/// the edge of a glyph to one side or the other. Linux CI shows 103
/// pixels (0.18%), on four glyphs, none on the shapes or the controls.
const SAFECHECK_MAX_DIFFERING: f64 = 0.003;

/// The carve check's clicks (pixels of the 320 × 180 picture): eight axe
/// strokes at the trunk's foot, four from each side, then a saw cut.
const CARVECHECK_HANDS: &str = "\
5 click 40 128
8 click 40 128
11 click 40 128
14 click 40 128
17 click 100 128
20 click 100 128
23 click 100 128
26 click 100 128
32 click 200 137
";

/// The fell check's clicks (wave 3): three axe strokes from the right
/// (the notch), three from the left (the back cut, the last one refused),
/// then, once the tree lies, a saw cut across its trunk.
const FELLCHECK_HANDS: &str = "\
5 click 100 130
8 click 100 130
11 click 100 130
14 click 30 130
17 click 30 130
20 click 30 130
200 click 110 145
";

/// Where one case's pictures come from.
struct Case {
    /// The picture's file name (without `.png`) in `tests/approved/`.
    name: &'static str,
    /// The game folder, from the workspace root.
    game: &'static str,
    /// The frame the picture is taken at.
    frame: u32,
    /// The player's hands (an input file's text), if any.
    hands: Option<&'static str>,
    /// A share of differing pixels allowed for this picture, instead of
    /// [`MAX_DIFFERING`] (say why where it is set).
    max_differing: Option<f64>,
}

/// Every demo and kit game in the repository, one to three frames each.
const CASES: &[Case] = &[
    // The player's demo game: the title, then walking right.
    Case {
        name: "demo-title",
        game: "crates/ember-player/demo",
        frame: 90,
        hands: None,
        max_differing: None,
    },
    Case {
        name: "demo-walk",
        game: "crates/ember-player/demo",
        frame: 90,
        hands: Some("5 hold right 70\n"),
        max_differing: None,
    },
    // The lit check: a stone with a normal map, one without (A2).
    Case {
        name: "litcheck-relief",
        game: "crates/ember-player/litcheck",
        frame: 30,
        hands: None,
        max_differing: None,
    },
    // The web check: the v0.4 looks a browser must draw.
    Case {
        name: "webcheck-looks",
        game: "crates/ember-player/webcheck",
        frame: 90,
        hands: None,
        max_differing: Some(WEBCHECK_MAX_DIFFERING),
    },
    // The parallax check (A6): layers at their speeds, two of them fogged,
    // after the camera drove 80 pixels right.
    Case {
        name: "parallaxcheck-drive",
        game: "crates/ember-player/parallaxcheck",
        frame: 120,
        hands: None,
        max_differing: None,
    },
    // The procgen check (G1): the forest of the default seed, then a new
    // world (N) walked 40 frames to the right.
    Case {
        name: "procgencheck-forest",
        game: "crates/ember-player/procgencheck",
        frame: 10,
        hands: None,
        max_differing: None,
    },
    Case {
        name: "procgencheck-new-world",
        game: "crates/ember-player/procgencheck",
        frame: 60,
        hands: Some("5 tap new_world\n20 hold right 40\n"),
        max_differing: None,
    },
    // The chunk check (T1): an endless strip made by a Luau rule as the
    // walker goes right, with the pit and ledge its demo digs and builds.
    Case {
        name: "chunkcheck-walk",
        game: "crates/ember-player/chunkcheck",
        frame: 120,
        hands: None,
        max_differing: None,
    },
    // The physics check (v0.5 P1): the felled tree halfway down on its
    // hinge, the logs in their crib, the crate on the tipped seesaw.
    Case {
        name: "physicscheck-fall",
        game: "crates/ember-player/physicscheck",
        frame: 120,
        hands: None,
        max_differing: None,
    },
    // The carve check (C1): a notch chopped into the trunk from both
    // sides, the lower log sawn in two, the upper one notched from its
    // carved_mask.
    Case {
        name: "carvecheck-chop-saw",
        game: "crates/ember-player/carvecheck",
        frame: 60,
        hands: Some(CARVECHECK_HANDS),
        max_differing: None,
    },
    // The fell check (wave 3): the tree felled on the procgen ground,
    // lying past its stump, sawn into two rigid logs.
    Case {
        name: "fellcheck-felled",
        game: "crates/ember-player/fellcheck",
        frame: 240,
        hands: Some(FELLCHECK_HANDS),
        max_differing: None,
    },
    // The snow check (W2): the walker's packed footprints in the snow
    // layer, the demo's trench and soil pit, a pit whose snow fell in,
    // and a mound.
    Case {
        name: "snowcheck-walk",
        game: "crates/ember-player/snowcheck",
        frame: 150,
        hands: None,
        max_differing: None,
    },
    // The safe area check (H2): a phone held sideways, pretended, its
    // notch, corners and home bar over the sky, the HUD clear of them.
    Case {
        name: "safecheck-phone",
        game: "crates/ember-player/safecheck",
        frame: 10,
        hands: None,
        max_differing: Some(SAFECHECK_MAX_DIFFERING),
    },
    // The pixel font check (E1): a BMFont pixel font in Label2D, NinePatch
    // boxes stretched and tiled, a HUD Panel and Button drawn from 9-slice
    // skins in the pixel font, in a sharp canvas.
    Case {
        name: "fontcheck-pixel-ui",
        game: "crates/ember-player/fontcheck",
        frame: 10,
        hands: None,
        max_differing: None,
    },
    // The winter check (W1): light snow, swaying pines, footprints; a
    // blizzard with its whiteout and frost; a clear night with stars, a
    // lantern and the camera pulled back to frame the tall pine.
    Case {
        name: "wintercheck-snow",
        game: "crates/ember-player/wintercheck",
        frame: 110,
        hands: Some("5 hold right 100\n"),
        max_differing: None,
    },
    Case {
        name: "wintercheck-blizzard",
        game: "crates/ember-player/wintercheck",
        frame: 150,
        hands: Some("5 tap weather\n10 tap frost\n30 hold right 80\n"),
        max_differing: None,
    },
    Case {
        name: "wintercheck-night",
        game: "crates/ember-player/wintercheck",
        frame: 150,
        hands: Some("5 tap weather\n8 tap weather\n12 hold left 40\n70 tap frame\n"),
        max_differing: Some(WINTER_NIGHT_MAX_DIFFERING),
    },
    // The New Game templates.
    Case {
        name: "platformer-start",
        game: "crates/ember-editor/templates/platformer",
        frame: 20,
        hands: None,
        max_differing: None,
    },
    Case {
        name: "platformer-run-jump",
        game: "crates/ember-editor/templates/platformer",
        frame: 100,
        hands: Some("10 hold right 60\n40 tap jump\n"),
        max_differing: None,
    },
    Case {
        name: "empty-start",
        game: "crates/ember-editor/templates/empty",
        frame: 1,
        hands: None,
        max_differing: None,
    },
];

const SIZE: &str = "320x180";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn approved_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/approved")
}

/// The backend the pictures are drawn with (ADR-135): the
/// `EMBER_BACKEND` variable, which the `ember-editor play` this test
/// runs reads too. `None` for the default one, macroquad.
fn other_backend() -> Option<String> {
    std::env::var("EMBER_BACKEND")
        .ok()
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty() && b != "macroquad")
}

/// Where `name`'s approved picture is read from, and where an approval
/// writes it. Another backend has a folder of its own,
/// `tests/approved/<backend>/`, for the pictures it must draw
/// differently; where it has none, the shared picture is the one to
/// match.
fn approved_paths(name: &str) -> (PathBuf, PathBuf) {
    let shared = approved_dir().join(format!("{name}.png"));
    match other_backend() {
        None => (shared.clone(), shared),
        Some(backend) => {
            let own = approved_dir().join(backend).join(format!("{name}.png"));
            let read = if own.exists() { own.clone() } else { shared };
            (read, own)
        }
    }
}

/// The pictures the wgpu backend draws so far (ADR-139 to ADR-141):
/// the games that need sprites, shapes, text, clipping, transforms,
/// the blend modes, the sharp canvas, layers, screen effects, shaders,
/// lights and shadows. On macOS twelve of them match the OpenGL
/// backend's approved pictures to the pixel; `physicscheck-fall` (12
/// pixels) and `safecheck-phone` (98) differ on edges that lie on a
/// pixel's very centre, which the two graphics APIs give to opposite
/// sides, and `wintercheck-blizzard` on two pixels (the slanted edge
/// of a snow streak, and one rounding step). `snowcheck-walk`, whose
/// snow sits on those centres all along (106 pixels), has an approved
/// picture of its own in `tests/approved/wgpu/`.
///
/// The two with lights differ on such centres too. `webcheck-looks`
/// (107 pixels): its box's top and bottom lie on the centres of the
/// light map's pixels, which are two of the picture's, so its shadow
/// starts a row of the map apart; with the box a quarter unit lower the
/// two backends differ by 4 pixels, one step each. `wintercheck-night`
/// (264 pixels past the threshold): its camera shows the world at half
/// size, so every star and every edge of the sky's bands is on a
/// centre (66 pixels of stars, and three rows a few steps off), and
/// the pines and the walker are drawn smaller than they are (198
/// pixels: which texels are left out, as between the two GLs). At the
/// camera's own zoom the same night, with its lantern, is the same to
/// the pixel.
///
/// Not here yet: the two games lit by normal maps (`litcheck-relief`,
/// `carvecheck-chop-saw`: the last part of stage 3). A name joins this
/// list when its game draws right.
const WGPU_DRAWS: &[&str] = &[
    "demo-title",
    "demo-walk",
    "webcheck-looks",
    "parallaxcheck-drive",
    "procgencheck-forest",
    "procgencheck-new-world",
    "chunkcheck-walk",
    "physicscheck-fall",
    "fellcheck-felled",
    "snowcheck-walk",
    "safecheck-phone",
    "fontcheck-pixel-ui",
    "wintercheck-snow",
    "wintercheck-blizzard",
    "wintercheck-night",
    "platformer-start",
    "platformer-run-jump",
    "empty-start",
];

/// Whether `name` is drawn in this run: every case, unless the backend
/// has a list of its own, or `EMBER_PICTURE_ONLY` names the cases
/// (`a,b,c`), which wins over the list.
fn in_this_run(name: &str) -> bool {
    if let Ok(only) = std::env::var("EMBER_PICTURE_ONLY")
        && !only.trim().is_empty()
    {
        return only.split(',').any(|n| n.trim() == name);
    }
    match other_backend().as_deref() {
        Some("wgpu") => WGPU_DRAWS.contains(&name),
        _ => true,
    }
}

fn out_dir() -> PathBuf {
    match std::env::var_os("EMBER_PICTURE_OUT") {
        Some(dir) => PathBuf::from(dir),
        None => root().join("target/picture-diffs"),
    }
}

fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

struct Picture {
    w: u32,
    h: u32,
    px: Vec<[u8; 4]>,
}

fn read(path: &Path) -> Picture {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(
        info.color_type,
        png::ColorType::Rgba,
        "{} is not RGBA",
        path.display()
    );
    let px = buf[..info.buffer_size()]
        .chunks(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    Picture {
        w: info.width,
        h: info.height,
        px,
    }
}

fn write(path: &Path, p: &Picture) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), p.w, p.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Best);
    let mut w = enc.write_header().unwrap();
    let bytes: Vec<u8> = p.px.iter().flatten().copied().collect();
    w.write_image_data(&bytes).unwrap();
}

/// Draws one case with the editor's headless `play` and returns the picture.
fn draw(case: &Case) -> Picture {
    let tmp = std::env::temp_dir().join(format!(
        "ember-picture-approval-{}-{}",
        std::process::id(),
        case.name
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let frame = case.frame.to_string();
    let mut args = vec![
        "play".to_string(),
        root().join(case.game).display().to_string(),
        "--snap".into(),
        frame.clone(),
        "--size".into(),
        SIZE.into(),
        "--seed".into(),
        "1".into(),
        "-o".into(),
        tmp.join("out").display().to_string(),
    ];
    if let Some(hands) = case.hands {
        let file = tmp.join("hands.txt");
        std::fs::write(&file, hands).unwrap();
        args.push("--input".into());
        args.push(file.display().to_string());
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ember-editor"))
        .args(&args)
        .output()
        .expect("ember-editor runs");
    assert!(
        out.status.success(),
        "{}: play failed\n{}\n{}",
        case.name,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let shot = std::fs::read_dir(tmp.join("out"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "png"))
        .unwrap_or_else(|| panic!("{}: play made no picture", case.name));
    let picture = read(&shot);
    let _ = std::fs::remove_dir_all(&tmp);
    picture
}

/// Where two pictures of one size differ, as text: the box round the
/// differing pixels, the largest difference of a channel, and a map of
/// the picture in cells of [`MAP_CELL`] pixels (`.` none, `1` to `9`
/// that many differing pixels, `#` ten or more).
fn where_they_differ(actual: &Picture, expected: &Picture, threshold: u8) -> String {
    let (w, h) = (actual.w as usize, actual.h as usize);
    let (cols, rows) = (w.div_ceil(MAP_CELL), h.div_ceil(MAP_CELL));
    let mut cells = vec![0u32; cols * rows];
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let mut largest = 0u8;
    for (i, (a, e)) in actual.px.iter().zip(&expected.px).enumerate() {
        let off = a
            .iter()
            .zip(e)
            .map(|(a, e)| a.abs_diff(*e))
            .max()
            .unwrap_or(0);
        if off <= threshold {
            continue;
        }
        let (x, y) = (i % w, i / w);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        largest = largest.max(off);
        cells[(y / MAP_CELL) * cols + x / MAP_CELL] += 1;
    }
    if largest == 0 {
        return "  no pixel differs".into();
    }
    let mut text = format!(
        "  from ({x0}, {y0}) to ({x1}, {y1}) of {w}x{h}, largest difference of a channel {largest} \
         of 255; a cell is {MAP_CELL}x{MAP_CELL} pixels:"
    );
    for row in cells.chunks(cols) {
        text.push_str("\n  ");
        text.extend(row.iter().map(|&n| match n {
            0 => '.',
            1..=9 => char::from(b'0' + n as u8),
            _ => '#',
        }));
    }
    text
}

/// The side of a cell of [`where_they_differ`]'s map, in pixels.
const MAP_CELL: usize = 5;

/// How many pixels differ by more than `threshold` in some channel, and
/// the diff picture (red where they differ, the expected one dimmed).
fn compare(actual: &Picture, expected: &Picture, threshold: u8) -> (usize, Picture) {
    let mut count = 0;
    let px = actual
        .px
        .iter()
        .zip(&expected.px)
        .map(|(a, e)| {
            let off = a.iter().zip(e).any(|(a, e)| a.abs_diff(*e) > threshold);
            if off {
                count += 1;
                [255, 0, 0, 255]
            } else {
                [e[0] / 3, e[1] / 3, e[2] / 3, 255]
            }
        })
        .collect();
    (
        count,
        Picture {
            w: actual.w,
            h: actual.h,
            px,
        },
    )
}

#[test]
#[ignore = "opens a hidden window: run with `make pictures` where there is a display"]
fn every_demo_and_kit_game_draws_as_approved() {
    let approve = flag("EMBER_PICTURE_APPROVE");
    let strict = flag("EMBER_PICTURE_STRICT");
    let (threshold, max) = if strict {
        (0, 0.0)
    } else {
        (CHANNEL_THRESHOLD, MAX_DIFFERING)
    };
    let default_max = max;
    let mut failures = Vec::new();

    for case in CASES {
        if !in_this_run(case.name) {
            println!("{}: not in this run", case.name);
            continue;
        }
        let max = if strict {
            max
        } else {
            case.max_differing.unwrap_or(default_max)
        };
        let actual = draw(case);
        let (path, approve_to) = approved_paths(case.name);
        if approve {
            write(&approve_to, &actual);
            println!("approved {}", approve_to.display());
            continue;
        }
        if !path.exists() {
            let out = out_dir().join(format!("{}.actual.png", case.name));
            write(&out, &actual);
            failures.push(format!(
                "{}: no approved picture (run `make pictures-approve`); actual: {}",
                case.name,
                out.display()
            ));
            continue;
        }
        let expected = read(&path);
        if (expected.w, expected.h) != (actual.w, actual.h) {
            let out = out_dir().join(format!("{}.actual.png", case.name));
            write(&out, &actual);
            failures.push(format!(
                "{}: size {}x{}, approved {}x{}; actual: {}",
                case.name,
                actual.w,
                actual.h,
                expected.w,
                expected.h,
                out.display()
            ));
            continue;
        }
        let (count, diff) = compare(&actual, &expected, threshold);
        let share = count as f64 / actual.px.len() as f64;
        let wrong = share > max || (strict && count > 0);
        println!(
            "{}: {count} pixels differ ({:.3}%)",
            case.name,
            share * 100.0
        );
        if wrong {
            // Where and by how much, in the log: a CI run can be read
            // without its pictures.
            println!("{}", where_they_differ(&actual, &expected, threshold));
            let dir = out_dir();
            write(&dir.join(format!("{}.actual.png", case.name)), &actual);
            write(&dir.join(format!("{}.expected.png", case.name)), &expected);
            write(&dir.join(format!("{}.diff.png", case.name)), &diff);
            failures.push(format!(
                "{}: {count} pixels differ ({:.3}%, allowed {:.2}%); see {}/{}.{{actual,expected,diff}}.png",
                case.name,
                share * 100.0,
                max * 100.0,
                dir.display(),
                case.name
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "pictures differ from the approved ones (intended? `make pictures-approve`):\n{}",
        failures.join("\n")
    );
}

/// Every approved picture belongs to a case: a case removed from the list
/// does not leave its file behind.
#[test]
fn approved_folder_holds_only_cases() {
    let names: Vec<String> = CASES.iter().map(|c| format!("{}.png", c.name)).collect();
    let Ok(dir) = std::fs::read_dir(approved_dir()) else {
        return;
    };
    // The shared pictures, and each backend's own folder of them.
    let mut files = Vec::new();
    for entry in dir {
        let entry = entry.unwrap();
        if entry.path().is_dir() {
            for own in std::fs::read_dir(entry.path()).unwrap() {
                files.push(own.unwrap().file_name());
            }
        } else {
            files.push(entry.file_name());
        }
    }
    for file in files {
        let file = file.to_string_lossy().into_owned();
        if file.ends_with(".png") {
            assert!(
                names.contains(&file),
                "{file} has no case in picture_approval.rs"
            );
        }
    }
    for case in CASES {
        assert!(
            root().join(case.game).join("game.eproject").exists(),
            "{}: no game at {}",
            case.name,
            case.game
        );
    }
}
