//! The reader against files made by the builder, which the tests fully
//! control: layers and blending, the colour depths, linked cels, tags,
//! slices, and files that are broken.

use ember_aseprite::builder::AseBuilder;
use ember_aseprite::{AseError, AseFile, BlendMode, ColorDepth, Direction, NinePatch, SliceKey};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

fn px(file: &AseFile, frame: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * file.width as usize + x) * 4;
    let p = &file.frames[frame].rgba[i..i + 4];
    [p[0], p[1], p[2], p[3]]
}

fn flat(c: [u8; 4], n: usize) -> Vec<u8> {
    c.iter().copied().cycle().take(n * 4).collect()
}

#[test]
fn rgba_layers_stack_bottom_to_top_and_cels_are_placed() {
    let mut b = AseBuilder::rgba(3, 2);
    let bottom = b.layer("bottom");
    let top = b.layer("top");
    let f = b.frame(80);
    b.cel(f, bottom, 0, 0, 3, 2, &flat(RED, 6));
    // A 1 × 1 blue pixel at (1, 1) on top; raw, not packed.
    b.cel_raw_at(
        ember_aseprite::builder::CelAt {
            frame: f,
            layer: top,
            x: 1,
            y: 1,
            w: 1,
            h: 1,
        },
        &BLUE,
    );
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!((file.width, file.height), (3, 2));
    assert_eq!(file.color_depth, ColorDepth::Rgba);
    assert_eq!(file.frames.len(), 1);
    assert_eq!(file.frames[0].duration_ms, 80);
    assert_eq!(file.layers.len(), 2);
    assert_eq!(file.layers[1].name, "top");
    assert_eq!(px(&file, 0, 0, 0), RED);
    assert_eq!(px(&file, 0, 1, 1), BLUE);
    assert_eq!(px(&file, 0, 2, 1), RED);
}

#[test]
fn a_hidden_layer_stays_hidden_and_so_do_the_layers_in_a_hidden_group() {
    let mut b = AseBuilder::rgba(1, 1);
    let base = b.layer("base");
    let ghost = b.layer("ghost");
    let group = b.group("group");
    let inside = b.layer_in_group("inside", group);
    let open_group = b.group("open");
    let shown = b.layer_in_group("shown", open_group);
    b.hide(ghost);
    b.hide(group);
    let f = b.frame(100);
    b.cel(f, base, 0, 0, 1, 1, &RED);
    b.cel(f, ghost, 0, 0, 1, 1, &GREEN);
    b.cel(f, inside, 0, 0, 1, 1, &GREEN);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), RED, "hidden layers draw nothing");
    assert!(file.layer_visible(base as usize));
    assert!(!file.layer_visible(ghost as usize));
    assert!(!file.layer_visible(inside as usize), "its group is hidden");
    assert!(file.layer_visible(shown as usize));

    // The same layer shown draws.
    let mut b = AseBuilder::rgba(1, 1);
    let base = b.layer("base");
    let top = b.layer("top");
    let f = b.frame(100);
    b.cel(f, base, 0, 0, 1, 1, &RED);
    b.cel(f, top, 0, 0, 1, 1, &GREEN);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), GREEN);
}

#[test]
fn opacity_of_cel_layer_and_group_multiply() {
    let mut b = AseBuilder::rgba(1, 1);
    let base = b.layer("base");
    let top = b.layer("top");
    b.opacity(top, 128);
    let f = b.frame(100);
    b.cel(f, base, 0, 0, 1, 1, &[0, 0, 0, 255]);
    b.cel(f, top, 0, 0, 1, 1, &[255, 255, 255, 255]);
    let file = AseFile::parse(&b.build()).unwrap();
    // White at 128/255 over opaque black.
    assert_eq!(px(&file, 0, 0, 0), [128, 128, 128, 255]);

    let mut b = AseBuilder::rgba(1, 1);
    let base = b.layer("base");
    let top = b.layer("top");
    let f = b.frame(100);
    b.cel(f, base, 0, 0, 1, 1, &[0, 0, 0, 255]);
    b.cel(f, top, 0, 0, 1, 1, &[255, 255, 255, 255]);
    b.last_cel_opacity(f, 0);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(
        px(&file, 0, 0, 0),
        [0, 0, 0, 255],
        "a cel at opacity 0 is not seen"
    );

    let mut b = AseBuilder::rgba(1, 1);
    let group = b.group("g");
    let inner = b.layer_in_group("inner", group);
    b.opacity(group, 128);
    let f = b.frame(100);
    b.cel(f, inner, 0, 0, 1, 1, &[10, 20, 30, 255]);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), [10, 20, 30, 128]);
}

#[test]
fn blend_modes_lay_colours_as_aseprite_does() {
    let blend = |mode: BlendMode, below: [u8; 4], above: [u8; 4]| -> [u8; 4] {
        let mut b = AseBuilder::rgba(1, 1);
        let a = b.layer("a");
        let t = b.layer("t");
        b.blend(t, mode);
        let f = b.frame(100);
        b.cel(f, a, 0, 0, 1, 1, &below);
        b.cel(f, t, 0, 0, 1, 1, &above);
        let file = AseFile::parse(&b.build()).unwrap();
        px(&file, 0, 0, 0)
    };
    let grey = [128, 128, 128, 255];
    assert_eq!(
        blend(BlendMode::Multiply, grey, [255, 0, 0, 255]),
        [128, 0, 0, 255]
    );
    assert_eq!(
        blend(BlendMode::Screen, grey, [255, 0, 0, 255]),
        [255, 128, 128, 255]
    );
    assert_eq!(
        blend(BlendMode::Darken, grey, [255, 0, 100, 255]),
        [128, 0, 100, 255]
    );
    assert_eq!(
        blend(BlendMode::Lighten, grey, [255, 0, 100, 255]),
        [255, 128, 128, 255]
    );
    assert_eq!(
        blend(BlendMode::Difference, grey, [255, 0, 128, 255]),
        [127, 128, 0, 255]
    );
    assert_eq!(
        blend(BlendMode::Addition, grey, [200, 10, 0, 255]),
        [255, 138, 128, 255]
    );
    assert_eq!(
        blend(BlendMode::Subtract, grey, [200, 10, 0, 255]),
        [0, 118, 128, 255]
    );
    // The modes that only change colour read as Normal.
    assert_eq!(blend(BlendMode::Hue, grey, RED), RED);
    // Over nothing, any mode is the layer's own colour.
    assert_eq!(blend(BlendMode::Multiply, CLEAR, RED), RED);
}

#[test]
fn cels_are_drawn_by_layer_not_by_their_order_in_the_file() {
    let mut b = AseBuilder::rgba(1, 1);
    let first = b.layer("first");
    let second = b.layer("second");
    let f = b.frame(100);
    // Cels may be listed in any order in the file.
    b.cel(f, second, 0, 0, 1, 1, &GREEN);
    b.cel(f, first, 0, 0, 1, 1, &RED);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), GREEN);
}

#[test]
fn indexed_files_use_the_palette_and_the_clear_index() {
    let palette = [[0, 0, 0, 0], RED, GREEN, [9, 9, 9, 128]];
    let mut b = AseBuilder::indexed(2, 2, &palette, 0);
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 2, 2, &[0, 1, 2, 3]);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(file.color_depth, ColorDepth::Indexed);
    assert_eq!(file.palette.len(), 4);
    assert_eq!(px(&file, 0, 0, 0), CLEAR);
    assert_eq!(px(&file, 0, 1, 0), RED);
    assert_eq!(px(&file, 0, 0, 1), GREEN);
    assert_eq!(px(&file, 0, 1, 1), [9, 9, 9, 128]);
}

#[test]
fn the_clear_index_is_a_colour_on_the_background_layer() {
    let palette = [[10, 20, 30, 255], RED];
    let mut b = AseBuilder::indexed(2, 1, &palette, 0);
    let bg = b.layer("Background");
    b.background(bg);
    let f = b.frame(100);
    b.cel(f, bg, 0, 0, 2, 1, &[0, 1]);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), [10, 20, 30, 255]);
    assert_eq!(px(&file, 0, 1, 0), RED);
}

#[test]
fn the_old_palette_chunk_is_read() {
    let palette = [[1, 2, 3, 255], [4, 5, 6, 255]];
    let mut b = AseBuilder::indexed(2, 1, &palette, 255);
    b.old_palette_chunk();
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 2, 1, &[0, 1]);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), [1, 2, 3, 255]);
    assert_eq!(px(&file, 0, 1, 0), [4, 5, 6, 255]);
}

#[test]
fn grayscale_files_become_grey_rgba() {
    let mut b = AseBuilder::grayscale(2, 1);
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 2, 1, &[200, 255, 50, 128]);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(file.color_depth, ColorDepth::Grayscale);
    assert_eq!(px(&file, 0, 0, 0), [200, 200, 200, 255]);
    assert_eq!(px(&file, 0, 1, 0), [50, 50, 50, 128]);
}

#[test]
fn linked_cels_show_the_picture_of_an_earlier_frame() {
    let mut b = AseBuilder::rgba(1, 1);
    let layer = b.layer("art");
    let f0 = b.frame(100);
    let f1 = b.frame(100);
    let f2 = b.frame(100);
    b.cel(f0, layer, 0, 0, 1, 1, &RED);
    b.cel_linked(f1, layer, 0);
    b.cel(f2, layer, 0, 0, 1, 1, &BLUE);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), RED);
    assert_eq!(px(&file, 1, 0, 0), RED);
    assert_eq!(px(&file, 2, 0, 0), BLUE);
}

#[test]
fn a_cel_hanging_over_the_edge_is_cut() {
    let mut b = AseBuilder::rgba(2, 2);
    let layer = b.layer("art");
    let f = b.frame(100);
    // 2 × 2 cel at (-1, -1): only its bottom-right pixel is inside.
    let mut pixels = flat(RED, 3);
    pixels.extend(GREEN);
    b.cel(f, layer, -1, -1, 2, 2, &pixels);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), GREEN);
    assert_eq!(px(&file, 0, 1, 1), CLEAR);
}

fn tagged() -> AseFile {
    let mut b = AseBuilder::rgba(1, 1);
    let layer = b.layer("art");
    for (i, ms) in [100u16, 200, 300, 400].into_iter().enumerate() {
        let f = b.frame(ms);
        b.cel(f, layer, 0, 0, 1, 1, &[i as u8 * 10, 0, 0, 255]);
    }
    b.tag("walk", 0, 3);
    b.tag_with("back", 0, 3, Direction::Reverse, 0);
    b.tag_with("swing", 0, 3, Direction::PingPong, 0);
    b.tag_with("swing_once", 0, 3, Direction::PingPong, 1);
    b.tag_with("swing_back", 0, 3, Direction::PingPongReverse, 0);
    b.tag_with("twice", 1, 2, Direction::Forward, 2);
    b.tag_with("one", 2, 2, Direction::PingPong, 0);
    b.tag("walk", 0, 1); // the same name again
    b.tag("", 3, 3);
    AseFile::parse(&b.build()).unwrap()
}

#[test]
fn tags_become_clips_with_times_and_directions() {
    let file = tagged();
    assert_eq!(file.tags.len(), 9);
    let clips = file.clips();
    let by = |n: &str| clips.iter().find(|c| c.name == n).unwrap();
    let walk = by("walk");
    assert_eq!(walk.frames, [0, 1, 2, 3]);
    assert_eq!(walk.durations_ms, [100, 200, 300, 400]);
    assert!(walk.looping);
    assert_eq!(walk.total_ms(), 1000);
    assert_eq!(by("back").frames, [3, 2, 1, 0]);
    assert_eq!(by("back").durations_ms, [400, 300, 200, 100]);
    // Ping-pong, for ever: the end frames do not show twice in a row.
    assert_eq!(by("swing").frames, [0, 1, 2, 3, 2, 1]);
    assert_eq!(by("swing").direction, Direction::PingPong);
    // Repeat 1: one way only, as Aseprite counts each way as a repeat.
    assert_eq!(by("swing_once").frames, [0, 1, 2, 3]);
    assert!(!by("swing_once").looping);
    assert_eq!(by("swing_back").frames, [3, 2, 1, 0, 1, 2]);
    // Repeat 2: the run twice, then it stops.
    assert_eq!(by("twice").frames, [1, 2, 1, 2]);
    assert!(!by("twice").looping);
    assert_eq!(by("one").frames, [2]);
    // Names: the second `walk` and the nameless tag.
    assert_eq!(by("walk_2").frames, [0, 1]);
    assert_eq!(by("tag_9").frames, [3]);
    assert_eq!(clips.len(), 9);
}

#[test]
fn a_file_with_no_tag_has_one_clip_of_all_frames() {
    let mut b = AseBuilder::rgba(1, 1);
    let layer = b.layer("art");
    for ms in [50u16, 70] {
        let f = b.frame(ms);
        b.cel(f, layer, 0, 0, 1, 1, &RED);
    }
    let file = AseFile::parse(&b.build()).unwrap();
    let clips = file.clips();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].name, "default");
    assert_eq!(clips[0].frames, [0, 1]);
    assert_eq!(clips[0].durations_ms, [50, 70]);
    assert!(clips[0].looping);
}

#[test]
fn a_tag_past_the_last_frame_is_cut_to_the_file() {
    let mut b = AseBuilder::rgba(1, 1);
    let layer = b.layer("art");
    for _ in 0..2 {
        let f = b.frame(100);
        b.cel(f, layer, 0, 0, 1, 1, &RED);
    }
    b.tag("long", 0, 9);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(file.clips()[0].frames, [0, 1]);
}

#[test]
fn slices_give_boxes_nine_patch_margins_and_pivots() {
    let mut b = AseBuilder::rgba(32, 32);
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 1, 1, &RED);
    b.slice("hitbox", 4, 6, 10, 12);
    b.slice_user_data("solid");
    b.slice_nine("panel", (0, 0, 20, 16), (5, 4, 10, 8));
    b.slice_keys(
        "hand",
        &[
            SliceKey {
                frame: 0,
                x: 1,
                y: 1,
                w: 2,
                h: 2,
                center: None,
                pivot: Some((1, 1)),
            },
            SliceKey {
                frame: 2,
                x: 5,
                y: 6,
                w: 2,
                h: 2,
                center: None,
                pivot: Some((0, 0)),
            },
        ],
    );
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(file.slices.len(), 3);
    let hit = file.slice("hitbox").unwrap().key_at(0).unwrap();
    assert_eq!((hit.x, hit.y, hit.w, hit.h), (4, 6, 10, 12));
    assert_eq!(
        file.slice("hitbox").unwrap().user_data.as_deref(),
        Some("solid")
    );
    assert_eq!(hit.nine_patch(), None);
    let panel = file.slice("panel").unwrap().key_at(0).unwrap();
    assert_eq!(
        panel.nine_patch(),
        Some(NinePatch {
            left: 5,
            top: 4,
            right: 5,
            bottom: 4
        })
    );
    let hand = file.slice("hand").unwrap();
    assert_eq!(hand.key_at(0).unwrap().x, 1);
    assert_eq!(hand.key_at(1).unwrap().x, 1, "a key holds until the next");
    assert_eq!(hand.key_at(2).unwrap().x, 5);
    assert_eq!(hand.key_at(7).unwrap().pivot, Some((0, 0)));
    assert!(file.slice("nope").is_none());
}

#[test]
fn user_data_of_layers_and_tags_is_kept() {
    let mut b = AseBuilder::rgba(1, 1);
    let layer = b.layer("art");
    b.layer_user_data(layer, "shadow");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 1, 1, &RED);
    b.tag("a", 0, 0);
    b.tag_user_data("first");
    b.tag("b", 0, 0);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(file.layers[0].user_data.as_deref(), Some("shadow"));
    assert_eq!(file.tags[0].user_data.as_deref(), Some("first"));
    assert_eq!(file.tags[1].user_data.as_deref(), Some(""));
}

#[test]
fn the_sheet_lays_frames_in_a_grid() {
    let mut b = AseBuilder::rgba(2, 1);
    let layer = b.layer("art");
    for c in [RED, GREEN, BLUE] {
        let f = b.frame(100);
        b.cel(f, layer, 0, 0, 2, 1, &flat(c, 2));
    }
    let file = AseFile::parse(&b.build()).unwrap();
    let s = file.sheet();
    assert_eq!((s.columns, s.width, s.height), (3, 6, 1));
    assert_eq!((s.frame_width, s.frame_height), (2, 1));
    assert_eq!(&s.rgba[8..12], &GREEN);
    assert_eq!(&s.rgba[16..20], &BLUE);

    // Too wide for one row: the grid whose longest side is shortest.
    let mut b = AseBuilder::rgba(1000, 1);
    let layer = b.layer("art");
    for _ in 0..3 {
        let f = b.frame(100);
        b.cel(f, layer, 0, 0, 1, 1, &RED);
    }
    let s = AseFile::parse(&b.build()).unwrap().sheet();
    assert_eq!((s.columns, s.width, s.height), (1, 1000, 3));
}

#[test]
fn big_frames_pack_near_square_and_too_big_sheets_are_refused() {
    use ember_aseprite::{SHEET_MAX_SIDE, sheet_size};
    // 16 frames of 1100 px: 4 × 4, not one column 17,600 px tall.
    assert_eq!(sheet_size(1100, 1100, 16), (4400, 4400));
    // 128 frames of 512 px: 8192 on a side at most.
    let (w, h) = sheet_size(512, 512, 128);
    assert!(w.max(h) <= u64::from(SHEET_MAX_SIDE), "{w} × {h}");
    // 100 frames of 1000 px cannot fit: refused before any pixel is read.
    let mut b = AseBuilder::rgba(1000, 1000);
    b.layer("art");
    for _ in 0..100 {
        b.frame(100);
    }
    assert!(matches!(
        AseFile::parse(&b.build()),
        Err(AseError::TooBig(_))
    ));
}

#[test]
fn broken_files_fail_with_a_message_and_do_not_panic() {
    assert_eq!(
        AseFile::parse(b"").unwrap_err(),
        AseError::Truncated("file size")
    );
    assert_eq!(
        AseFile::parse(&[0; 200]).unwrap_err(),
        AseError::NotAseprite,
        "no magic number"
    );
    let mut b = AseBuilder::rgba(2, 2);
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 2, 2, &flat(RED, 4));
    let good = b.build();
    assert!(AseFile::parse(&good).is_ok());
    // Every cut of the file is an error, never a panic.
    for n in 0..good.len() {
        assert!(AseFile::parse(&good[..n]).is_err(), "cut at {n}");
    }
    // A cel on a layer the file does not have.
    let mut b = AseBuilder::rgba(1, 1);
    let _ = b.layer("art");
    let f = b.frame(100);
    b.cel(f, 5, 0, 0, 1, 1, &RED);
    assert!(matches!(
        AseFile::parse(&b.build()),
        Err(AseError::Corrupt(_))
    ));
    // Pixels that do not fit the cel size.
    let mut b = AseBuilder::rgba(2, 2);
    let layer = b.layer("art");
    let f = b.frame(100);
    b.cel(f, layer, 0, 0, 2, 2, &RED);
    assert!(matches!(
        AseFile::parse(&b.build()),
        Err(AseError::Corrupt(_))
    ));
    // A canvas bigger than the reader takes.
    let mut big = good.clone();
    big[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(AseFile::parse(&big), Err(AseError::TooBig(_))));
    // A colour depth it does not know.
    let mut odd = good;
    odd[12..14].copy_from_slice(&24u16.to_le_bytes());
    assert!(matches!(
        AseFile::parse(&odd),
        Err(AseError::Unsupported(_))
    ));
}

#[test]
fn a_cel_wider_than_any_canvas_is_refused() {
    let mut b = AseBuilder::rgba(1, 1);
    let l = b.layer("l");
    let f = b.frame(100);
    b.cel(f, l, 0, 0, 16385, 1, &flat(RED, 16385));
    assert!(matches!(
        AseFile::parse(&b.build()),
        Err(AseError::TooBig(_))
    ));
}

#[test]
fn only_the_part_of_a_cel_on_the_canvas_is_drawn() {
    // A 4 × 1 cel of red, green, blue, red at x = -2 on a 2 × 1 canvas
    // shows blue, red. Linked into a second frame at x = 0 (the
    // builder's linked cels sit there), it shows red, green.
    let mut b = AseBuilder::rgba(2, 1);
    let l = b.layer("l");
    let f = b.frame(100);
    let pixels: Vec<u8> = [RED, GREEN, BLUE, RED].concat();
    b.cel(f, l, -2, 0, 4, 1, &pixels);
    let g = b.frame(100);
    b.cel_linked(g, l, f);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!([px(&file, 0, 0, 0), px(&file, 0, 1, 0)], [BLUE, RED]);
    assert_eq!([px(&file, 1, 0, 0), px(&file, 1, 1, 0)], [RED, GREEN]);
}

#[test]
fn a_huge_repeat_count_does_not_write_out_billions_of_frames() {
    let mut b = AseBuilder::rgba(1, 1);
    b.layer("l");
    b.frame(100);
    b.frame(100);
    b.tag_with("run", 0, 1, Direction::PingPong, u16::MAX);
    let file = AseFile::parse(&b.build()).unwrap();
    let frames = &file.clips()[0].frames;
    assert!(
        !frames.is_empty() && frames.len() <= 65536,
        "{}",
        frames.len()
    );
}

#[test]
fn a_slice_wider_than_i32_does_not_panic_on_its_nine_patch() {
    let key = SliceKey {
        frame: 0,
        x: 0,
        y: 0,
        w: u32::MAX,
        h: u32::MAX,
        center: Some((4, 4, 8, 8)),
        pivot: None,
    };
    let nine = key.nine_patch().unwrap();
    assert_eq!((nine.left, nine.top), (4, 4));
}

#[test]
fn each_way_of_a_ping_pong_is_one_repeat_and_the_turn_shows_once() {
    let mut b = AseBuilder::rgba(1, 1);
    b.layer("l");
    for _ in 0..4 {
        b.frame(100);
    }
    b.tag_with("two", 0, 3, Direction::PingPong, 2);
    b.tag_with("three", 0, 3, Direction::PingPong, 3);
    b.tag_with("back_two", 0, 3, Direction::PingPongReverse, 2);
    let file = AseFile::parse(&b.build()).unwrap();
    let clips = file.clips();
    let by = |n: &str| clips.iter().find(|c| c.name == n).unwrap();
    assert_eq!(by("two").frames, [0, 1, 2, 3, 2, 1, 0]);
    assert_eq!(by("three").frames, [0, 1, 2, 3, 2, 1, 0, 1, 2, 3]);
    assert_eq!(by("back_two").frames, [3, 2, 1, 0, 1, 2, 3]);
    // No frame shows twice in a row.
    for c in &clips {
        assert!(c.frames.windows(2).all(|w| w[0] != w[1]), "{}", c.name);
    }
}

#[test]
fn a_half_clear_group_is_drawn_whole_then_laid_at_its_opacity() {
    // Two opaque children over each other in a group at 128: the group
    // shows at 128 (the top child), not 192 as two layers of 128 would.
    let mut b = AseBuilder::rgba(1, 1);
    let group = b.group("g");
    let low = b.layer_in_group("low", group);
    let high = b.layer_in_group("high", group);
    b.opacity(group, 128);
    let f = b.frame(100);
    b.cel(f, low, 0, 0, 1, 1, &RED);
    b.cel(f, high, 0, 0, 1, 1, &BLUE);
    let file = AseFile::parse(&b.build()).unwrap();
    assert_eq!(px(&file, 0, 0, 0), [0, 0, 255, 128]);
}

#[test]
fn a_half_clear_group_lies_over_the_layers_below_it() {
    let mut b = AseBuilder::rgba(1, 1);
    let base = b.layer("base");
    let group = b.group("g");
    let leaf = b.layer_in_group("leaf", group);
    b.opacity(group, 128);
    let f = b.frame(100);
    b.cel(f, base, 0, 0, 1, 1, &[0, 0, 0, 255]);
    b.cel(f, leaf, 0, 0, 1, 1, &[255, 255, 255, 255]);
    let file = AseFile::parse(&b.build()).unwrap();
    // White at 128 over opaque black, as for a layer at 128.
    assert_eq!(px(&file, 0, 0, 0), [128, 128, 128, 255]);
}
