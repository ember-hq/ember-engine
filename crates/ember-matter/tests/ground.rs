//! The ground: frost in layers, soil that slumps, heaps and lies in layers.

use ember_matter::{mats::*, *};

const SECOND: usize = 60;

fn world(w: usize, h: usize, air: f32) -> World {
    let mut g = World::new(w, h, 7, air);
    g.set_heat_every(4);
    g.set_water_speed(4.0);
    g.set_fire_speed(3.0);
    g
}
fn run(g: &mut World, ticks: usize) {
    for _ in 0..ticks {
        g.step();
    }
}
/// Steps until nothing moves; how long it took.
fn rest(g: &mut World) -> usize {
    for t in 0..240 * SECOND {
        if g.still() {
            return t;
        }
        g.step();
    }
    panic!("it never comes to rest");
}
fn put(g: &mut World, x: i32, y: i32, w: i32, h: i32, name: &str) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}
fn name(g: &World, x: i32, y: i32) -> &'static str {
    g.look(x, y).unwrap().name
}
/// Pixels of frozen soil a column, near the middle.
fn frost(g: &World) -> f32 {
    let all = (40..80)
        .flat_map(|x| (1..g.h as i32 - 1).map(move |y| (x, y)))
        .filter(|&(x, y)| name(g, x, y) == "frozen soil")
        .count();
    all as f32 / 40.0
}
fn mats(g: &World) -> Vec<u8> {
    g.cells.iter().map(|c| c.mat).collect()
}
/// The steepest the top stands over 10 pixels, as rise over run.
fn steepest(g: &World, from: i32, to: i32) -> f32 {
    let top = |x| g.surface(x).unwrap() as f32;
    (from..to)
        .map(|x| (top(x) - top(x + 10)).abs() / 10.0)
        .fold(0.0, f32::max)
}

#[test]
fn frost_is_a_layer_and_warm_earth_is_under_it() {
    let mut g = world(128, 128, -8.0);
    g.set_ground(Some(4.0), 12.0);
    put(&mut g, 1, 40, 126, 87, "soil");
    assert!((10.0..13.0).contains(&frost(&g)), "{}", frost(&g));
    assert_eq!(name(&g, 60, 41), "frozen soil");
    assert_eq!(name(&g, 60, 80), "soil");
    assert!((3.0..=4.0).contains(&g.look(60, 100).unwrap().degrees));
    // As before without it: frozen to the bottom.
    let mut g = world(128, 128, -8.0);
    put(&mut g, 1, 40, 126, 87, "soil");
    assert_eq!(frost(&g), 87.0);
}

/// Whichever part of the ground a script puts first.
#[test]
fn the_frost_does_not_depend_on_the_order_of_the_layers() {
    let fill = |parts: &[(i32, i32, &str)]| {
        let mut g = world(128, 128, -8.0);
        g.set_ground(Some(4.0), 12.0);
        for &(y, h, name) in parts {
            put(&mut g, 1, y, 126, h, name);
        }
        g.hash()
    };
    let parts = [(40, 6, "turf"), (46, 20, "clay"), (66, 61, "gravel")];
    let back: Vec<_> = parts.iter().rev().copied().collect();
    assert_eq!(fill(&parts), fill(&back));
}

/// Four clear nights with their days: bare ground freezes deeper, ground
/// under half a metre of snow hardly. A warm day thaws the top.
#[test]
fn frost_grows_on_cold_nights_and_slower_under_snow() {
    let nights = |snow: i32| {
        let mut g = world(128, 128, -6.0);
        g.set_ground(Some(4.0), 8.0);
        put(&mut g, 1, 40, 126, 87, "soil");
        put(&mut g, 1, 40 - snow, 126, snow, "snow");
        let (before, water) = (frost(&g), g.water());
        for _ in 0..4 {
            g.set_ambient(-18.0);
            g.sky = -60.0;
            run(&mut g, 216 * SECOND);
            g.set_ambient(-6.0);
            g.sky = 150.0;
            run(&mut g, 144 * SECOND);
        }
        assert_eq!(g.water(), water);
        (g, before)
    };
    let (mut bare, before) = nights(0);
    let (covered, _) = nights(12);
    let (open, under) = (frost(&bare) - before, frost(&covered) - before);
    println!("bare {open} deeper, under snow {under}");
    assert!((3.0..12.0).contains(&open), "{open}");
    assert!(under < open / 3.0, "{under}");
    bare.set_ambient(4.0);
    bare.sky = 400.0;
    run(&mut bare, 144 * SECOND);
    assert_eq!(name(&bare, 60, 41), "soil", "the top thawed");
    assert_eq!(name(&bare, 60, 48), "frozen soil", "not all of it");
}

/// The water in soil holds its heat back at 0 degrees, both ways.
#[test]
fn damp_soil_takes_and_gives_latent_heat() {
    // Ticks until all of a slab turned.
    let turn = |water: u16, from: f32, air: f32, to: &str| {
        let mut g = world(64, 64, air);
        let soil = Stuff {
            mass: water,
            degrees: Some(from),
            ..stuff("soil").unwrap()
        };
        g.fill_rect(1, 59, 62, 4, soil);
        let mut n = 0;
        while (59..63).any(|y| name(&g, 30, y) != to) {
            g.step();
            n += 1;
            assert!(n < 400_000);
        }
        n
    };
    for (from, air, to) in [(3.0, -10.0, "frozen soil"), (-3.0, 10.0, "soil")] {
        let (dry, damp) = (turn(64, from, air, to), turn(240, from, air, to));
        println!("to {to}: drier {dry}, damper {damp}");
        assert!(damp > dry * 2, "{damp} against {dry}");
    }
}

#[test]
fn ground_with_a_gradient_sleeps() {
    let mut g = world(256, 128, -8.0);
    g.set_ground(Some(4.0), 12.0);
    put(&mut g, 1, 40, 254, 87, "soil");
    g.layer_soil(0, 256);
    put(&mut g, 1, 32, 254, 8, "snow");
    let mut n = 0;
    while !g.asleep() {
        g.step();
        n += 1;
        assert!(n < 300 * SECOND, "it stays awake");
    }
    println!("asleep after {n} ticks");
    let warm = g.look(60, 126).unwrap().degrees - g.look(60, 40).unwrap().degrees;
    assert!(warm > 5.0, "the gradient is there: {warm}");
    let before = g.hash();
    g.step();
    assert_eq!((g.stats.visited, g.stats.heated), (0, 0));
    assert_eq!(g.hash(), before);
}

/// Hills, steps and a cliff: put thawed they stay; thawed by the sun, flat
/// ground stays too.
#[test]
fn undisturbed_ground_does_not_move() {
    let mut g = world(192, 128, 5.0);
    for x in 1..191 {
        let top = if x > 120 { 40 } else { 80 + (x / 9) % 3 };
        put(&mut g, x, top, 1, 127 - top, "soil");
    }
    g.layer_soil(0, 192);
    let before = mats(&g);
    run(&mut g, 20 * SECOND);
    assert!(before == mats(&g), "a thawed cliff stands");

    let mut g = world(192, 128, -6.0);
    g.set_ground(Some(4.0), 10.0);
    put(&mut g, 1, 60, 190, 67, "soil");
    let before = mats(&g);
    g.set_ambient(8.0);
    g.sky = 400.0;
    run(&mut g, 200 * SECOND);
    assert_eq!(name(&g, 60, 61), "soil", "it thawed");
    assert!(before == mats(&g), "and stayed");
}

/// A trench with straight sides, 30 deep.
fn trench(air: f32, name: &str) -> World {
    let mut g = world(256, 128, air);
    put(&mut g, 1, 60, 254, 67, name);
    for y in 0..8 {
        for x in 0..4 {
            g.dig_circle(118.0 + x as f32 * 6.0, 62.0 + y as f32 * 4.0, 5.0, true);
        }
    }
    g
}

#[test]
fn a_thawed_side_slumps_and_a_frozen_one_holds() {
    let mut g = trench(5.0, "soil");
    let (start, soil) = (g.water(), g.count(SOIL));
    rest(&mut g);
    let slope = steepest(&g, 60, 180);
    println!("soil stands at {slope}");
    assert!((0.65..=0.85).contains(&slope), "33 to 40 degrees: {slope}");
    assert_eq!((g.water(), g.count(SOIL)), (start, soil));

    let mut g = trench(-6.0, "soil");
    let before = mats(&g);
    run(&mut g, 30 * SECOND);
    assert!(before == mats(&g), "frozen, it stands");
    // The sides a pick cut in the frost come down when they thaw.
    g.set_ambient(12.0);
    g.sky = 600.0;
    run(&mut g, 300 * SECOND);
    let slope = steepest(&g, 60, 180);
    assert!(slope < 1.5 && before != mats(&g), "{slope}");
}

#[test]
fn wet_mud_lies_flatter_than_soil() {
    let mut g = trench(5.0, "mud");
    let start = g.water();
    rest(&mut g);
    let slope = steepest(&g, 60, 180);
    println!("mud stands at {slope}");
    assert!((0.2..0.55).contains(&slope), "{slope}");
    assert_eq!(g.water(), start);
}

/// Soil over a cave: a moment, then it comes down; a mouse's hole stays.
#[test]
fn a_small_overhang_holds_a_moment() {
    let mut g = world(192, 128, 5.0);
    put(&mut g, 1, 50, 190, 77, "soil");
    let roof = |g: &World| g.surface(100).unwrap();
    for x in 0..5 {
        g.dig_circle(90.0 + 5.0 * x as f32, 70.0, 6.0, false);
    }
    // A hole of 2 pixels nobody dug: put there.
    put(&mut g, 40, 80, 2, 2, "air");
    run(&mut g, 5);
    assert_eq!(roof(&g), 50, "still there");
    rest(&mut g);
    assert!(roof(&g) > 53, "it came down: {}", roof(&g));
    assert_eq!(name(&g, 40, 80), "air", "the small hole holds");
}

#[test]
fn dug_soil_can_be_poured_into_a_heap() {
    for air in [6.0, -10.0] {
        let mut g = world(256, 128, air);
        g.set_ground(Some(4.0), 6.0);
        put(&mut g, 1, 90, 254, 37, "soil");
        let mut dug = 0;
        for _ in 0..12 {
            dug += g.dig_circle(40.0, 100.0, 9.0, true)[SOIL as usize];
            run(&mut g, 60);
        }
        let mut left = dug as i32;
        while left > 0 {
            let poured = g.pour_circle(180.0, 30.0, 3.0, stuff("soil").unwrap());
            left -= poured as i32;
            run(&mut g, 6);
        }
        rest(&mut g);
        let slope = steepest(&g, 140, 210);
        let high = 90 - g.surface(180).unwrap();
        println!("at {air}: {dug} pixels make a heap {high} high, slope {slope}");
        assert!(high >= 8, "{high}");
        assert!((0.5..=0.9).contains(&slope), "{slope}");
        // Snow lies on it, and it holds a boot.
        let y = g.surface(180).unwrap();
        put(&mut g, 170, y as i32 - 12, 20, 3, "snow");
        rest(&mut g);
        assert_eq!(g.cells[g.surface(180).unwrap() * 256 + 180].mat, SNOW);
        assert!(g.cast([180.5, 20.0], [180.5, 100.0]).is_some());
    }
}

/// Soil in the air holds nobody up; a boot packs the loose soil under it.
#[test]
fn loose_soil_under_a_boot() {
    let mut g = world(128, 128, 5.0);
    put(&mut g, 1, 90, 126, 37, "stone");
    g.pour_circle(60.0, 40.0, 4.0, stuff("soil").unwrap());
    assert!(g.cast([60.5, 20.0], [60.5, 60.0]).is_none(), "it falls");
    let mut found = Vec::new();
    g.footings(32, 32, 32, &mut found);
    assert!(found.is_empty(), "{found:?}");
    rest(&mut g);
    g.footings(32, 64, 32, &mut found);
    assert!(!found.is_empty());
    let y = g.surface(60).unwrap();
    let before = mats(&g);
    g.tread(56.0, 64.0, y as f32);
    assert!(before == mats(&g), "packing does not move the foot");
    // Firm now: with the stone gone from under it, it holds a moment.
    let below = |g: &World| g.cells[y * 128 + 60].mat;
    put(&mut g, 60, y as i32 + 1, 1, 1, "air");
    g.step();
    assert_eq!(below(&g), SOIL);
}

#[test]
fn loose_soil_sinks_in_water() {
    let mut g = world(96, 96, 6.0);
    put(&mut g, 1, 80, 94, 15, "stone");
    put(&mut g, 20, 50, 2, 30, "stone");
    put(&mut g, 70, 50, 2, 30, "stone");
    put(&mut g, 22, 60, 48, 20, "water");
    g.pour_circle(45.0, 50.0, 3.0, stuff("clay").unwrap());
    let start = g.water();
    run(&mut g, 20 * SECOND);
    let deepest = (22..70)
        .flat_map(|x| (50..80).map(move |y| (x, y)))
        .filter(|&(x, y)| g.look(x, y).unwrap().layer.is_some())
        .map(|(_, y)| y)
        .min()
        .unwrap();
    assert!(deepest > 72, "all of it lies on the bottom: {deepest}");
    assert_eq!(g.water(), start);
}

#[test]
fn soil_lies_in_layers_and_keeps_them() {
    let mut g = world(256, 128, 5.0);
    put(&mut g, 1, 40, 254, 87, "soil");
    assert!(g.layer_soil(0, 256) > 20_000);
    let layer = |x: i32, y: i32| g.look(x, y).unwrap().layer;
    assert_eq!(layer(60, 40), Some("turf"));
    assert_eq!(layer(60, 50), Some("earth"));
    let share = |y: i32, what| (1..255).filter(|&x| layer(x, y) == Some(what)).count();
    assert!(share(34 + 36, "clay") > 200, "{}", share(70, "clay"));
    assert!(share(110, "gravel") > 150);
    let stones = g.count(STONE) - (256 * 2 + 128 * 2 - 4 - 1);
    assert!((100..4000).contains(&stones), "{stones} pixels of stone");
    // Clay that is poured is clay where it comes to lie.
    let mut g = world(96, 96, 5.0);
    g.pour_circle(48.0, 40.0, 4.0, stuff("clay").unwrap());
    rest(&mut g);
    let y = g.surface(48).unwrap() as i32;
    assert_eq!(g.look(48, y).unwrap().layer, Some("clay"));
}

/// Told apart at a glance: frozen soil is paler, wet soil darker.
#[test]
fn frozen_soil_is_paler_and_wet_soil_darker() {
    let light = |air: f32, water: u16| {
        let mut g = world(64, 64, air);
        let soil = Stuff {
            mass: water,
            ..stuff("soil").unwrap()
        };
        g.fill_rect(1, 20, 62, 43, soil);
        let (mut pixels, mut rects) = (vec![0u32; 64 * 64], Vec::new());
        g.redraw();
        g.draw(&mut pixels, &mut rects);
        let part = &pixels[30 * 64..50 * 64];
        let sum: u32 = part
            .iter()
            .map(|p| (p & 255) + (p >> 8 & 255) + (p >> 16 & 255))
            .sum();
        sum as f32 / part.len() as f32 / 3.0
    };
    let (thawed, frozen, wet) = (light(5.0, 120), light(-5.0, 120), light(5.0, 380));
    println!("thawed {thawed}, frozen {frozen}, wet {wet}");
    assert!(frozen > thawed * 1.3 && wet < thawed * 0.8);
}

/// Stones of the ground and frozen crumbs come down with the soil under them;
/// what a script built of stone, and a frozen crust, stay.
#[test]
fn nothing_small_hangs_in_the_air() {
    let mut g = world(192, 128, -6.0);
    g.set_ground(Some(4.0), 10.0);
    put(&mut g, 1, 40, 190, 87, "soil");
    g.layer_soil(0, 192);
    put(&mut g, 10, 20, 30, 3, "stone");
    let stones = g.count(STONE);
    for x in 0..12 {
        g.dig_circle(70.0 + x as f32 * 5.0, 66.0, 7.0, false);
    }
    run(&mut g, 90 * SECOND);
    assert_eq!(g.count(STONE), stones);
    assert_eq!(name(&g, 20, 21), "stone", "a built slab stays");
    assert_eq!(name(&g, 100, 42), "frozen soil", "the crust is a bridge");
    assert!(open(g.cells[56 * 192 + 100].mat), "over a cave");
    // Anything with nothing at all beside, under and over it.
    for y in 24..120 {
        for x in 2..190 {
            let p = y * 192 + x;
            let alone = [p - 1, p + 1, p - 192, p + 192]
                .iter()
                .all(|&q| open(g.cells[q].mat));
            assert!(
                open(g.cells[p].mat) || !alone,
                "{x}, {y}: {}",
                name(&g, x as i32, y as i32)
            );
        }
    }
}

/// What is drawn part by part is the whole picture, while a pit slumps and
/// the frost goes and comes.
#[test]
fn the_picture_of_the_ground_is_never_stale() {
    let mut g = world(128, 96, -6.0);
    g.set_ground(Some(4.0), 10.0);
    put(&mut g, 1, 40, 126, 55, "soil");
    g.layer_soil(0, 128);
    let (mut kept, mut rects) = (vec![0u32; 128 * 96], Vec::new());
    g.redraw();
    for t in 0..6000 {
        match t {
            100 => drop(g.dig_circle(60.0, 50.0, 12.0, true)),
            400 => drop(g.pour_circle(90.0, 20.0, 5.0, stuff("water").unwrap())),
            1500 => {
                g.sky = 500.0;
                g.set_ambient(9.0);
            }
            4000 => {
                g.sky = -60.0;
                g.set_ambient(-18.0);
            }
            _ => {}
        }
        g.step();
        g.draw(&mut kept, &mut rects);
        if t % 40 == 0 {
            let mut whole = vec![0u32; 128 * 96];
            g.redraw();
            g.draw(&mut whole, &mut rects);
            assert!(kept == whole, "tick {t}");
        }
    }
}
