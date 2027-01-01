//! What the wgpu renderer puts on the pixels, drawn to a picture with
//! no window. On a machine with no graphics adapter at all the tests
//! say so and pass: there is nothing to draw with. `EMBER_WGPU_REQUIRED=1`
//! makes that a failure instead (CI's picture job, which installs a
//! software adapter).

use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_render_wgpu::{Wgpu, WgpuRenderer};
use ember_servers::{
    Backend, BlendMode, Builtin, Camera2d, Circle, LIGHT_HEIGHT, Light, Material, Outlines,
    Picture, RenderFeature, RenderingServer, ShaderCode, ShaderRef, SpriteFx, TextureFilter,
};
use glam::{Affine2, Vec2};

const W: u32 = 64;
const H: u32 = 48;
const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);
const GREEN: Color = Color::new(0.0, 1.0, 0.0, 1.0);
const BLUE: Color = Color::new(0.0, 0.0, 1.0, 1.0);
const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);

/// A renderer, or `None` (said once) where nothing can draw.
fn renderer() -> Option<WgpuRenderer> {
    match Wgpu::ready() {
        Ok(()) => Some(Wgpu::offscreen(W, H)),
        Err(why) => {
            let required = std::env::var("EMBER_WGPU_REQUIRED").is_ok_and(|v| v == "1");
            assert!(!required, "EMBER_WGPU_REQUIRED is set, and: {why}");
            eprintln!("skipped: {why}");
            None
        }
    }
}

/// One frame drawn by `draw`, as a picture.
fn frame(r: &mut WgpuRenderer, draw: impl FnOnce(&mut WgpuRenderer)) -> Image {
    r.begin_frame(Rect::new(0.0, 0.0, W as f32, H as f32));
    draw(r);
    r.end_frame();
    r.read_pixels().expect("a picture")
}

fn at(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * image.width() + x) * 4) as usize;
    image.as_bytes()[i..i + 4].try_into().unwrap()
}

const BLACK_PX: [u8; 4] = [0, 0, 0, 255];
const RED_PX: [u8; 4] = [255, 0, 0, 255];

#[test]
fn a_frame_starts_black_and_a_clear_colour_fills_it() {
    let Some(mut r) = renderer() else { return };
    let empty = frame(&mut r, |_| {});
    assert_eq!((empty.width(), empty.height()), (W, H));
    assert!(empty.as_bytes().chunks(4).all(|p| p == BLACK_PX));

    let blue = frame(&mut r, |r| {
        r.draw_rect(Rect::new(0.0, 0.0, 10.0, 10.0), RED);
        // A clear wipes what was drawn before it.
        r.set_clear_color(BLUE);
    });
    assert!(blue.as_bytes().chunks(4).all(|p| p == [0, 0, 255, 255]));
    // And the next frame is black again.
    let next = frame(&mut r, |_| {});
    assert_eq!(at(&next, 5, 5), BLACK_PX);
}

#[test]
fn a_rect_covers_its_pixels_and_no_other() {
    let Some(mut r) = renderer() else { return };
    let p = frame(&mut r, |r| {
        r.draw_rect(Rect::new(10.0, 8.0, 20.0, 12.0), RED)
    });
    let red = p.as_bytes().chunks(4).filter(|px| *px == RED_PX).count();
    assert_eq!(red, 20 * 12);
    assert_eq!(at(&p, 10, 8), RED_PX);
    assert_eq!(at(&p, 29, 19), RED_PX);
    assert_eq!(at(&p, 9, 8), BLACK_PX);
    assert_eq!(at(&p, 10, 7), BLACK_PX);
    assert_eq!(at(&p, 30, 19), BLACK_PX);
    assert_eq!(at(&p, 29, 20), BLACK_PX);
}

/// Four pixels: red, green / blue, white.
fn four(r: &mut WgpuRenderer) -> ember_servers::TextureId {
    let pixels = [
        255, 0, 0, 255, 0, 255, 0, 255, //
        0, 0, 255, 255, 255, 255, 255, 255,
    ];
    let id = r
        .create_texture(&Image::from_rgba8(2, 2, pixels.to_vec()).unwrap())
        .unwrap();
    r.set_texture_filter(id, TextureFilter::Nearest);
    id
}

#[test]
fn a_sprite_shows_its_picture_the_right_way_up() {
    let Some(mut r) = renderer() else { return };
    let tex = four(&mut r);
    let p = frame(&mut r, |r| {
        r.draw_sprite(tex, Rect::new(4.0, 4.0, 16.0, 16.0), None, WHITE);
        // The right half only, tinted to half.
        r.draw_sprite(
            tex,
            Rect::new(40.0, 4.0, 8.0, 16.0),
            Some(Rect::new(1.0, 0.0, 1.0, 2.0)),
            Color::new(1.0, 1.0, 1.0, 0.5),
        );
    });
    assert_eq!(at(&p, 5, 5), RED_PX);
    assert_eq!(at(&p, 18, 5), [0, 255, 0, 255]);
    assert_eq!(at(&p, 5, 18), [0, 0, 255, 255]);
    assert_eq!(at(&p, 18, 18), [255, 255, 255, 255]);
    assert_eq!(at(&p, 3, 5), BLACK_PX);
    assert_eq!(at(&p, 20, 20), BLACK_PX);
    // Green at half over black, white at half below it.
    let half = at(&p, 44, 6);
    assert!(half[0] == 0 && (126..=129).contains(&half[1]), "{half:?}");
    let half = at(&p, 44, 16);
    assert!((126..=129).contains(&half[0]), "{half:?}");
}

#[test]
fn a_clip_keeps_draws_inside_it() {
    let Some(mut r) = renderer() else { return };
    let p = frame(&mut r, |r| {
        r.push_clip_rect(Rect::new(8.0, 8.0, 16.0, 8.0));
        r.draw_rect(Rect::new(0.0, 0.0, W as f32, H as f32), RED);
        r.pop_clip_rect();
        r.draw_rect(Rect::new(40.0, 40.0, 4.0, 4.0), GREEN);
    });
    let red = p.as_bytes().chunks(4).filter(|px| *px == RED_PX).count();
    assert_eq!(red, 16 * 8);
    assert_eq!(at(&p, 8, 8), RED_PX);
    assert_eq!(at(&p, 24, 8), BLACK_PX);
    // The clip is gone after the pop.
    assert_eq!(at(&p, 41, 41), [0, 255, 0, 255]);
}

#[test]
fn the_camera_and_the_transform_place_a_draw() {
    let Some(mut r) = renderer() else { return };
    // A move folds into the camera; a quarter turn is a model transform.
    let p = frame(&mut r, |r| {
        r.set_camera(Camera2d {
            offset: Vec2::new(-10.0, 0.0),
            zoom: 2.0,
        });
        r.push_transform(Affine2::from_translation(Vec2::new(5.0, 5.0)));
        r.draw_rect(Rect::new(0.0, 0.0, 4.0, 4.0), RED);
        r.pop_transform();
        r.set_camera(Camera2d::IDENTITY);
        r.push_transform(
            Affine2::from_translation(Vec2::new(50.0, 20.0))
                * Affine2::from_angle(std::f32::consts::FRAC_PI_2),
        );
        // 10 along x and 2 along y: turned, 2 wide and 10 tall.
        r.draw_rect(Rect::new(0.0, 0.0, 10.0, 2.0), GREEN);
        r.pop_transform();
    });
    // (5 + 10) * 2 = 30, 5 * 2 = 10, 8 pixels square.
    assert_eq!(at(&p, 30, 10), RED_PX);
    assert_eq!(at(&p, 37, 17), RED_PX);
    assert_eq!(at(&p, 29, 10), BLACK_PX);
    assert_eq!(at(&p, 38, 17), BLACK_PX);
    let green = p
        .as_bytes()
        .chunks(4)
        .filter(|px| *px == [0, 255, 0, 255])
        .count();
    assert_eq!(green, 20);
    assert_eq!(at(&p, 49, 25), [0, 255, 0, 255]);
    assert_eq!(at(&p, 51, 25), BLACK_PX);
}

#[test]
fn the_four_blends_lay_colour_as_they_say() {
    let Some(mut r) = renderer() else { return };
    let grey = Color::new(0.5, 0.5, 0.5, 1.0);
    let p = frame(&mut r, |r| {
        r.draw_rect(Rect::new(0.0, 0.0, W as f32, 10.0), grey);
        assert_eq!(r.blend(), BlendMode::Alpha);
        r.set_blend(BlendMode::Add);
        r.draw_rect(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Color::new(0.25, 0.0, 0.0, 1.0),
        );
        r.set_blend(BlendMode::Multiply);
        r.draw_rect(
            Rect::new(10.0, 0.0, 10.0, 10.0),
            Color::new(0.5, 1.0, 1.0, 1.0),
        );
        // Clear pixels multiply by one.
        r.draw_rect(
            Rect::new(20.0, 0.0, 10.0, 10.0),
            Color::new(0.0, 0.0, 0.0, 0.0),
        );
        r.set_blend(BlendMode::Screen);
        r.draw_rect(
            Rect::new(30.0, 0.0, 10.0, 10.0),
            Color::new(0.5, 0.0, 0.0, 1.0),
        );
        r.set_blend(BlendMode::Alpha);
        r.draw_rect(
            Rect::new(40.0, 0.0, 10.0, 10.0),
            Color::new(1.0, 1.0, 1.0, 0.5),
        );
    });
    let near = |got: [u8; 4], want: [u8; 3]| {
        (0..3).all(|i| (i32::from(got[i]) - i32::from(want[i])).abs() <= 2)
    };
    // 0.5 + 0.25
    assert!(near(at(&p, 5, 5), [191, 127, 127]), "{:?}", at(&p, 5, 5));
    // 0.5 * 0.5
    assert!(near(at(&p, 15, 5), [63, 127, 127]), "{:?}", at(&p, 15, 5));
    assert!(near(at(&p, 25, 5), [127, 127, 127]), "{:?}", at(&p, 25, 5));
    // 1 - (1 - 0.5)(1 - 0.5)
    assert!(near(at(&p, 35, 5), [191, 127, 127]), "{:?}", at(&p, 35, 5));
    // Half white over grey.
    assert!(near(at(&p, 45, 5), [191, 191, 191]), "{:?}", at(&p, 45, 5));
    assert!(near(at(&p, 55, 5), [127, 127, 127]), "{:?}", at(&p, 55, 5));
}

#[test]
fn text_is_drawn_where_the_engine_measures_it() {
    let Some(mut r) = renderer() else { return };
    let m = r.measure_text("Ember", 16.0);
    assert!(m.width > 10.0 && m.height > 4.0, "{m:?}");
    let p = frame(&mut r, |r| {
        r.draw_text("Ember", Vec2::new(4.0, 30.0), 16.0, WHITE)
    });
    let lit: Vec<(u32, u32)> = (0..H)
        .flat_map(|y| (0..W).map(move |x| (x, y)))
        .filter(|(x, y)| at(&p, *x, *y) != BLACK_PX)
        .collect();
    assert!(lit.len() > 40, "only {} pixels of text", lit.len());
    let (x0, x1) = (
        lit.iter().map(|p| p.0).min().unwrap(),
        lit.iter().map(|p| p.0).max().unwrap(),
    );
    let (y0, y1) = (
        lit.iter().map(|p| p.1).min().unwrap(),
        lit.iter().map(|p| p.1).max().unwrap(),
    );
    // On the baseline, and as wide as measured.
    assert!(
        x0 >= 4 && (x1 as f32) <= 4.0 + m.width + 1.0,
        "{x0}..{x1}, {m:?}"
    );
    assert!(y1 <= 31 && y0 >= 30 - 16, "{y0}..{y1}");
    // The built-in font is a pixel font: no half tones.
    assert!(
        lit.iter()
            .all(|(x, y)| at(&p, *x, *y) == [255, 255, 255, 255])
    );
}

#[test]
fn shapes_cover_about_their_area() {
    let Some(mut r) = renderer() else { return };
    let count = |p: &Image| p.as_bytes().chunks(4).filter(|px| *px != BLACK_PX).count() as f32;
    let circle = frame(&mut r, |r| r.draw_circle(Vec2::new(32.0, 24.0), 16.0, RED));
    let area = std::f32::consts::PI * 256.0;
    assert!(
        (count(&circle) - area).abs() < area * 0.04,
        "{}",
        count(&circle)
    );
    let line = frame(&mut r, |r| {
        r.draw_line(Vec2::new(8.0, 10.0), Vec2::new(40.0, 10.0), 4.0, RED)
    });
    assert_eq!(count(&line), 32.0 * 4.0);
    let outline = frame(&mut r, |r| {
        r.draw_rect_outline(Rect::new(8.0, 8.0, 20.0, 20.0), 4.0, RED)
    });
    assert_eq!(count(&outline), 400.0 - 256.0);
    let dots = frame(&mut r, |r| {
        r.draw_circles(&[
            Circle {
                center: Vec2::new(10.0, 10.0),
                radius: 4.0,
                color: RED,
            },
            Circle {
                center: Vec2::new(40.0, 30.0),
                radius: 6.0,
                color: GREEN,
            },
        ])
    });
    assert_eq!(at(&dots, 10, 10), RED_PX);
    assert_eq!(at(&dots, 40, 30), [0, 255, 0, 255]);
    let round = frame(&mut r, |r| {
        r.draw_rect_rounded(Rect::new(8.0, 8.0, 40.0, 30.0), 8.0, WHITE)
    });
    // The middle is full, the very corner is cut.
    assert_eq!(at(&round, 28, 22), [255, 255, 255, 255]);
    assert_eq!(at(&round, 8, 8), BLACK_PX);
}

#[test]
fn sprites_taking_turns_are_gathered_into_few_draw_calls() {
    let Some(mut r) = renderer() else { return };
    let (a, b) = (four(&mut r), four(&mut r));
    let draw = |r: &mut WgpuRenderer| {
        // a, b, a, b... side by side: none overlaps another.
        for i in 0..12 {
            let tex = if i % 2 == 0 { a } else { b };
            r.draw_sprite(tex, Rect::new(i as f32 * 5.0, 4.0, 4.0, 4.0), None, WHITE);
        }
    };
    frame(&mut r, draw);
    // The stats of a frame are read in the next.
    r.begin_frame(Rect::new(0.0, 0.0, W as f32, H as f32));
    let stats = r.frame_stats();
    r.end_frame();
    assert_eq!(stats.sprites, 12);
    assert_eq!(stats.batches, 2, "{stats:?}");
    assert_eq!(stats.vertices, 48);
}

#[test]
fn a_part_of_the_frame_can_be_read_back() {
    let Some(mut r) = renderer() else { return };
    r.begin_frame(Rect::new(0.0, 0.0, W as f32, H as f32));
    r.draw_rect(Rect::new(10.0, 10.0, 10.0, 10.0), RED);
    // Mid-frame too: what is drawn so far.
    let part = r.read_back(Rect::new(8.0, 8.0, 6.0, 4.0)).unwrap();
    r.draw_rect(Rect::new(0.0, 0.0, 4.0, 4.0), GREEN);
    r.end_frame();
    assert_eq!((part.width(), part.height()), (6, 4));
    assert_eq!(at(&part, 0, 0), BLACK_PX);
    assert_eq!(at(&part, 2, 2), RED_PX);
    let whole = r.read_pixels().unwrap();
    assert_eq!(at(&whole, 1, 1), [0, 255, 0, 255]);
    assert_eq!(at(&whole, 12, 12), RED_PX);
    assert!(r.read_back(Rect::new(500.0, 500.0, 4.0, 4.0)).is_none());
}

#[test]
fn it_says_what_it_does_not_draw_yet() {
    let Some(r) = renderer() else { return };
    assert!(r.supports(RenderFeature::AlphaBlending));
    assert!(r.supports(RenderFeature::BlendModes));
    assert!(r.supports(RenderFeature::Pictures));
    assert!(r.supports(RenderFeature::CustomShaders));
    assert!(r.supports(RenderFeature::Lights));
    assert!(r.supports(RenderFeature::Shadows));
    for never in [RenderFeature::TextureArray, RenderFeature::Instancing] {
        assert!(!r.supports(never), "{never:?}");
    }
    assert_eq!(r.pixel_density(), 1.0);
    assert!(!r.adapter().is_empty());
    // For a CI log: which adapter and API the pixels above came from.
    eprintln!("drawn by {}", r.adapter());
}

const BLUE_PX: [u8; 4] = [0, 0, 255, 255];
const GREEN_PX: [u8; 4] = [0, 255, 0, 255];

/// A 4 × 4 canvas, green with a red pixel in its top-left corner and a
/// half-clear blue one in the bottom-right, drawn in `r`'s frame.
fn small_canvas(r: &mut WgpuRenderer) {
    assert!(r.begin_picture(Picture::Canvas, 4, 4, GREEN));
    r.draw_rect(Rect::new(0.0, 0.0, 1.0, 1.0), RED);
    r.draw_rect(
        Rect::new(3.0, 3.0, 1.0, 1.0),
        Color::new(0.0, 0.0, 1.0, 0.5),
    );
    r.end_picture();
}

#[test]
fn a_picture_is_shown_with_each_of_its_pixels_a_sharp_square() {
    let Some(mut r) = renderer() else { return };
    let image = frame(&mut r, |r| {
        r.set_clear_color(BLUE);
        small_canvas(r);
        // Four times its size, at (8, 8): every pixel a 4 × 4 square.
        r.draw_picture(Picture::Canvas, Rect::new(8.0, 8.0, 16.0, 16.0));
    });
    for (x, y) in [(8, 8), (11, 11)] {
        assert_eq!(at(&image, x, y), RED_PX, "({x}, {y})");
    }
    for (x, y) in [(12, 8), (8, 12), (12, 12), (19, 23), (23, 19)] {
        assert_eq!(at(&image, x, y), GREEN_PX, "({x}, {y})");
    }
    // Half-clear blue over the picture's green, laid inside the picture.
    let [red, green, blue, _] = at(&image, 21, 21);
    assert!(
        red == 0 && (126..=129).contains(&green) && (126..=129).contains(&blue),
        "{:?}",
        at(&image, 21, 21)
    );
    // Around it the frame is as it was cleared.
    for (x, y) in [(7, 8), (8, 7), (24, 23), (23, 24), (40, 40)] {
        assert_eq!(at(&image, x, y), BLUE_PX, "({x}, {y})");
    }
}

#[test]
fn a_picture_shown_between_whole_sizes_keeps_its_pixels_sharp() {
    let Some(mut r) = renderer() else { return };
    let image = frame(&mut r, |r| {
        small_canvas(r);
        // Two and a half times its size: grown three times, sharp, then
        // brought down. A pixel covers 2.5 frame pixels.
        r.draw_picture(Picture::Canvas, Rect::new(10.0, 10.0, 10.0, 10.0));
    });
    // The middle of a canvas pixel has its colour, pure.
    assert_eq!(at(&image, 11, 11), RED_PX);
    assert_eq!(at(&image, 16, 13), GREEN_PX);
    assert_eq!(at(&image, 13, 16), GREEN_PX);
    // Where two canvas pixels meet in the middle of a frame pixel (x =
    // 12.5), that pixel is a mix of the two and its neighbours are not.
    let [red, green, ..] = at(&image, 12, 11);
    assert!(red > 40 && green > 40, "{:?}", at(&image, 12, 11));
    assert_eq!(at(&image, 13, 11), GREEN_PX);
    assert_eq!(at(&image, 9, 11), BLACK_PX);
    assert_eq!(at(&image, 20, 11), BLACK_PX);
}

#[test]
fn a_picture_leaves_the_frame_as_it_was() {
    let Some(mut r) = renderer() else { return };
    let cam = Camera2d {
        offset: Vec2::new(-4.0, -4.0),
        ..Camera2d::IDENTITY
    };
    let image = frame(&mut r, |r| {
        // Drawn before the picture: still there after it.
        r.draw_rect(Rect::new(40.0, 4.0, 8.0, 8.0), RED);
        r.set_camera(cam);
        r.push_clip_rect(Rect::new(0.0, 0.0, 32.0, 48.0));
        assert!(r.begin_picture(Picture::Canvas, 4, 4, GREEN));
        // Pictures do not nest, and one is not read while it is drawn.
        assert!(!r.begin_picture(Picture::Canvas, 4, 4, GREEN));
        assert_eq!(r.camera(), Camera2d::IDENTITY, "a picture starts plain");
        r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, 4.0, 4.0));
        r.end_picture();
        assert_eq!(r.camera(), cam, "the frame's camera is back");
        // The frame's clip is back too: a rect across it is cut at 32.
        r.draw_rect(Rect::new(20.0, 20.0, 20.0, 4.0), WHITE);
        r.pop_clip_rect();
    });
    assert_eq!(at(&image, 44, 8), RED_PX);
    assert_eq!(at(&image, 31, 26), [255; 4]);
    assert_eq!(at(&image, 32, 26), BLACK_PX);
    // Nothing of the picture reached the frame: it was never shown.
    assert_eq!(at(&image, 1, 1), BLACK_PX);
}

#[test]
fn a_picture_left_open_does_not_outlive_its_frame() {
    let Some(mut r) = renderer() else { return };
    let _ = frame(&mut r, |r| {
        assert!(r.begin_picture(Picture::Canvas, 8, 8, RED));
    });
    let image = frame(&mut r, |r| {
        r.draw_rect(Rect::new(0.0, 0.0, W as f32, H as f32), BLUE);
    });
    assert_eq!((image.width(), image.height()), (W, H));
    assert_eq!(at(&image, W - 1, H - 1), BLUE_PX);
}

/// A built-in shader's values: its defaults, then `set` by name.
/// Every kind of place a draw can land in one frame.
fn every_place(r: &mut WgpuRenderer, tex: ember_servers::TextureId) {
    white_frame(r);
    assert!(r.begin_picture(Picture::Canvas, 16, 12, GREEN));
    r.draw_sprite(tex, Rect::new(2.0, 2.0, 4.0, 4.0), None, WHITE);
    r.end_picture();
    r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, 32.0, 24.0));
    let set = values(Builtin::Grade, &[]);
    assert!(r.begin_layer(Rect::new(32.0, 0.0, 16.0, 16.0)));
    r.draw_rect(Rect::new(32.0, 0.0, 16.0, 16.0), RED);
    r.end_layer(&through(Builtin::Grade, &set));
    r.draw_screen_material(
        Rect::new(0.0, 24.0, 16.0, 16.0),
        &through(Builtin::Grade, &set),
    );
    r.draw_lights(DARK, &[lamp(Vec2::new(20.0, 24.0), 14.0)], &[]);
}

#[test]
fn a_frame_is_sent_once_whatever_it_draws_on() {
    let Some(mut r) = renderer() else { return };
    let tex = four(&mut r);
    for _ in 0..3 {
        let before = r.sends();
        r.begin_frame(Rect::new(0.0, 0.0, W as f32, H as f32));
        every_place(&mut r, tex);
        r.end_frame();
        assert_eq!(r.sends() - before, 1);
    }
    // And each frame is the same picture, its buffers used again.
    let first = frame(&mut r, |r| every_place(r, tex));
    let second = frame(&mut r, |r| every_place(r, tex));
    assert_eq!(first.as_bytes(), second.as_bytes());
}

#[test]
fn a_texture_changed_after_it_was_drawn_keeps_its_old_pixels_there() {
    let Some(mut r) = renderer() else { return };
    let tex = r
        .create_texture(&Image::from_rgba8(1, 1, vec![255, 0, 0, 255]).unwrap())
        .unwrap();
    let blue = Image::from_rgba8(1, 1, vec![0, 0, 255, 255]).unwrap();
    let before = r.sends();
    let p = frame(&mut r, |r| {
        // Drawn in a pass that is over when the texture changes.
        assert!(r.begin_picture(Picture::Canvas, 4, 4, GREEN));
        r.draw_sprite(tex, Rect::new(0.0, 0.0, 4.0, 4.0), None, WHITE);
        r.end_picture();
        r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, 16.0, 16.0));
        assert!(r.update_texture(tex, 0, 0, &blue));
        r.draw_sprite(tex, Rect::new(32.0, 0.0, 16.0, 16.0), None, WHITE);
    });
    assert_eq!(at(&p, 8, 8), RED_PX);
    assert_eq!(at(&p, 40, 8), [0, 0, 255, 255]);
    // The change, the frame's end, and the read back.
    assert_eq!(r.sends() - before, 3);
}

fn values(shader: Builtin, set: &[(&str, [f32; 4])]) -> Vec<[f32; 4]> {
    let code = shader.code();
    let mut out = [[0.0; 4]; 16];
    let n = code.values(&Default::default(), &mut out);
    for (name, value) in set {
        let i = code
            .params
            .iter()
            .position(|p| p.name == *name)
            .unwrap_or_else(|| panic!("{} has no {name}", code.label));
        out[i] = *value;
    }
    out[..n].to_vec()
}

fn through(shader: Builtin, values: &[[f32; 4]]) -> Material<'_> {
    Material {
        shader: ShaderRef::Builtin(shader),
        values,
        time: 0.0,
    }
}

const GREEN_PAINT: (&str, [f32; 4]) = ("color", [0.0, 1.0, 0.0, 1.0]);

#[test]
fn a_layer_is_laid_through_its_shader() {
    let Some(mut r) = renderer() else { return };
    let line = values(Builtin::Outline, &[GREEN_PAINT]);
    let image = frame(&mut r, |r| {
        assert!(r.begin_layer(Rect::new(8.0, 8.0, 32.0, 24.0)));
        r.draw_rect(Rect::new(16.0, 16.0, 8.0, 8.0), RED);
        r.end_layer(&through(Builtin::Outline, &line));
    });
    // The square as drawn, and a line one pixel wide around it: the
    // shader sees the layer's own alpha, one pixel is one pixel, and
    // down is down.
    assert_eq!(at(&image, 20, 20), RED_PX);
    for (x, y) in [(15, 20), (24, 20), (20, 15), (20, 24)] {
        assert_eq!(at(&image, x, y), GREEN_PX, "the line at {x},{y}");
    }
    for (x, y) in [(14, 20), (25, 20), (20, 14), (20, 25), (15, 15)] {
        assert_eq!(at(&image, x, y), BLACK_PX, "past the line at {x},{y}");
    }
}

#[test]
fn a_layer_lays_half_clear_colour_as_a_plain_draw_does() {
    let Some(mut r) = renderer() else { return };
    let half_red = Color::new(1.0, 0.0, 0.0, 0.5);
    let plain = frame(&mut r, |r| {
        r.set_clear_color(BLUE);
        r.draw_rect(Rect::new(8.0, 8.0, 16.0, 16.0), half_red);
    });
    let unchanged = values(Builtin::Flash, &[("amount", [0.0; 4])]);
    let layered = frame(&mut r, |r| {
        r.set_clear_color(BLUE);
        assert!(r.begin_layer(Rect::new(0.0, 0.0, 32.0, 32.0)));
        r.draw_rect(Rect::new(8.0, 8.0, 16.0, 16.0), half_red);
        // Text and a second draw on top are laid on the layer too.
        r.draw_rect(Rect::new(40.0, 8.0, 4.0, 4.0), GREEN);
        r.end_layer(&through(Builtin::Flash, &unchanged));
    });
    let (a, b) = (at(&plain, 12, 12), at(&layered, 12, 12));
    for c in 0..4 {
        assert!(a[c].abs_diff(b[c]) <= 1, "{a:?} against {b:?}");
    }
    assert_eq!(at(&layered, 2, 2), BLUE_PX);
    // Outside the layer's box and its margin nothing is laid.
    assert_eq!(at(&layered, 41, 9), BLUE_PX);
}

#[test]
fn layers_nest_a_few_deep_and_one_left_open_is_dropped() {
    let Some(mut r) = renderer() else { return };
    let paint = values(Builtin::Flash, &[GREEN_PAINT]);
    let image = frame(&mut r, |r| {
        let area = Rect::new(0.0, 0.0, 32.0, 32.0);
        assert!(r.begin_layer(area));
        r.draw_rect(Rect::new(4.0, 4.0, 4.0, 4.0), RED);
        assert!(r.begin_layer(area));
        r.draw_rect(Rect::new(12.0, 4.0, 4.0, 4.0), RED);
        // The inner one is painted, then is part of the outer one.
        r.end_layer(&through(Builtin::Flash, &paint));
        r.end_layer(&through(
            Builtin::Flash,
            &values(Builtin::Flash, &[("amount", [0.0; 4])]),
        ));
        assert!(!r.begin_layer(Rect::new(0.0, 0.0, 0.0, 8.0)), "no area");
        assert!(
            !r.begin_layer(Rect::new(500.0, 0.0, 8.0, 8.0)),
            "off the frame"
        );
    });
    assert_eq!(at(&image, 5, 5), RED_PX);
    assert_eq!(at(&image, 13, 5), GREEN_PX);
    let image = frame(&mut r, |r| {
        r.draw_rect(Rect::new(0.0, 0.0, 4.0, 4.0), RED);
        for depth in 0..4 {
            assert!(r.begin_layer(Rect::new(0.0, 0.0, 32.0, 32.0)), "{depth}");
        }
        assert!(!r.begin_layer(Rect::new(0.0, 0.0, 32.0, 32.0)), "a fifth");
        r.draw_rect(Rect::new(8.0, 8.0, 4.0, 4.0), RED);
    });
    // What was under the layers stays; what was on them is not shown.
    assert_eq!(at(&image, 1, 1), RED_PX);
    assert_eq!(at(&image, 9, 9), BLACK_PX);
    let image = frame(&mut r, |r| r.draw_rect(Rect::new(8.0, 8.0, 4.0, 4.0), RED));
    assert_eq!(at(&image, 9, 9), RED_PX);
}

#[test]
fn a_screen_effect_changes_what_is_under_it_and_no_more() {
    let Some(mut r) = renderer() else { return };
    let paint = values(Builtin::Flash, &[GREEN_PAINT]);
    let image = frame(&mut r, |r| {
        r.draw_rect(Rect::new(0.0, 0.0, W as f32, H as f32), RED);
        r.draw_rect(
            Rect::new(4.0, 4.0, 4.0, 4.0),
            Color::new(1.0, 0.0, 0.0, 0.5),
        );
        r.draw_screen_material(
            Rect::new(0.0, 0.0, 32.0, H as f32),
            &through(Builtin::Flash, &paint),
        );
        r.draw_rect(Rect::new(40.0, 4.0, 4.0, 4.0), BLUE);
        r.draw_rect(Rect::new(20.0, 4.0, 4.0, 4.0), BLUE);
    });
    // The left half is painted and whole (alpha 1), the right is as it
    // was, and what is drawn after the effect is over it.
    assert_eq!(at(&image, 5, 5), GREEN_PX);
    assert_eq!(at(&image, 31, 40), GREEN_PX);
    assert_eq!(at(&image, 32, 40), RED_PX);
    assert_eq!(at(&image, 41, 5), BLUE_PX);
    assert_eq!(at(&image, 21, 5), BLUE_PX);
    // Grey from red: the effect read the frame, not a blank.
    let grey = values(Builtin::Grade, &[("saturation", [0.0; 4])]);
    let image = frame(&mut r, |r| {
        r.set_clear_color(RED);
        r.draw_screen_material(
            Rect::new(-10.0, -10.0, 500.0, 500.0),
            &through(Builtin::Grade, &grey),
        );
    });
    let px = at(&image, 50, 30);
    assert!(
        px[0].abs_diff(76) <= 1 && px[0] == px[1] && px[1] == px[2],
        "{px:?}"
    );
}

#[test]
fn a_sprite_is_drawn_through_a_shader_that_reads_a_second_picture() {
    let Some(mut r) = renderer() else { return };
    let sprite = four(&mut r);
    // The sprite's four colours on the top row; under each, its swap.
    #[rustfmt::skip]
    let rows = [
        255, 0, 0, 255,      0, 255, 0, 255,  0, 0, 255, 255,  255, 255, 255, 255,
        255, 255, 255, 255,  0, 0, 255, 255,  0, 255, 0, 255,  255, 0, 0, 255,
    ];
    let palette = r
        .create_texture(&Image::from_rgba8(4, 2, rows.to_vec()).unwrap())
        .unwrap();
    r.set_texture_filter(palette, TextureFilter::Nearest);
    let swap = values(
        Builtin::PaletteSwap,
        &[("palette", [palette.raw() as f32, 4.0, 2.0, 1.0])],
    );
    let dst = Rect::new(8.0, 8.0, 16.0, 16.0);
    let image = frame(&mut r, |r| {
        r.draw_sprite_material(
            sprite,
            dst,
            None,
            WHITE,
            &through(Builtin::PaletteSwap, &swap),
        );
    });
    assert_eq!(at(&image, 10, 10), [255, 255, 255, 255], "red to white");
    assert_eq!(at(&image, 20, 10), BLUE_PX, "green to blue");
    assert_eq!(at(&image, 10, 20), GREEN_PX, "blue to green");
    assert_eq!(at(&image, 20, 20), RED_PX, "white to red");
    assert_eq!(at(&image, 6, 10), BLACK_PX);
    // A picture that is gone: the sprite as it is.
    r.destroy_texture(palette);
    let image = frame(&mut r, |r| {
        r.draw_sprite_material(
            sprite,
            dst,
            None,
            WHITE,
            &through(Builtin::PaletteSwap, &swap),
        );
    });
    assert_eq!(at(&image, 10, 10), RED_PX);
    // A line around a sprite is drawn past its box.
    let line = values(Builtin::Outline, &[GREEN_PAINT]);
    let image = frame(&mut r, |r| {
        r.draw_sprite_material(sprite, dst, None, WHITE, &through(Builtin::Outline, &line));
    });
    assert_eq!(at(&image, 10, 10), RED_PX);
    assert_eq!(at(&image, 4, 12), GREEN_PX, "left of the sprite");
    assert_eq!(at(&image, 12, 27), GREEN_PX, "under the sprite");
}

#[test]
fn a_games_own_shader_draws_and_its_mistakes_are_told_at_their_line() {
    let Some(mut r) = renderer() else { return };
    let text = "\
// Half of the picture painted, the right half left.
uniform vec4 paint = vec4(0.0, 0.0, 1.0, 1.0); // the colour
uniform bool on = true; // whether it paints at all
uniform sampler2D other; // a second picture

vec4 fragment() {
    vec4 c = pick(UV);
    if (on && LOCAL.x < 0.5) {
        c.rgb = paint.rgb * texture2D(other, vec2(0.5)).rgb;
    }
    return c;
}
";
    let code = ShaderCode::parse("shaders/half.eshader", text).unwrap();
    let id = r.create_shader(&code).expect("it compiles");
    let white = r
        .create_texture(&Image::from_rgba8(1, 1, vec![255; 4]).unwrap())
        .unwrap();
    let mut values = [[0.0; 4]; 16];
    let n = code.values(&Default::default(), &mut values);
    values[2] = [white.raw() as f32, 1.0, 1.0, 1.0];
    let whole = Rect::new(0.0, 0.0, W as f32, H as f32);
    let image = frame(&mut r, |r| {
        r.draw_rect(whole, RED);
        let half = Material {
            shader: ShaderRef::Custom(id),
            values: &values[..n],
            time: 0.0,
        };
        r.draw_screen_material(whole, &half);
    });
    assert_eq!(at(&image, 10, 10), BLUE_PX);
    assert_eq!(at(&image, 31, 40), BLUE_PX);
    assert_eq!(at(&image, 32, 40), RED_PX);
    // The same on a sprite, with the bool off: as it is.
    let sprite = four(&mut r);
    values[1] = [0.0; 4];
    let dst = Rect::new(8.0, 8.0, 16.0, 16.0);
    let image = frame(&mut r, |r| {
        let off = Material {
            shader: ShaderRef::Custom(id),
            values: &values[..n],
            time: 0.0,
        };
        r.draw_sprite_material(sprite, dst, None, WHITE, &off);
    });
    assert_eq!(at(&image, 10, 10), RED_PX);
    // Forgotten, it is drawn plainly.
    r.destroy_shader(id);
    values[1] = [1.0, 0.0, 0.0, 0.0];
    let image = frame(&mut r, |r| {
        let gone = Material {
            shader: ShaderRef::Custom(id),
            values: &values[..n],
            time: 0.0,
        };
        r.draw_sprite_material(sprite, dst, None, WHITE, &gone);
    });
    assert_eq!(at(&image, 10, 10), RED_PX);
    assert_eq!(at(&image, 20, 10), GREEN_PX);

    // A mistake on the file's fourth line is told there, and the game
    // goes on.
    let wrong = "\
uniform float k = 1.0; // how much
vec4 fragment() {
    vec4 c = pick(UV);
    return c * nothing_by_this_name;
}
";
    let code = ShaderCode::parse("shaders/wrong.eshader", wrong).unwrap();
    let error = r.create_shader(&code).expect_err("it does not compile");
    let said = error.to_string();
    assert!(said.contains("shaders/wrong.eshader:4"), "{said}");
    let image = frame(&mut r, |r| r.draw_sprite(sprite, dst, None, WHITE));
    assert_eq!(at(&image, 10, 10), RED_PX);
}

#[test]
fn a_sprite_takes_a_flash_and_an_outline() {
    let Some(mut r) = renderer() else { return };
    let sprite = four(&mut r);
    let dst = Rect::new(16.0, 16.0, 16.0, 16.0);
    let fx = SpriteFx {
        flash: Color::new(0.0, 1.0, 0.0, 1.0),
        outline: Color::new(0.0, 0.0, 1.0, 1.0),
    };
    let image = frame(&mut r, |r| r.draw_sprite_fx(sprite, dst, None, WHITE, fx));
    // Painted whole, with a line one texture pixel (8 here) around it.
    for (x, y) in [(18, 18), (30, 18), (18, 30), (30, 30)] {
        assert_eq!(at(&image, x, y), GREEN_PX, "{x},{y}");
    }
    for (x, y) in [(12, 20), (35, 20), (20, 12), (20, 35)] {
        assert_eq!(at(&image, x, y), BLUE_PX, "the line at {x},{y}");
    }
    for (x, y) in [(6, 20), (41, 20), (20, 6), (20, 41), (12, 12)] {
        assert_eq!(at(&image, x, y), BLACK_PX, "past the line at {x},{y}");
    }
    // No effect, or a blend it is not made for: the sprite as it is.
    let image = frame(&mut r, |r| {
        r.draw_sprite_fx(sprite, dst, None, WHITE, SpriteFx::NONE);
        r.set_blend(BlendMode::Add);
        r.draw_sprite_fx(sprite, Rect::new(40.0, 16.0, 16.0, 16.0), None, WHITE, fx);
    });
    assert_eq!(at(&image, 18, 18), RED_PX);
    assert_eq!(at(&image, 12, 20), BLACK_PX);
    assert_eq!(at(&image, 42, 18), RED_PX);
}

#[test]
fn a_layer_in_a_picture_keeps_the_pictures_pixels() {
    let Some(mut r) = renderer() else { return };
    let paint = values(Builtin::Flash, &[GREEN_PAINT]);
    let image = frame(&mut r, |r| {
        assert!(r.begin_picture(Picture::Canvas, 16, 12, Color::new(0.0, 0.0, 0.0, 1.0)));
        assert!(r.begin_layer(Rect::new(0.0, 0.0, 16.0, 12.0)));
        r.draw_rect(Rect::new(2.0, 2.0, 1.0, 1.0), RED);
        r.end_layer(&through(Builtin::Flash, &paint));
        r.end_picture();
        r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, W as f32, H as f32));
    });
    // One canvas pixel is a sharp 4 × 4 square of the frame.
    for (x, y) in [(8, 8), (11, 11)] {
        assert_eq!(at(&image, x, y), GREEN_PX, "{x},{y}");
    }
    for (x, y) in [(7, 8), (12, 11), (8, 7), (11, 12)] {
        assert_eq!(at(&image, x, y), BLACK_PX, "{x},{y}");
    }
    // A layer left open in the picture ends with it: the frame is the
    // frame's size again, and what follows is drawn on it.
    let image = frame(&mut r, |r| {
        assert!(r.begin_picture(Picture::Canvas, 16, 12, Color::new(0.0, 0.0, 0.0, 1.0)));
        assert!(r.begin_layer(Rect::new(0.0, 0.0, 16.0, 12.0)));
        r.draw_rect(Rect::new(2.0, 2.0, 1.0, 1.0), RED);
        r.end_picture();
        r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, W as f32, H as f32));
        r.draw_rect(Rect::new(40.0, 30.0, 4.0, 4.0), RED);
    });
    assert_eq!(at(&image, 9, 9), BLACK_PX);
    assert_eq!(at(&image, 41, 31), RED_PX);
}

/// The dark of the light tests, and what it leaves of white: its bytes.
const DARK: Color = Color::new(0.2, 0.2, 0.4, 1.0);
const DARK_PX: [u8; 4] = [51, 51, 102, 255];

/// A white light all around `center`, as strong as the picture.
fn lamp(center: Vec2, radius: f32) -> Light {
    Light {
        center,
        radius,
        color: WHITE,
        energy: 1.0,
        direction: 0.0,
        spread: std::f32::consts::TAU,
        softness: 0.0,
        shadows: false,
        blur: 0.0,
        height: LIGHT_HEIGHT,
    }
}

/// A box that stops light: `x, y, w, h`.
fn caster(x: f32, y: f32, w: f32, h: f32) -> Outlines {
    let mut out = Outlines::new();
    out.push([
        Vec2::new(x, y),
        Vec2::new(x + w, y),
        Vec2::new(x + w, y + h),
        Vec2::new(x, y + h),
    ]);
    out
}

/// Whether two pixels are the same within `by` steps a channel.
fn near(a: [u8; 4], b: [u8; 4], by: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by)
}

fn white_frame(r: &mut WgpuRenderer) {
    r.draw_rect(Rect::new(0.0, 0.0, W as f32, H as f32), WHITE);
}

#[test]
fn the_dark_covers_what_no_light_reaches_and_a_light_shows_the_rest() {
    let Some(mut r) = renderer() else { return };
    let image = frame(&mut r, |r| {
        white_frame(r);
        r.draw_lights(DARK, &[lamp(Vec2::new(20.0, 24.0), 14.0)], &[]);
        // What is drawn after the lights stays as bright as it is.
        r.draw_rect(Rect::new(60.0, 44.0, 4.0, 4.0), RED);
    });
    // Under the light the picture is as it was painted; away from it,
    // the dark's colour.
    assert_eq!(at(&image, 20, 24), [255, 255, 255, 255]);
    assert!(
        near(at(&image, 50, 24), DARK_PX, 1),
        "{:?}",
        at(&image, 50, 24)
    );
    assert!(near(at(&image, 2, 2), DARK_PX, 1));
    assert_eq!(at(&image, 62, 46), RED_PX);
    // It fades from the one to the other.
    let (inner, outer) = (at(&image, 26, 24)[0], at(&image, 31, 24)[0]);
    assert!(inner > outer && outer > DARK_PX[0], "{inner} {outer}");

    // A stronger light is bright farther out; no light at all is the
    // dark everywhere.
    let strong = frame(&mut r, |r| {
        white_frame(r);
        let mut light = lamp(Vec2::new(20.0, 24.0), 14.0);
        light.energy = 3.0;
        r.draw_lights(DARK, &[light], &[]);
    });
    assert!(at(&strong, 31, 24)[0] > outer);
    let none = frame(&mut r, |r| {
        white_frame(r);
        r.draw_lights(DARK, &[], &[]);
    });
    assert!(
        none.as_bytes()
            .chunks(4)
            .all(|p| near(p.try_into().unwrap(), DARK_PX, 1))
    );
}

#[test]
fn a_light_follows_the_camera_and_takes_its_colour() {
    let Some(mut r) = renderer() else { return };
    let image = frame(&mut r, |r| {
        white_frame(r);
        // The world twice as large, moved: (10, 12) lands on (32, 24).
        r.set_camera(Camera2d {
            offset: Vec2::new(-6.0, 0.0),
            zoom: 2.0,
        });
        let mut light = lamp(Vec2::new(10.0, 12.0), 6.0);
        light.color = Color::new(1.0, 0.0, 0.0, 1.0);
        r.draw_lights(Color::new(0.0, 0.0, 0.0, 1.0), &[light], &[]);
    });
    // Red and nothing else, all but full at its middle.
    let middle = at(&image, 32, 24);
    assert!(
        middle[0] > 235 && middle[1] == 0 && middle[2] == 0,
        "{middle:?}"
    );
    // Twelve pixels of radius, not six.
    assert!(at(&image, 40, 24)[0] > 20);
    assert_eq!(at(&image, 47, 24), BLACK_PX);
    assert_eq!(at(&image, 4, 4), BLACK_PX);
}

#[test]
fn what_casts_a_shadow_stops_a_light_and_only_that_light() {
    let Some(mut r) = renderer() else { return };
    let wall = caster(30.0, 16.0, 4.0, 16.0);
    let image = frame(&mut r, |r| {
        white_frame(r);
        let mut light = lamp(Vec2::new(16.0, 24.0), 40.0);
        light.shadows = true;
        r.draw_lights(DARK, &[light], std::slice::from_ref(&wall));
    });
    // Behind the wall, the dark; the same distance the other way and
    // off to the side, the light.
    assert!(
        near(at(&image, 44, 24), DARK_PX, 1),
        "{:?}",
        at(&image, 44, 24)
    );
    assert!(at(&image, 24, 24)[0] > 150);
    assert!(at(&image, 30, 6)[0] > DARK_PX[0] + 20);
    let lit_side = at(&image, 30, 42);

    // A light that casts none shines through.
    let through = frame(&mut r, |r| {
        white_frame(r);
        r.draw_lights(
            DARK,
            &[lamp(Vec2::new(16.0, 24.0), 40.0)],
            std::slice::from_ref(&wall),
        );
    });
    assert!(at(&through, 44, 24)[0] > DARK_PX[0] + 20);
    assert!(near(at(&through, 30, 42), lit_side, 1));

    // A second light is not stopped by the first one's shadows: it
    // lights what the wall hid.
    let two = frame(&mut r, |r| {
        white_frame(r);
        let mut first = lamp(Vec2::new(16.0, 24.0), 40.0);
        first.shadows = true;
        let second = lamp(Vec2::new(48.0, 24.0), 10.0);
        r.draw_lights(DARK, &[first, second], &[wall.clone(), Outlines::new()]);
    });
    assert_eq!(at(&two, 48, 24), [255, 255, 255, 255]);
    // Past the second light's reach the wall's shadow is still there.
    assert!(near(at(&two, 61, 24), DARK_PX, 1), "{:?}", at(&two, 61, 24));
}

#[test]
fn a_blurred_light_softens_its_shadows_edge() {
    let Some(mut r) = renderer() else { return };
    let wall = caster(28.0, 20.0, 4.0, 8.0);
    let mut draw = |blur: f32| {
        frame(&mut r, |r| {
            white_frame(r);
            let mut light = lamp(Vec2::new(12.0, 24.0), 60.0);
            light.shadows = true;
            light.blur = blur;
            r.draw_lights(DARK, &[light], std::slice::from_ref(&wall));
        })
    };
    let (hard, soft) = (draw(0.0), draw(6.0));
    // Deep in the shadow both are dark. Down a column behind the wall
    // the soft edge takes light away outside the hard one, and adds
    // none anywhere.
    assert!(near(at(&hard, 56, 24), DARK_PX, 1));
    assert!(near(at(&soft, 56, 24), DARK_PX, 1));
    let column =
        |image: &Image| -> Vec<i32> { (0..H).map(|y| i32::from(at(image, 56, y)[0])).collect() };
    let (hard, soft) = (column(&hard), column(&soft));
    assert!(
        hard.iter().zip(&soft).all(|(h, s)| *s <= h + 1),
        "{hard:?} {soft:?}"
    );
    let taken: i32 = hard.iter().zip(&soft).map(|(h, s)| h - s).sum();
    assert!(taken > 40, "{taken}");
}

#[test]
fn the_lights_are_kept_off_what_was_drawn_before_an_unlit_layers_end() {
    let Some(mut r) = renderer() else { return };
    let lights = [lamp(Vec2::new(32.0, 24.0), 20.0)];
    let image = frame(&mut r, |r| {
        // The left half is not to be lit; the right half is.
        r.draw_rect(Rect::new(0.0, 0.0, 32.0, H as f32), WHITE);
        r.draw_unlit(DARK, &lights, &[]);
        r.draw_rect(Rect::new(32.0, 0.0, 32.0, H as f32), WHITE);
        r.draw_lights(DARK, &lights, &[]);
    });
    // Right by the light: dark on the left, bright on the right.
    assert!(
        near(at(&image, 28, 24), DARK_PX, 2),
        "{:?}",
        at(&image, 28, 24)
    );
    assert!(at(&image, 35, 24)[0] > 230);
    assert!(near(at(&image, 2, 2), DARK_PX, 2));
    assert!(near(at(&image, 62, 46), DARK_PX, 1));
}

#[test]
fn lights_in_a_picture_and_under_a_clip_stay_in_their_place() {
    let Some(mut r) = renderer() else { return };
    let image = frame(&mut r, |r| {
        assert!(r.begin_picture(Picture::Canvas, 16, 12, WHITE));
        r.draw_lights(DARK, &[lamp(Vec2::new(4.0, 6.0), 4.0)], &[]);
        r.end_picture();
        r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, W as f32, H as f32));
    });
    // One canvas pixel is four of the frame's, lit as one.
    assert_eq!(at(&image, 17, 25), at(&image, 18, 26));
    assert!(at(&image, 17, 25)[0] > 200);
    assert!(near(at(&image, 50, 24), DARK_PX, 1));

    let clipped = frame(&mut r, |r| {
        white_frame(r);
        r.push_clip_rect(Rect::new(0.0, 0.0, 32.0, H as f32));
        r.draw_lights(DARK, &[], &[]);
        r.pop_clip_rect();
    });
    assert!(near(at(&clipped, 10, 10), DARK_PX, 1));
    assert_eq!(at(&clipped, 40, 10), [255, 255, 255, 255]);
}

/// A texture one pixel high, read sharp.
fn strip(r: &mut WgpuRenderer, pixels: &[[u8; 4]]) -> ember_servers::TextureId {
    let image = Image::from_rgba8(pixels.len() as u32, 1, pixels.concat()).unwrap();
    let id = r.create_texture(&image).unwrap();
    r.set_texture_filter(id, TextureFilter::Nearest);
    id
}

/// Normals leaning right and left, as a normal map's colours.
const LEANS_RIGHT: [u8; 4] = [218, 128, 218, 255];
const LEANS_LEFT: [u8; 4] = [37, 128, 218, 255];
const OPAQUE: [u8; 4] = [255; 4];
const CLEAR: [u8; 4] = [255, 255, 255, 0];

/// Where the relief tests draw their sprite, left of their light: its
/// left half shows the strip's first pixel.
const STONE: Rect = Rect::new(4.0, 16.0, 16.0, 16.0);

/// A low light in the middle of the frame, over white.
fn low_light(r: &mut WgpuRenderer) {
    let mut light = lamp(Vec2::new(32.0, 24.0), 60.0);
    light.height = 6.0;
    r.draw_lights(DARK, &[light], &[]);
}

#[test]
fn a_normal_map_is_lit_where_it_faces_the_light() {
    let Some(mut r) = renderer() else { return };
    let white = strip(&mut r, &[OPAQUE]);
    let normals = strip(&mut r, &[LEANS_RIGHT, LEANS_LEFT]);
    let image = frame(&mut r, |r| {
        white_frame(r);
        r.draw_sprite(white, STONE, None, WHITE);
        r.draw_normal_map(normals, STONE, None);
        low_light(r);
    });
    // The half that leans toward the light is as bright as the flat
    // floor the same distance the other side of it; the half that
    // leans away gets none of it, though it is nearer.
    let floor = at(&image, 55, 24);
    assert!(floor[0] > DARK_PX[0] + 100, "{floor:?}");
    assert!(
        near(at(&image, 8, 24), floor, 2),
        "{:?} {floor:?}",
        at(&image, 8, 24)
    );
    assert!(
        near(at(&image, 16, 24), DARK_PX, 2),
        "{:?}",
        at(&image, 16, 24)
    );
    // The floor around the sprite is lit flat, as with no normal map.
    assert!(near(at(&image, 12, 40), at(&image, 51, 40), 2));
}

#[test]
fn a_flipped_or_turned_sprite_turns_its_normals_with_it() {
    let Some(mut r) = renderer() else { return };
    let white = strip(&mut r, &[OPAQUE]);
    let normals = strip(&mut r, &[LEANS_RIGHT, LEANS_LEFT]);
    // Mirrored, the picture's two halves change places and each leans
    // the other way: again the left half faces the light.
    let flipped = frame(&mut r, |r| {
        white_frame(r);
        let mirrored = Some(Rect::new(2.0, 0.0, -2.0, 1.0));
        r.draw_sprite(white, STONE, None, WHITE);
        r.draw_normal_map(normals, STONE, mirrored);
        low_light(r);
    });
    let floor = at(&flipped, 55, 24);
    assert!(
        near(at(&flipped, 8, 24), floor, 2),
        "{:?}",
        at(&flipped, 8, 24)
    );
    assert!(
        near(at(&flipped, 16, 24), DARK_PX, 2),
        "{:?}",
        at(&flipped, 16, 24)
    );

    // Turned half way round about its middle: the same.
    let turned = frame(&mut r, |r| {
        white_frame(r);
        let middle = Vec2::new(12.0, 24.0);
        r.push_transform(
            Affine2::from_translation(middle)
                * Affine2::from_angle(std::f32::consts::PI)
                * Affine2::from_translation(-middle),
        );
        r.draw_sprite(white, STONE, None, WHITE);
        r.draw_normal_map(normals, STONE, None);
        r.pop_transform();
        low_light(r);
    });
    assert!(
        near(at(&turned, 8, 24), floor, 2),
        "{:?}",
        at(&turned, 8, 24)
    );
    assert!(
        near(at(&turned, 16, 24), DARK_PX, 2),
        "{:?}",
        at(&turned, 16, 24)
    );
}

#[test]
fn what_is_drawn_over_a_normal_map_is_lit_flat() {
    let Some(mut r) = renderer() else { return };
    let white = strip(&mut r, &[OPAQUE]);
    let away = strip(&mut r, &[LEANS_LEFT]);
    let image = frame(&mut r, |r| {
        white_frame(r);
        r.draw_sprite(white, STONE, None, WHITE);
        r.draw_normal_map(away, STONE, None);
        // A sprite with no normal map, then a shape, over parts of it.
        r.draw_sprite(white, Rect::new(4.0, 16.0, 16.0, 4.0), None, WHITE);
        r.draw_rect(Rect::new(4.0, 28.0, 16.0, 4.0), WHITE);
        low_light(r);
    });
    // Between the two the stone leans away from the light: dark.
    assert!(
        near(at(&image, 12, 24), DARK_PX, 2),
        "{:?}",
        at(&image, 12, 24)
    );
    // Under each, the light as the floor has it the other side.
    assert!(
        near(at(&image, 12, 18), at(&image, 51, 18), 2),
        "{:?}",
        at(&image, 12, 18)
    );
    assert!(
        near(at(&image, 12, 30), at(&image, 51, 30), 2),
        "{:?}",
        at(&image, 12, 30)
    );

    // In a blend that is not the plain one, or on a layer, a normal map
    // is not kept: the sprite is lit flat.
    let added = frame(&mut r, |r| {
        white_frame(r);
        r.set_blend(BlendMode::Add);
        r.draw_sprite(white, STONE, None, WHITE);
        r.draw_normal_map(away, STONE, None);
        r.set_blend(BlendMode::Alpha);
        low_light(r);
    });
    assert!(
        near(at(&added, 12, 24), at(&added, 51, 24), 2),
        "{:?}",
        at(&added, 12, 24)
    );
}

#[test]
fn a_normal_map_covers_only_where_its_sprite_shows() {
    let Some(mut r) = renderer() else { return };
    // The colour picture is clear in its right half; the normal map is
    // saved opaque all over, leaning away from the light.
    let half = strip(&mut r, &[OPAQUE, CLEAR]);
    let away = strip(&mut r, &[LEANS_LEFT, LEANS_LEFT]);
    let image = frame(&mut r, |r| {
        white_frame(r);
        r.draw_sprite(half, STONE, None, WHITE);
        r.draw_normal_map(away, STONE, None);
        low_light(r);
    });
    assert!(
        near(at(&image, 8, 24), DARK_PX, 2),
        "{:?}",
        at(&image, 8, 24)
    );
    assert!(
        near(at(&image, 16, 24), at(&image, 47, 24), 2),
        "{:?}",
        at(&image, 16, 24)
    );

    // The relief is the frame's: the next frame, with no normal map,
    // is lit flat everywhere.
    let next = frame(&mut r, |r| {
        white_frame(r);
        r.draw_sprite(half, STONE, None, WHITE);
        low_light(r);
    });
    assert!(
        near(at(&next, 8, 24), at(&next, 55, 24), 3),
        "{:?}",
        at(&next, 8, 24)
    );
}

#[test]
fn a_shadow_falls_on_a_normal_map_too() {
    let Some(mut r) = renderer() else { return };
    let white = strip(&mut r, &[OPAQUE]);
    let toward = strip(&mut r, &[LEANS_RIGHT]);
    let wall = caster(24.0, 20.0, 2.0, 4.0);
    let image = frame(&mut r, |r| {
        white_frame(r);
        r.draw_sprite(white, STONE, None, WHITE);
        r.draw_normal_map(toward, STONE, None);
        let mut light = lamp(Vec2::new(32.0, 24.0), 60.0);
        light.height = 6.0;
        light.shadows = true;
        r.draw_lights(DARK, &[light], std::slice::from_ref(&wall));
    });
    // Behind the wall the stone is in the dark; below the shadow it
    // faces the light and has all of it.
    assert!(
        near(at(&image, 10, 20), DARK_PX, 2),
        "{:?}",
        at(&image, 10, 20)
    );
    assert!(
        near(at(&image, 10, 30), at(&image, 53, 30), 2),
        "{:?}",
        at(&image, 10, 30)
    );
}

/// Not a check: prints what a small frame costs. `cargo test --release
/// -p ember-render-wgpu -- --ignored --nocapture a_small_frame`.
#[test]
#[ignore = "prints timings"]
fn a_small_frame_costs() {
    let Some(mut r) = renderer() else { return };
    let mut time = |wait: bool, n: u32| {
        let start = std::time::Instant::now();
        for _ in 0..n {
            r.begin_frame(Rect::new(0.0, 0.0, W as f32, H as f32));
            for i in 0..10 {
                r.draw_rect(Rect::new(i as f32 * 5.0, 4.0, 4.0, 4.0), RED);
            }
            r.end_frame();
            if wait {
                r.wait_for_gpu();
            }
        }
        start.elapsed().as_secs_f64() * 1e6 / f64::from(n)
    };
    time(true, 200);
    println!("a frame, submitted: {:.0} us", time(false, 2000));
    println!("a frame, GPU done:  {:.0} us", time(true, 2000));
}

/// Not a check: prints what the renderer alone spends on many sprites,
/// queued and then sent. `cargo test --release -p ember-render-wgpu --
/// --ignored --nocapture many_sprites`.
#[test]
#[ignore = "prints timings"]
fn many_sprites_cost() {
    let Some(mut r) = renderer() else { return };
    let tex = four(&mut r);
    for count in [10_000u32, 50_000] {
        let mut queued = 0.0;
        let mut sent = 0.0;
        let frames = 60;
        for n in 0..frames + 10 {
            let start = std::time::Instant::now();
            r.begin_frame(Rect::new(0.0, 0.0, W as f32, H as f32));
            for i in 0..count {
                let x = (i % 60) as f32;
                let y = (i / 60 % 30) as f32;
                r.draw_sprite(tex, Rect::new(x, y, 4.0, 4.0), None, WHITE);
            }
            let mid = std::time::Instant::now();
            r.end_frame();
            let end = std::time::Instant::now();
            r.wait_for_gpu();
            // The first frames grow the buffers: not counted.
            if n >= 10 {
                queued += (mid - start).as_secs_f64();
                sent += (end - mid).as_secs_f64();
            }
        }
        println!(
            "{count} sprites: queued in {:.2} ms, placed and sent in {:.2} ms",
            queued * 1e3 / f64::from(frames),
            sent * 1e3 / f64::from(frames)
        );
    }
}

/// Wider than any GPU takes.
const TOO_WIDE: u32 = 1 << 17;

#[test]
fn a_picture_larger_than_the_gpu_takes_is_an_error() {
    let Some(mut r) = renderer() else { return };
    for (w, h) in [(TOO_WIDE, 1), (1, TOO_WIDE)] {
        let e = r.create_texture(&Image::new(w, h)).unwrap_err().to_string();
        assert!(e.contains(&format!("{w}x{h}")), "{e}");
    }
    let e = WgpuRenderer::offscreen(TOO_WIDE, 1).err().expect("no room");
    assert!(e.contains(&format!("{TOO_WIDE}x1")), "{e}");
    // The renderer goes on.
    let tex = four(&mut r);
    let p = frame(&mut r, |r| {
        r.draw_sprite(tex, Rect::new(4.0, 4.0, 16.0, 16.0), None, WHITE)
    });
    assert_eq!(at(&p, 5, 5), RED_PX);
}

#[test]
fn a_high_canvas_is_shown_when_its_grown_copy_would_not_fit() {
    let Some(mut r) = renderer() else { return };
    // Half the largest height a GPU here takes; a GPU that takes less
    // refuses the canvas, and there is nothing to see.
    let p = frame(&mut r, |r| {
        if r.begin_picture(Picture::Canvas, 4, 8192, BLUE) {
            r.end_picture();
            // Two and a half times as wide: grown by 3 it is 24576 high.
            r.draw_picture(Picture::Canvas, Rect::new(0.0, 0.0, 10.0, 20480.0));
        } else {
            r.draw_rect(Rect::new(0.0, 0.0, 10.0, 48.0), BLUE);
        }
    });
    assert_eq!(at(&p, 5, 20), [0, 0, 255, 255]);
}

#[test]
fn a_clip_with_no_end_reaches_the_edge() {
    let Some(mut r) = renderer() else { return };
    let p = frame(&mut r, |r| {
        r.push_clip_rect(Rect::new(10.0, 4.0, f32::MAX, f32::MAX));
        r.draw_rect(Rect::new(0.0, 0.0, W as f32, H as f32), RED);
        r.pop_clip_rect();
    });
    assert_eq!(at(&p, 10, 4), RED_PX);
    assert_eq!(at(&p, W - 1, H - 1), RED_PX);
    assert_eq!(at(&p, 9, 4), BLACK_PX);
    assert_eq!(at(&p, 10, 3), BLACK_PX);
}

/// ADR-154: a batch of dots looks as the same sprites one by one do, in
/// the order given, through the node's place and among other draws.
#[test]
fn dots_are_sprites_in_one_batch() {
    let Some(mut r) = renderer() else { return };
    let bytes = [RED_PX, [255; 4], [255; 4], [0, 255, 0, 255]].concat();
    let picture = Image::from_rgba8(2, 2, bytes).unwrap();
    let texture = r.create_texture(&picture).unwrap();
    let dots = [
        Circle::new(Vec2::new(10.0, 10.0), 6.0, WHITE),
        Circle::new(Vec2::new(14.0, 12.0), 6.0, Color::new(1.0, 1.0, 1.0, 0.5)),
        Circle::new(Vec2::new(40.0, 30.0), 3.0, BLUE),
    ];
    let place = Affine2::from_angle_translation(0.3, Vec2::new(6.0, -2.0));
    for model in [None, Some(place)] {
        let mut shot = |batch: bool| {
            let image = frame(&mut r, |r| {
                r.draw_rect(Rect::new(0.0, 0.0, 30.0, 30.0), GREEN);
                if let Some(m) = model {
                    r.push_transform(m);
                }
                if batch {
                    r.draw_dots(texture, &dots);
                } else {
                    for d in dots {
                        let at = d.center - Vec2::splat(d.radius);
                        let side = d.radius * 2.0;
                        let dst = Rect::new(at.x, at.y, side, side);
                        r.draw_sprite(texture, dst, None, d.color);
                    }
                }
                if model.is_some() {
                    r.pop_transform();
                }
                r.draw_rect(Rect::new(12.0, 0.0, 4.0, 48.0), BLUE);
            });
            image.as_bytes().to_vec()
        };
        assert!(shot(true) == shot(false), "with {model:?}");
    }
}
