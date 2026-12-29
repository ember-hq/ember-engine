//! The rules a game was promised (ADR-153): each one seen in a small world.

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
fn put(g: &mut World, x: i32, y: i32, w: i32, h: i32, name: &str) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}
/// Water in, water out: what is there and what left is what was there and
/// what came.
fn kept(g: &World, start: u64) {
    assert_eq!(g.water() + g.steam_out, start + g.snow_in);
}

#[test]
fn every_name_is_known() {
    for name in NAMES {
        assert!(stuff(name).is_some(), "{name}");
    }
    assert!(stuff("cheese").is_none());
}

/// A night is 216 s. A cold one makes ice 2 pixels thick, a cloudy one 1.
#[test]
fn a_night_freezes_two_pixels() {
    for (air, thick) in [(-18.0, 2), (-8.0, 1)] {
        let mut g = world(96, 64, air);
        // Ground near zero, so it freezes from the top only.
        let soil = Stuff {
            degrees: Some(-1.0),
            ..stuff("soil").unwrap()
        };
        g.fill_rect(1, 36, 94, 27, soil);
        put(&mut g, 16, 36, 64, 2, "air");
        put(&mut g, 16, 38, 64, 12, "water");
        let start = g.water();
        run(&mut g, 216 * SECOND);
        let ice = (24..72)
            .map(|x| {
                (30..50)
                    .filter(|&y| g.look(x, y).unwrap().name == "ice")
                    .count()
            })
            .sum::<usize>();
        assert_eq!((ice as f32 / 48.0).round() as i32, thick, "at {air}");
        kept(&g, start);
    }
}

/// The light of a warm day (144 s, +4) takes a few of the yard's 20 pixels.
#[test]
fn a_warm_day_leaves_most_of_the_snow() {
    let mut g = world(96, 64, 4.0);
    put(&mut g, 1, 50, 94, 13, "soil");
    put(&mut g, 1, 30, 94, 20, "snow");
    g.sky = 400.0;
    let (start, before) = (g.water(), g.count(SNOW));
    run(&mut g, 144 * SECOND);
    let left = g.count(SNOW) as f32 / before as f32 * 20.0;
    println!("{left:.1} of 20 pixels left");
    assert!((14.0..19.5).contains(&left), "{left}");
    kept(&g, start);
}

#[test]
fn fresh_snow_sinks_to_less_than_half_in_a_day() {
    let mut g = world(96, 64, -6.0);
    put(&mut g, 1, 30, 94, 20, "fresh snow");
    put(&mut g, 1, 50, 94, 13, "stone");
    let start = g.water();
    run(&mut g, 360 * SECOND);
    let high = g.count(SNOW) as f32 / 94.0;
    println!("{high:.1} of 20 pixels high");
    assert!((8.0..10.0).contains(&high), "{high}");
    kept(&g, start);
}

/// The steepest a poured heap stands, over 10 pixels: snow 38 degrees, ash
/// 40, and then it is still.
#[test]
fn heaps_stand_at_their_own_slope() {
    for (name, most) in [("snow", 0.85), ("ash", 0.9)] {
        let mut g = world(256, 128, -8.0);
        put(&mut g, 1, 120, 254, 7, "stone");
        for _ in 0..200 {
            g.pour_circle(128.0, 20.0, 2.5, stuff(name).unwrap());
            run(&mut g, 4);
        }
        run(&mut g, 60 * SECOND);
        assert!(g.still(), "{name} comes to rest");
        let top = |x: i32| g.surface(x).unwrap() as f32;
        let mut steepest = 0.0f32;
        for x in 60..186 {
            steepest = steepest.max((top(x) - top(x + 10)).abs() / 10.0);
        }
        println!("{name}: {steepest}");
        assert!(steepest <= most && steepest >= 0.6, "{name}: {steepest}");
    }
}

#[test]
fn tracks_left_on_a_warm_day_are_ice_in_the_morning() {
    let mut g = world(96, 64, 4.0);
    put(&mut g, 1, 50, 94, 13, "soil");
    put(&mut g, 1, 42, 94, 8, "snow");
    for _ in 0..3 {
        g.press_down(40, 12);
    }
    g.sky = 400.0;
    run(&mut g, 40 * SECOND);
    let wet =
        (40..52).any(|x| (30..50).any(|y| matches!(g.look(x, y).unwrap().name, "slush" | "water")));
    assert!(wet, "the track is wet by dusk");
    g.set_ambient(-18.0);
    g.sky = -60.0;
    run(&mut g, 216 * SECOND);
    let icy = (40..52)
        .filter(|&x| (30..50).any(|y| g.look(x, y).unwrap().name == "ice"))
        .count();
    assert!(icy >= 6, "{icy} of 12 columns");
}

#[test]
fn thawed_soil_drinks_and_frozen_soil_does_not() {
    for (air, drinks) in [(6.0, true), (-10.0, false)] {
        let mut g = world(64, 64, air);
        put(&mut g, 1, 40, 62, 23, "soil");
        put(&mut g, 20, 38, 20, 2, "water");
        let start = g.water();
        let damp = g.look(30, 45).unwrap().water;
        run(&mut g, 10 * SECOND);
        let mud = (20..40).any(|x| (40..60).any(|y| g.look(x, y).unwrap().water > damp));
        assert_eq!(mud, drinks, "at {air}");
        kept(&g, start);
    }
}

/// A bucket on cold snow sinks in; what the cold cannot freeze runs through
/// to the stone. None of it is lost.
#[test]
fn cold_snow_drinks_water() {
    let mut g = world(96, 64, -8.0);
    put(&mut g, 1, 50, 94, 13, "stone");
    put(&mut g, 1, 30, 94, 20, "snow");
    put(&mut g, 40, 26, 16, 3, "water");
    let start = g.water();
    run(&mut g, 30 * SECOND);
    for x in 1..95 {
        let y = g.surface(x).unwrap() as i32;
        assert_ne!(g.look(x, y).unwrap().name, "water", "a puddle on top, {x}");
    }
    let deep = (30..50).any(|y| g.look(48, y).unwrap().water > 0.4);
    assert!(deep, "it is in the snow");
    kept(&g, start);
}

/// A low sun melts nothing at -6; the same sun does at +4.
#[test]
fn a_weak_sun_melts_nothing_in_a_frost() {
    for (air, melts) in [(-6.0, false), (4.0, true)] {
        let mut g = world(96, 64, air);
        put(&mut g, 1, 50, 94, 13, "stone");
        put(&mut g, 1, 40, 94, 10, "snow");
        g.sky = 150.0;
        run(&mut g, 60 * SECOND);
        let wet = (1..95).any(|x| (30..50).any(|y| g.look(x, y).unwrap().melted > 0.0));
        assert_eq!(wet, melts, "at {air}");
    }
}

#[test]
fn ice_floats() {
    let mut g = world(64, 64, 1.0);
    put(&mut g, 20, 30, 20, 20, "water");
    put(&mut g, 19, 30, 1, 21, "stone");
    put(&mut g, 40, 30, 1, 21, "stone");
    put(&mut g, 19, 50, 22, 1, "stone");
    put(&mut g, 30, 46, 1, 1, "ice");
    run(&mut g, 2 * SECOND);
    assert!(
        (28..34).any(|y| (20..40).any(|x| g.look(x, y).unwrap().name == "ice")),
        "it came up"
    );
}

/// A fire: logs with gaps over a bed of embers.
fn fire(g: &mut World, log: &str) {
    put(g, 1, 70, 126, 25, "stone");
    put(g, 48, 66, 32, 4, "ember");
    put(g, 50, 61, 4, 5, "dry wood");
    put(g, 74, 61, 4, 5, "dry wood");
    put(g, 48, 57, 32, 4, log);
}

#[test]
fn a_wet_log_steams_and_catches_later() {
    let mut caught = Vec::new();
    for log in ["dry wood", "fresh wood"] {
        let mut g = world(128, 96, -6.0);
        fire(&mut g, log);
        let (mut at, mut steamed) = (None, false);
        for t in 0..240 * SECOND {
            g.step();
            steamed |= g.count(STEAM) > 0;
            if at.is_none()
                && (48..80).any(|x| (57..61).any(|y| g.look(x, y).unwrap().name == "ember"))
            {
                at = Some(t as f32 / 60.0);
                break;
            }
        }
        println!("{log}: caught after {at:?} s, steam {steamed}");
        assert_eq!(steamed, log == "fresh wood");
        caught.push(at.expect("it catches"));
    }
    assert!(caught[1] > caught[0] * 1.5, "{caught:?}");
}

#[test]
fn water_puts_embers_out_and_char_lights_again() {
    let mut g = world(128, 96, -6.0);
    put(&mut g, 1, 70, 126, 25, "stone");
    put(&mut g, 48, 66, 32, 4, "ember");
    run(&mut g, SECOND);
    let before = g.count(EMBER);
    for i in 0..12 {
        g.pour_circle(50.0 + i as f32 * 2.5, 40.0, 3.0, stuff("water").unwrap());
        run(&mut g, 10);
    }
    run(&mut g, 5 * SECOND);
    println!(
        "{before} embers, {} after, {} char",
        g.count(EMBER),
        g.count(CHAR)
    );
    assert!(g.count(CHAR) > 20 && g.count(EMBER) < before * 3 / 4);

    let mut g = world(128, 96, -6.0);
    fire(&mut g, "char");
    run(&mut g, 60 * SECOND);
    assert!(
        (48..80).any(|x| (57..61).any(|y| g.look(x, y).is_some_and(|l| l.name != "char"))),
        "char lights"
    );
}

#[test]
fn buried_embers_last_longer() {
    let left = |cover: bool| {
        let mut g = world(64, 64, -6.0);
        put(&mut g, 1, 50, 62, 13, "stone");
        put(&mut g, 28, 46, 8, 4, "ember");
        if cover {
            put(&mut g, 20, 38, 24, 8, "ash");
            put(&mut g, 20, 46, 8, 4, "ash");
            put(&mut g, 36, 46, 8, 4, "ash");
        }
        g.set_fire_speed(2.0);
        run(&mut g, 100 * SECOND);
        g.count(EMBER)
    };
    let (open, buried) = (left(false), left(true));
    println!("open {open}, buried {buried} of 32");
    assert!(buried > open + 6);
}

#[test]
fn steam_leaves_frost_on_cold_wood_and_loses_no_water() {
    let mut g = world(64, 64, -12.0);
    put(&mut g, 10, 20, 44, 3, "dry wood");
    put(&mut g, 20, 28, 24, 6, "steam");
    let start = g.water();
    run(&mut g, 4 * SECOND);
    assert!(
        (10..54).any(|x| g.cells[22 * 64 + x].life > 0),
        "frost under the board"
    );
    kept(&g, start);
    g.set_ambient(8.0);
    run(&mut g, 60 * SECOND);
    assert!(
        (10..54).all(|x| g.cells[22 * 64 + x].life == 0),
        "gone when warm"
    );
    kept(&g, start);
}

#[test]
fn digging_takes_what_is_loose() {
    let mut g = world(64, 64, -6.0);
    put(&mut g, 1, 40, 62, 23, "soil");
    put(&mut g, 1, 30, 62, 10, "snow");
    let out = g.dig_circle(30.0, 40.0, 5.0, false);
    assert!(
        out[SNOW as usize] > 20 && out[SOIL as usize] == 0,
        "frozen soil stays"
    );
    let out = g.dig_circle(30.0, 40.0, 5.0, true);
    assert!(out[SOIL as usize] > 20);
}

#[test]
fn few_uploads_cover_every_change() {
    let mut g = world(780, 360, -8.0);
    put(&mut g, 1, 300, 778, 59, "soil");
    put(&mut g, 1, 285, 778, 15, "snow");
    g.flakes = 9;
    g.wind = 120;
    let mut now = vec![0u32; 780 * 360];
    let mut sent = now.clone();
    let mut rects = Vec::new();
    for _ in 0..300 {
        g.step();
        g.draw(&mut now, &mut rects);
        merge(&mut rects);
        assert!(rects.len() <= 8, "{} uploads", rects.len());
        for r in &rects {
            for y in r.y0 as usize..=r.y1 as usize {
                let row = y * 780 + r.x0 as usize..=y * 780 + r.x1 as usize;
                sent[row.clone()].copy_from_slice(&now[row]);
            }
        }
        assert!(sent == now);
    }
}

/// The picture kept up part by part is the one drawn whole. Flames and
/// embers flicker by the clock, so only the others are compared.
#[test]
fn the_picture_is_never_stale() {
    let mut g = world(192, 128, -6.0);
    let (mut kept, mut rects) = (vec![0u32; 192 * 128], Vec::new());
    let check = |g: &mut World, kept: &mut Vec<u32>, rects: &mut Vec<Rect>, when: &str| {
        g.draw(kept, rects);
        let mut whole = vec![0u32; 192 * 128];
        g.redraw();
        g.draw(&mut whole, rects);
        for (p, c) in g.cells.iter().enumerate() {
            if !matches!(c.mat, FIRE | EMBER) {
                let at = (p % 192, p / 192, MATS[c.mat as usize].name);
                assert_eq!(kept[p], whole[p], "{when}, {at:?}");
            }
        }
        *kept = whole;
    };
    g.redraw();
    put(&mut g, 1, 100, 190, 27, "soil");
    put(&mut g, 1, 88, 60, 12, "snow");
    put(&mut g, 100, 96, 30, 4, "ember");
    put(&mut g, 100, 90, 30, 4, "fresh wood");
    check(&mut g, &mut kept, &mut rects, "just put");
    g.press_down(20, 8);
    g.dig_circle(50.0, 92.0, 4.0, false);
    check(&mut g, &mut kept, &mut rects, "just pressed and dug");
    g.pour_circle(150.0, 40.0, 6.0, stuff("water").unwrap());
    for t in 0..3000 {
        if t == 1500 {
            (g.sky, g.flakes) = (400.0, 1);
            g.set_ambient(8.0);
        }
        g.step();
        if t % 50 == 0 {
            check(&mut g, &mut kept, &mut rects, &format!("tick {t}"));
        } else {
            g.draw(&mut kept, &mut rects);
        }
    }
}
