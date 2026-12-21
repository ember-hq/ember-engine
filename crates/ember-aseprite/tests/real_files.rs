//! Files made by the real Aseprite program (1.2.25), from the
//! `aseprite-test-data` crate (see `tests/data/aseprite-test-data/NOTICE.md`).
//! Each comes with the sheet the program itself exported; our frames must
//! match its pixels, and our tags, slices and layers its description.

use ember_aseprite::{AseFile, ColorDepth, Direction};
use std::path::PathBuf;

fn data(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/aseprite-test-data")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The program's own export of `name`: `(width, height, RGBA)`.
fn exported(name: &str) -> (u32, u32, Vec<u8>) {
    let bytes = data(&format!("{name}.png"));
    let mut decoder = png::Decoder::new(bytes.as_slice());
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        other => panic!("{other:?}"),
    };
    (info.width, info.height, rgba)
}

/// Our sheet equals the exported one, pixel by pixel.
#[track_caller]
fn same_pixels(name: &str) -> AseFile {
    let file = AseFile::parse(&data(name)).unwrap();
    let sheet = file.sheet();
    let (w, h, rgba) = exported(name);
    assert_eq!((sheet.width, sheet.height), (w, h), "{name}: sheet size");
    for (i, (ours, theirs)) in sheet.rgba.chunks(4).zip(rgba.chunks(4)).enumerate() {
        // A clear pixel is clear whatever its colour.
        if ours[3] == 0 && theirs[3] == 0 {
            continue;
        }
        assert_eq!(
            ours,
            theirs,
            "{name}: pixel ({}, {}) of the sheet",
            i as u32 % w,
            i as u32 / w
        );
    }
    file
}

#[test]
fn a_green_rgba_pixel() {
    let file = same_pixels("basic-rgba-1x1-green-srgb.aseprite");
    assert_eq!((file.width, file.height, file.frames.len()), (1, 1, 1));
    assert_eq!(file.color_depth, ColorDepth::Rgba);
}

#[test]
fn a_white_grayscale_pixel() {
    let file = same_pixels("basic-grey-1x1-white.aseprite");
    assert_eq!(file.color_depth, ColorDepth::Grayscale);
    assert_eq!(file.frames[0].rgba, [255, 255, 255, 255]);
}

#[test]
fn a_clear_indexed_pixel() {
    let file = same_pixels("basic-indexed-1x1-transparent.aseprite");
    assert_eq!(file.color_depth, ColorDepth::Indexed);
    assert_eq!(file.frames[0].rgba[3], 0);
}

/// The big one: nine frames of 100 to 900 ms, 25 layers in two groups with
/// 19 blend modes and opacity, linked cels, tags, three slices and user
/// data. Our drawing equals the program's, frame by frame.
#[test]
fn the_complex_file_matches_what_aseprite_drew() {
    let file = same_pixels("complex.aseprite");
    assert_eq!((file.width, file.height), (8, 8));
    assert_eq!(file.color_depth, ColorDepth::Indexed);
    // Not a blank test: the picture changes from frame to frame (28 and
    // 32 opaque pixels in turn) and a hidden layer is among the layers.
    let opaque = |f: usize| file.frames[f].rgba.chunks(4).filter(|p| p[3] > 0).count();
    assert_eq!([opaque(0), opaque(1), opaque(2)], [28, 32, 28]);
    assert_ne!(file.frames[0].rgba, file.frames[1].rgba);
    let hidden = file.layers.iter().position(|l| l.name == "Layer Invisible");
    assert!(hidden.is_some_and(|i| !file.layer_visible(i)));
    let times: Vec<u16> = file.frames.iter().map(|f| f.duration_ms).collect();
    assert_eq!(times, [100, 200, 300, 400, 500, 600, 700, 800, 900]);
}

#[test]
fn the_complex_files_tags_become_the_clips_it_lists() {
    let file = AseFile::parse(&data("complex.aseprite")).unwrap();
    let tags: Vec<(&str, u16, u16, Direction)> = file
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.from, t.to, t.direction))
        .collect();
    assert_eq!(
        tags,
        [
            ("start", 0, 2, Direction::Forward),
            ("forward", 0, 1, Direction::Forward),
            ("ping-pong", 2, 3, Direction::PingPong),
            ("reverse", 4, 5, Direction::Reverse),
            ("end", 6, 8, Direction::Forward),
            ("red", 6, 7, Direction::Forward),
        ]
    );
    let clips = file.clips();
    let by = |n: &str| clips.iter().find(|c| c.name == n).unwrap();
    assert_eq!(by("start").durations_ms, [100, 200, 300]);
    assert_eq!(
        by("ping-pong").frames,
        [2, 3],
        "two frames: nothing to repeat"
    );
    assert_eq!(by("reverse").frames, [5, 4]);
    assert_eq!(by("reverse").durations_ms, [600, 500]);
    assert_eq!(by("end").total_ms(), 700 + 800 + 900);
}

#[test]
fn the_complex_files_slices_layers_and_user_data() {
    let file = AseFile::parse(&data("complex.aseprite")).unwrap();
    let pivot = file.slice("Top Right Pivot").unwrap().key_at(0).unwrap();
    assert_eq!((pivot.x, pivot.y, pivot.w, pivot.h), (5, 1, 2, 2));
    assert_eq!(pivot.pivot, Some((6, 2)));
    let nine = file.slice("9 Slice").unwrap().key_at(0).unwrap();
    assert_eq!((nine.x, nine.y, nine.w, nine.h), (1, 1, 6, 6));
    assert_eq!(nine.center, Some((2, 2, 2, 2)));
    let m = nine.nine_patch().unwrap();
    assert_eq!((m.left, m.top, m.right, m.bottom), (2, 2, 2, 2));
    let tl = file.slice("Top Left").unwrap();
    assert_eq!(tl.user_data.as_deref(), Some("Top Left User Data"));
    assert_eq!(file.slices.len(), 3);

    let names: Vec<&str> = file.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names.len(), 25 + 1, "25 layers and the group");
    assert!(names.contains(&"Layer Soft Light") && names.contains(&"Layer Even Cels"));
    let user = file
        .layers
        .iter()
        .find(|l| l.name == "Layer User Data")
        .unwrap();
    assert_eq!(user.user_data.as_deref(), Some("Orange Layer"));
    let half = file
        .layers
        .iter()
        .find(|l| l.name == "Layer Opacity 127")
        .unwrap();
    assert_eq!(half.opacity, 127);
}
