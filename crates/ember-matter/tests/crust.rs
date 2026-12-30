//! A thin frozen crust over soft earth: what hangs from it falls with it, and
//! what stands on the ground holds it up.

use ember_matter::{mats::*, *};

const SECOND: usize = 60;
const W: usize = 256;
const H: usize = 192;
/// The top of the ground.
const TOP: i32 = 60;

/// A yard in a frost of about 9 pixels over thawed earth.
fn yard() -> World {
    let mut g = World::new(W, H, 7, -6.0);
    g.set_heat_every(4);
    g.set_water_speed(4.0);
    g.set_fire_speed(3.0);
    g.set_ground(Some(4.0), 10.0);
    g.fill_rect(1, TOP, 254, 131, stuff("soil").unwrap());
    g.layer_soil(0, W as i32);
    run(&mut g, 60);
    g
}
fn run(g: &mut World, steps: usize) {
    for _ in 0..steps {
        g.step();
    }
}
fn frozen(g: &World, x: i32, y: i32) -> bool {
    g.look(x, y).unwrap().name == "frozen soil"
}
/// The rows of frozen soil in column `x` that are over each other from the
/// top one.
fn crust(g: &World, x: i32) -> (i32, i32) {
    let y0 = (1..190).find(|&y| frozen(g, x, y)).unwrap();
    (
        y0,
        (y0..190).take_while(|&y| frozen(g, x, y)).count() as i32,
    )
}
fn earth(g: &World) -> usize {
    g.count(SOIL) + g.count(STONE)
}
/// Trenches of 14 beside columns 107 to 152, and a gap of 18 under row 84,
/// dug as with a spade. `pillar`: so many columns under it are left.
fn dig(g: &mut World, pillar: i32) {
    for y in (TOP..95).step_by(4) {
        g.dig_circle(100.0, y as f32, 7.0, true);
        g.dig_circle(160.0, y as f32, 7.0, true);
    }
    for x in (100i32..=160).step_by(4) {
        let left = pillar > 0 && (x - 130).abs() <= pillar / 2 + 9;
        if !left {
            g.dig_circle(x as f32, 94.0, 9.0, true);
        }
    }
}

#[test]
fn a_crust_falls_with_the_soft_earth_that_hangs_from_it() {
    let mut g = yard();
    let (top, thick) = crust(&g, 130);
    assert!(top == TOP && (6..13).contains(&thick), "{top} {thick}");
    dig(&mut g, 0);
    let was = earth(&g);
    run(&mut g, 12);
    let now = crust(&g, 130).0;
    assert!(now > TOP, "it falls at once");
    // In one piece with what hangs under it.
    let under = now + thick + 5;
    assert_eq!(g.look(130, under).unwrap().name, "soil");
    run(&mut g, 60);
    let (top, _) = crust(&g, 130);
    assert!((TOP + 14..TOP + 30).contains(&top), "it is down: {top}");
    run(&mut g, 60 * SECOND);
    let ends = [110, 130, 148].map(|x| crust(&g, x).0);
    assert!(ends.iter().all(|&t| (t - ends[1]).abs() < 4), "{ends:?}");
    assert_eq!(earth(&g), was, "none is lost");
}

/// A pillar holds it for as long as it stands; without it, it falls.
#[test]
fn a_pillar_of_soft_earth_holds_a_crust() {
    let mut g = yard();
    dig(&mut g, 12);
    run(&mut g, 60);
    assert_eq!(crust(&g, 130).0, TOP, "it stands on the pillar");
    g.fill_rect(107, 86, 46, 14, stuff("air").unwrap());
    run(&mut g, 40);
    assert!(crust(&g, 130).0 > TOP + 5);
}

/// A crust over a cave in soft earth is a bridge, and what hangs from it
/// crumbles as it did.
#[test]
fn a_bridge_of_crust_stays_and_its_soft_roof_crumbles() {
    let mut g = yard();
    for x in (90..=170).step_by(4) {
        g.dig_circle(x as f32, 100.0, 9.0, true);
    }
    run(&mut g, 90 * SECOND);
    for x in 80..180 {
        assert!(frozen(&g, x, TOP + 2), "{x}");
    }
    assert!(
        open(g.cells[(TOP as usize + 16) * W + 130].mat),
        "over a cave"
    );
}

/// Without frost it is no lump, whatever stones are in it.
#[test]
fn soft_earth_alone_slumps_as_it_did() {
    let mut g = World::new(W, H, 7, 6.0);
    g.set_heat_every(4);
    g.set_ground(Some(6.0), 10.0);
    g.fill_rect(1, TOP, 254, 131, stuff("soil").unwrap());
    g.layer_soil(0, W as i32);
    dig(&mut g, 0);
    let top = |g: &World| g.surface(130).unwrap() as i32;
    run(&mut g, 30);
    assert_eq!(top(&g), TOP, "it does not fall in one piece");
    run(&mut g, 60 * SECOND);
    assert!(top(&g) > TOP + 10, "it crumbled: {}", top(&g));
}

/// It lands on a peak: that is pressed aside, into the gaps.
#[test]
fn a_lump_beds_in_on_a_peak_of_soft_earth() {
    for hard in [false, true] {
        let mut g = World::new(W, H, 7, -6.0);
        g.set_heat_every(4);
        g.fill_rect(1, 120, 254, 71, stuff("stone").unwrap());
        let mut soft = stuff("clay").unwrap();
        soft.degrees = (!hard).then_some(8.0);
        // A peak of 5 rows, one in four of its lump's columns.
        g.fill_rect(120, 115, 12, 5, soft);
        g.fill_rect(100, 80, 50, 10, stuff("soil").unwrap());
        let was = earth(&g);
        run(&mut g, 3 * SECOND);
        let (top, _) = crust(&g, 104);
        let low = if hard { 105 } else { 108 };
        assert!(top == low || !hard && top > low, "{hard}: {top}");
        assert_eq!(earth(&g), was);
    }
}

/// Frozen ground under thawed earth, as in spring: the earth over it, that
/// still joins the bank, does not hold it.
#[test]
fn soft_earth_over_a_lump_does_not_hold_it() {
    let mut g = World::new(W, H, 7, -6.0);
    g.set_heat_every(4);
    g.fill_rect(1, 60, 254, 131, stuff("soil").unwrap());
    let soft = Stuff {
        degrees: Some(8.0),
        ..stuff("soil").unwrap()
    };
    g.fill_rect(60, 60, 100, 8, soft);
    g.fill_rect(90, 68, 40, 50, stuff("air").unwrap());
    g.fill_rect(95, 68, 30, 20, stuff("clay").unwrap());
    run(&mut g, 90);
    let clay = |y: i32| g.look(110, y).unwrap().layer == Some("clay");
    assert!(!clay(80) && clay(117) && clay(98), "it is down");
}
