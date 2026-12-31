//! Firewood that was laid down: it keeps its colours, falls as it burns, and
//! a fire of it lives by itself.

use ember_matter::{mats::*, *};

const SECOND: usize = 60;
const W: usize = 192;
const H: usize = 128;
const DRY: f32 = 0.0;
const GREEN: f32 = 0.4;

/// Cold everywhere, soil from row 80 down, with a hole 40 wide and 10 deep.
fn yard(snow: i32) -> World {
    let mut g = World::new(W, H, 7, -8.0);
    g.set_heat_every(4);
    g.set_water_speed(4.0);
    g.set_fire_speed(3.0);
    g.fill_rect(1, 80, 190, 47, stuff("soil").unwrap());
    if snow > 0 {
        g.fill_rect(1, 80 - snow, 190, snow, stuff("snow").unwrap());
    }
    g
}
fn hole(g: &mut World) {
    g.fill_rect(76, 60, 40, 30, stuff("air").unwrap());
}
/// A piece from `a` to `b`, `thick` pixels.
fn piece(g: &mut World, a: [f32; 2], b: [f32; 2], thick: f32, water: f32) {
    laid(g, a, b, thick, water, 0.7);
}
fn bark(g: &mut World, a: [f32; 2], b: [f32; 2]) {
    laid(g, a, b, 1.6, DRY, 0.25);
}
fn laid(g: &mut World, a: [f32; 2], b: [f32; 2], thick: f32, water: f32, fuel: f32) {
    let log = Log {
        colour: [200, 170, 120],
        water,
        fuel,
    };
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = (dx * dx + dy * dy).sqrt();
    for y in 1..H as i32 {
        for x in 1..W as i32 {
            let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
            let along = (px * dx + py * dy) / long;
            let off = (px * dy - py * dx) / long;
            if (0.0..long).contains(&along) && off.abs() * 2.0 < thick {
                g.lay_wood(x, y, log);
            }
        }
    }
}
fn show(g: &World, y0: usize, y1: usize) {
    for y in y0..y1 {
        let line: String = (66..126)
            .map(|x| {
                let c = &g.cells[y * W + x];
                match c.mat {
                    AIR => ' ',
                    SMOKE => '~',
                    STEAM => '\'',
                    FIRE => '^',
                    SOIL => '.',
                    WOOD => '#',
                    CHAR => 'c',
                    EMBER => '*',
                    ASH => ',',
                    WATER => 'w',
                    ICE => 'i',
                    _ => 's',
                }
            })
            .collect();
        println!("{line}");
    }
}
fn counts(g: &World) -> [usize; 7] {
    [WOOD, EMBER, CHAR, FIRE, SMOKE, STEAM, WATER].map(|m| g.count(m))
}
fn seconds(g: &mut World, n: usize) {
    (0..n * SECOND).for_each(|_| g.step());
}
/// As he lays it: strips of bark in a loose heap, then sticks, then wood.
fn stack(g: &mut World, floor: f32, water: f32) {
    for (x, y, d) in [
        (88.0, 1.0, 0.0),
        (92.0, 3.0, 2.0),
        (86.0, 5.0, -2.0),
        (91.0, 7.0, 1.0),
    ] {
        bark(g, [x, floor - y], [x + 14.0, floor - y - d]);
    }
    seconds(g, 1);
    for (a, b) in [(84.0, 96.0), (108.0, 96.0), (88.0, 100.0), (104.0, 92.0)] {
        piece(g, [a, floor - 1.0], [b, floor - 16.0], 2.0, water);
    }
    piece(g, [84.0, floor - 20.0], [108.0, floor - 20.0], 6.0, water);
    seconds(g, 1);
}
/// One spark on the highest bark.
fn spark(g: &mut World, floor: f32) {
    let lit = (0..14).any(|i| g.spark(97.0, floor - 12.0 + i as f32, 1.0) > 0);
    assert!(lit, "nothing takes the spark");
}
/// A fire in the hole, or on this much snow.
fn fire(snow: Option<i32>, water: f32) -> (World, f32) {
    let mut g = yard(snow.unwrap_or(6));
    let floor = snow.map_or(90.0, |s| 80.0 - s as f32);
    if snow.is_none() {
        hole(&mut g);
    }
    stack(&mut g, floor, water);
    (g, floor)
}

#[test]
#[ignore]
fn look() {
    for (name, snow, water, blows) in [
        ("dug, left alone", None, DRY, 0),
        ("dug, blown on", None, DRY, 12),
        ("dug, green, left alone", None, GREEN, 0),
        ("dug, green, blown on", None, GREEN, 30),
        ("snow, left alone", Some(12), DRY, 0),
        ("snow, blown on", Some(12), DRY, 12),
    ] {
        let (mut g, floor) = fire(snow, water);
        spark(&mut g, floor);
        println!("== {name}: wood ember char flame smoke steam water");
        for s in 0..=300 {
            if [0, 2, 5, 10, 20, 30, 40, 60, 90, 120, 160, 200, 250, 300].contains(&s) {
                println!("{s} s {:?}", counts(&g));
                if std::env::var("SHOW").is_ok() && [0, 10, 30, 60].contains(&s) {
                    show(&g, floor as usize - 26, floor as usize + 6);
                }
            }
            for _ in 0..SECOND {
                if s < blows {
                    g.blow(97.0, floor - 5.0, 9.0, 0.7);
                }
                g.step();
            }
        }
    }
}

#[test]
fn a_piece_falls_as_one_and_keeps_its_colours() {
    let mut g = yard(0);
    piece(&mut g, [80.0, 60.0], [104.0, 60.0], 6.0, DRY);
    let mut before = vec![0; W * H];
    g.draw(&mut before, &mut Vec::new());
    seconds(&mut g, 2);
    let mut after = before.clone();
    g.draw(&mut after, &mut Vec::new());
    let at = |y: usize, x: usize| y * W + x;
    let down = 80 - 63;
    for y in 57..63 {
        for x in 80..104 {
            assert_eq!(g.cells[at(y + down, x)].mat, WOOD, "{x} {y}");
            assert_eq!(before[at(y, x)], after[at(y + down, x)]);
        }
    }
    assert_eq!(after[at(78, 90)], 0xff78_aac8);
}

#[test]
fn what_is_beside_it_does_not_hold_it() {
    // In a hole just as wide as it is, in hard frozen ground.
    let mut g = yard(0);
    g.fill_rect(80, 80, 24, 20, stuff("air").unwrap());
    piece(&mut g, [80.0, 83.0], [104.0, 83.0], 6.0, DRY);
    seconds(&mut g, 2);
    assert_eq!(g.cells[99 * W + 90].mat, WOOD);
}

#[test]
fn built_wood_stays() {
    let mut g = yard(0);
    g.fill_rect(80, 40, 20, 4, stuff("dry wood").unwrap());
    seconds(&mut g, 2);
    assert_eq!(g.cells[41 * W + 90].mat, WOOD);
}

#[test]
fn laid_wood_is_saved_with_its_colours() {
    let mut g = yard(4);
    piece(&mut g, [80.0, 70.0], [104.0, 70.0], 6.0, GREEN);
    seconds(&mut g, 2);
    let edits = g.edits();
    assert!(edits.is_sound());
    let mut back = World::new(W, H, 7, -8.0);
    assert!(back.set_edits(&edits));
    let of = |g: &World| -> Vec<(u8, u16)> { g.cells.iter().map(|c| (c.mat, c.mass)).collect() };
    assert_eq!(of(&g), of(&back));
    let (mut a, mut b) = (vec![0; W * H], vec![0; W * H]);
    g.redraw();
    g.draw(&mut a, &mut Vec::new());
    back.redraw();
    back.draw(&mut b, &mut Vec::new());
    let wood = |p: &usize| g.cells[*p].mat == WOOD;
    assert!((0..W * H).filter(wood).all(|p| a[p] == b[p]));
}

/// The wood that is left after so many seconds, blown on at first or not.
fn left(snow: Option<i32>, water: f32, blows: usize, s: usize) -> [usize; 7] {
    let (mut g, floor) = fire(snow, water);
    spark(&mut g, floor);
    for t in 0..s * SECOND {
        if t < blows * SECOND {
            g.blow(97.0, floor - 5.0, 9.0, 0.7);
        }
        g.step();
    }
    counts(&g)
}

#[test]
fn a_dry_fire_in_a_hole_burns_by_itself() {
    let half = left(None, DRY, 0, 60);
    assert!((100..220).contains(&half[0]) && half[1] > 50, "{half:?}");
    let end = left(None, DRY, 0, 300);
    assert!(end[0] < 10 && end[1] == 0, "{end:?}");
}

#[test]
fn a_breath_brings_the_flame_up() {
    let (still, blown) = (left(None, DRY, 0, 10), left(None, DRY, 10, 10));
    assert!(blown[1] > still[1] * 3, "{still:?} blown on: {blown:?}");
}

#[test]
fn green_wood_smokes_and_goes_out() {
    for blows in [0, 30] {
        let [wood, ember, ..] = left(None, GREEN, blows, 240);
        assert!(wood > 180 && ember == 0, "{wood} {ember}");
    }
}

#[test]
fn a_fire_on_snow_leaves_char_in_a_pool() {
    let (snow, soil) = (left(Some(12), DRY, 0, 250), left(None, DRY, 0, 250));
    assert!(snow[2] > 30 && snow[6] > 60, "{snow:?}");
    assert!(soil[2] < 20 && soil[6] < 30, "{soil:?}");
}

#[test]
fn a_log_takes_no_spark_and_a_lone_ember_goes_out() {
    let mut g = yard(0);
    piece(&mut g, [80.0, 77.0], [104.0, 77.0], 6.0, DRY);
    let all = g.count(WOOD);
    assert_eq!(g.spark(92.0, 74.0, 3.0), 0);
    let top = &mut g.cells[74 * W + 92];
    (top.mat, top.h) = (EMBER, 650.0);
    top.mass += 700;
    g.mark(92, 74);
    seconds(&mut g, 60);
    assert_eq!(g.count(EMBER), 0);
    assert!(g.count(WOOD) > all * 9 / 10, "{} of {all}", g.count(WOOD));
}
