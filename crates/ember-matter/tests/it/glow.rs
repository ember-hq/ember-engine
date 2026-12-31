//! What glows, and the snow's marks in the picture.

use ember_matter::{Glow, SNOW_BODY, SNOW_LIT, World, mats::*, stuff};

fn put(g: &mut World, x: i32, y: i32, w: i32, h: i32, name: &str) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}

fn glows(g: &World, most: usize) -> Vec<Glow> {
    let mut out = Vec::new();
    g.glows(most, &mut out);
    out
}

fn yard() -> World {
    let mut g = World::new(384, 128, 7, -8.0);
    g.set_heat_every(4);
    put(&mut g, 1, 100, 382, 27, "stone");
    g
}

#[test]
fn a_fire_glows_where_its_embers_are() {
    let mut g = yard();
    g.step();
    assert!(glows(&g, 4).is_empty(), "no fire, no glow");
    // Over the border of two blocks, and still one fire.
    put(&mut g, 54, 96, 20, 4, "ember");
    put(&mut g, 300, 98, 4, 2, "ember");
    for _ in 0..8 {
        g.step();
    }
    let two = glows(&g, 4);
    assert_eq!(two.len(), 2, "{two:?}");
    assert!((two[0].at[0] - 64.0).abs() < 4.0, "{two:?}");
    assert!((two[0].at[1] - 97.0).abs() < 6.0, "{two:?}");
    assert!((two[0].half - 10.0).abs() < 1.5, "{two:?}");
    assert!((two[1].at[0] - 302.0).abs() < 4.0, "{two:?}");
    assert!(two[0].weight > two[1].weight, "the brightest first");
    assert_eq!(glows(&g, 1).len(), 1, "no more than asked");
}

#[test]
fn a_fire_that_is_gone_glows_no_more() {
    let mut g = yard();
    put(&mut g, 100, 96, 12, 4, "ember");
    for _ in 0..8 {
        g.step();
    }
    assert_eq!(glows(&g, 4).len(), 1);
    g.dig_circle(106.0, 98.0, 12.0, true);
    for _ in 0..600 {
        g.step();
    }
    assert!(glows(&g, 4).is_empty(), "{:?}", glows(&g, 4));
}

/// The shader finds snow by its alpha: nothing else may have it.
#[test]
fn only_snow_and_ice_have_the_marks_of_snow() {
    let mut g = yard();
    put(&mut g, 10, 85, 60, 15, "snow");
    put(&mut g, 80, 90, 30, 10, "ice");
    put(&mut g, 200, 96, 24, 4, "ember");
    put(&mut g, 200, 90, 24, 6, "fresh wood");
    put(&mut g, 240, 96, 20, 4, "water");
    let (mut pixels, mut changed) = (vec![0u32; 384 * 128], Vec::new());
    let (mut lit, mut body, mut gas) = (0, 0, 0);
    for t in 0..900 {
        g.step();
        g.draw(&mut pixels, &mut changed);
        if t % 90 != 0 {
            continue;
        }
        for (c, v) in g.cells.iter().zip(&pixels) {
            let alpha = (v >> 24) as u8;
            let snow = matches!(c.mat, SNOW | PACKED | ICE);
            assert_eq!(
                snow,
                alpha == SNOW_LIT || alpha == SNOW_BODY,
                "{c:?} {alpha}"
            );
            lit += (alpha == SNOW_LIT) as u32;
            body += (alpha == SNOW_BODY) as u32;
            gas += matches!(c.mat, SMOKE | STEAM | FIRE) as u32;
        }
    }
    assert!(lit > 500 && body > lit && gas > 100, "{lit} {body} {gas}");
}
