//! The ground a body stands on: which matter holds, how steps become slopes,
//! and prints that never move the foot that makes them.

use ember_matter::{Footing, World, mats::*, stuff};

const W: usize = 128;
const H: usize = 96;

fn world() -> World {
    let mut g = World::new(W, H, 3, -8.0);
    put(&mut g, "soil", 1, 60, 126, 35);
    g
}

fn put(g: &mut World, name: &str, x: i32, y: i32, w: i32, h: i32) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}

/// Every piece of the world, in boxes of 32.
fn ground(g: &World) -> Vec<Footing> {
    let (mut all, mut some) = (Vec::new(), Vec::new());
    for y in (0..H).step_by(32) {
        for x in (0..W).step_by(32) {
            g.footings(x, y, 32, &mut some);
            all.append(&mut some);
        }
    }
    all
}

/// Where a point falling down column `x` lands.
fn floor(g: &World, x: f32) -> f32 {
    ground(g)
        .iter()
        .filter(|p| p.x0 <= x && x <= p.x1)
        .map(|p| p.top[0] + (p.top[1] - p.top[0]) * (x - p.x0) / (p.x1 - p.x0))
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn what_lies_holds_and_the_rest_does_not() {
    for (name, top) in [
        ("soil", 50.0),
        ("mud", 50.0),
        ("stone", 50.0),
        ("dry wood", 50.0),
        ("char", 50.0),
        ("ember", 50.0),
        ("ice", 50.0),
        ("packed snow", 50.0),
        // Settled snow gives a pixel, fresh snow three.
        ("snow", 51.0),
        ("fresh snow", 53.0),
        ("water", 60.0),
        ("ash", 60.0),
        ("smoke", 60.0),
        ("steam", 60.0),
        ("flame", 60.0),
        ("air", 60.0),
    ] {
        let mut g = world();
        put(&mut g, name, 1, 50, 126, 10);
        assert_eq!(floor(&g, 64.0), top, "{name}");
    }
}

#[test]
fn snow_in_the_air_does_not_hold() {
    let mut g = world();
    put(&mut g, "fresh snow", 60, 20, 1, 1);
    put(&mut g, "snow", 64, 20, 8, 6);
    assert_eq!(floor(&g, 60.5), 60.0);
    assert_eq!(floor(&g, 68.0), 60.0);
    // On a roof it does.
    put(&mut g, "dry wood", 60, 26, 16, 2);
    assert_eq!(floor(&g, 68.0), 21.0);
}

#[test]
fn small_steps_are_slopes_and_high_ones_walls() {
    let mut g = world();
    put(&mut g, "soil", 40, 59, 80, 1);
    put(&mut g, "soil", 60, 56, 60, 3);
    put(&mut g, "soil", 90, 52, 30, 4);
    let mut last = floor(&g, 20.0);
    assert_eq!(last, 60.0);
    for i in 0..60 {
        let y = floor(&g, 20.5 + i as f32);
        assert!((last - y).abs() < 0.6, "a jump at {i}: {last} to {y}");
        last = y;
    }
    assert_eq!(last, 56.0);
    // Four pixels are a wall, open on its low side only.
    let wall: Vec<_> = ground(&g)
        .into_iter()
        .filter(|p| p.x0 == 90.0 && p.top[0] == 52.0)
        .collect();
    assert_eq!(wall.len(), 1);
    assert!(!wall[0].joined[0]);
    // And the floor before it goes on into it.
    assert!(
        ground(&g)
            .iter()
            .any(|p| p.x1 == 90.0 && p.top[1] == 56.0 && p.joined[1])
    );
}

/// A room of 40 x `high` in the soil at row `y`: the piece right of it, in the
/// box from row 64.
fn beside_a_room(y: i32, high: i32) -> Footing {
    let mut g = World::new(W, 192, 3, -8.0);
    put(&mut g, "soil", 1, 10, 126, 181);
    put(&mut g, "air", 40, y, 40, high);
    let mut some = Vec::new();
    g.footings(64, 64, 32, &mut some);
    let wall = some.iter().find(|p| p.x0 == 80.0);
    *wall.expect("a piece begins at the wall")
}

#[test]
fn a_side_is_open_where_nothing_is_beside_it() {
    // Under a roof the ground goes on beside it, but only down to there.
    let cave = beside_a_room(74, 60);
    assert!(
        cave.joined == [true; 2] && cave.under == [74.0, 112.0],
        "{cave:?}"
    );
    // A hidden top, over a floor that is higher than the box.
    let foot = beside_a_room(20, 34);
    assert!(foot.top[0] < 54.0 && !foot.joined[0], "{foot:?}");
}

#[test]
fn flat_ground_is_few_pieces() {
    let g = world();
    let n = ground(&g).len();
    // Four boxes wide, two rows of ground, and the frame of stone.
    assert!(n <= 16, "{n} pieces");
}

#[test]
fn a_print_never_moves_the_foot_and_keeps_the_water() {
    for (name, deep) in [("fresh snow", 3), ("snow", 1), ("packed snow", 0)] {
        let mut g = world();
        put(&mut g, name, 1, 50, 126, 10);
        let (before, water) = (floor(&g, 64.0), g.water());
        let pressed = g.tread(58.0, 70.0, before);
        assert_eq!(pressed, 12 * deep, "{name}");
        assert_eq!(floor(&g, 64.0), before, "{name}");
        assert_eq!(g.water(), water);
        assert_eq!(g.tread(58.0, 70.0, before), 0, "{name}: once is enough");
        assert_eq!(
            g.count(PACKED) as u32 - 12 * deep,
            if deep == 0 { 1260 } else { 0 }
        );
    }
}

#[test]
fn a_foot_in_the_air_or_under_a_roof_presses_only_its_own_snow() {
    let mut g = world();
    put(&mut g, "fresh snow", 1, 50, 126, 10);
    put(&mut g, "dry wood", 40, 30, 40, 2);
    put(&mut g, "fresh snow", 40, 24, 40, 6);
    assert_eq!(g.tread(58.0, 70.0, 45.0), 0, "in the air");
    assert!(g.tread(58.0, 70.0, 53.0) > 0);
    assert_eq!(g.look(64, 24).unwrap().name, "fresh snow", "on the roof");
    assert_eq!(g.look(64, 52).unwrap().name, "air");
    assert_eq!(g.look(64, 53).unwrap().name, "packed snow");
}

#[test]
fn what_falls_on_a_print_does_not_lift_the_foot() {
    let mut g = world();
    put(&mut g, "snow", 1, 50, 126, 10);
    let at = floor(&g, 64.0);
    g.tread(58.0, 70.0, at);
    put(&mut g, "fresh snow", 58, 50, 12, 1);
    assert_eq!(floor(&g, 64.0), at);
    assert_eq!(g.tread(58.0, 70.0, at), 12);
    assert_eq!(floor(&g, 64.0), at);
}

#[test]
fn a_line_meets_the_first_pixel_that_holds() {
    let mut g = world();
    put(&mut g, "water", 1, 50, 126, 10);
    put(&mut g, "fresh snow", 64, 20, 1, 1);
    let hit = g.cast([64.5, 5.0], [64.5, 85.0]).unwrap();
    assert!((5.0 + 80.0 * hit.t - 60.0).abs() < 1e-3, "{hit:?}");
    assert_eq!(hit.normal, [0.0, -1.0]);
    // Sideways into a wall.
    put(&mut g, "stone", 90, 30, 5, 30);
    let hit = g.cast([20.0, 40.0], [120.0, 42.0]).unwrap();
    assert!((20.0 + 100.0 * hit.t - 90.0).abs() < 1e-3, "{hit:?}");
    assert_eq!(hit.normal, [-1.0, 0.0]);
    assert!(g.cast([20.0, 40.0], [80.0, 42.0]).is_none(), "too short");
    // From outside the world, and past it.
    let hit = g.cast([64.5, -50.0], [64.5, 90.0]).unwrap();
    assert!((-50.0 + 140.0 * hit.t - 60.0).abs() < 1e-3, "{hit:?}");
    assert!(g.cast([-20.0, -5.0], [200.0, -5.0]).is_none());
    // From inside.
    assert_eq!(g.cast([64.0, 70.0], [64.0, 90.0]).unwrap().t, 0.0);
}

#[test]
fn matter_at_rest_says_nothing_changed() {
    let mut g = world();
    put(&mut g, "snow", 1, 50, 126, 10);
    let mut parts = Vec::new();
    g.changed(&mut parts);
    assert!(!parts.is_empty());
    for _ in 0..600 {
        g.step();
    }
    g.changed(&mut parts);
    g.step();
    g.changed(&mut parts);
    assert!(parts.is_empty(), "{parts:?}");
    g.tread(20.0, 30.0, 51.0);
    g.changed(&mut parts);
    assert_eq!(parts.len(), 1);
}
