//! What the wgpu renderer puts on the pixels, drawn to a picture with
//! no window. On a machine with no graphics adapter at all the tests
//! say so and pass: there is nothing to draw with. `EMBER_WGPU_REQUIRED=1`
//! makes that a failure instead (CI's picture job, which installs a
//! software adapter).

use ember_core::math::Rect;
use ember_core::{Color, Image};
use ember_render_wgpu::{Wgpu, WgpuRenderer};
use ember_servers::{
    Backend, BlendMode, Camera2d, Circle, RenderFeature, RenderingServer, TextureFilter,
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
    for later in [
        RenderFeature::Pictures,
        RenderFeature::Lights,
        RenderFeature::Shadows,
        RenderFeature::CustomShaders,
    ] {
        assert!(!r.supports(later), "{later:?}");
    }
    assert_eq!(r.pixel_density(), 1.0);
    assert!(!r.adapter().is_empty());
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
