//! What is cut free falls in one piece, whatever its size.

use ember_matter::{mats::*, *};

const SECOND: usize = 60;
const W: usize = 256;
const H: usize = 192;

/// Cold everywhere, with firm frozen soil from row 100 down.
fn frozen() -> World {
    let mut g = empty();
    put(&mut g, 1, 100, 254, 91, "soil");
    g
}
fn empty() -> World {
    let mut g = World::new(W, H, 7, -8.0);
    g.set_heat_every(4);
    g.set_water_speed(4.0);
    g.set_fire_speed(3.0);
    g
}
fn put(g: &mut World, x: i32, y: i32, w: i32, h: i32, name: &str) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}
fn dig(g: &mut World, x: i32, y: i32, w: i32, h: i32) {
    g.fill_rect(x, y, w, h, stuff("air").unwrap());
}
fn run(g: &mut World, ticks: usize) {
    for _ in 0..ticks {
        g.step();
    }
}
/// Steps until nothing moves.
fn rest(g: &mut World) -> usize {
    for t in 0..120 * SECOND {
        if g.still() {
            return t;
        }
        g.step();
    }
    panic!("it never comes to rest");
}
/// The pixels of a material in a box: how many, and x0, y0, x1, y1.
fn of(g: &World, name: &str, at: [i32; 4]) -> (usize, [i32; 4]) {
    let mut b = [i32::MAX, i32::MAX, 0, 0];
    let mut n = 0;
    for y in at[1]..at[1] + at[3] {
        for x in at[0]..at[0] + at[2] {
            if g.look(x, y)
                .is_some_and(|l| l.name == name || l.layer == Some(name))
            {
                n += 1;
                b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
    }
    (n, b)
}
const ALL: [i32; 4] = [1, 1, 254, 190];
fn water(g: &World) -> u64 {
    let wet = |c: &&Cell| matches!(c.mat, SNOW | PACKED | ICE | WATER | STEAM);
    g.cells.iter().filter(wet).map(|c| c.mass as u64).sum()
}

fn warm(g: &mut World, x: usize, y: usize, w: usize, h: usize) {
    for y in y..y + h {
        for x in x..x + w {
            g.cells[y * W + x].h += 4.0;
            g.mark(x, y);
        }
    }
}

/// A pit in frozen ground with a lump of clay (so that it can be told from the
/// rest) that hangs in it by one side, 10 pixels over the floor.
fn pit(w: i32, h: i32) -> World {
    let mut g = frozen();
    dig(&mut g, 40, 100, w + 30, h + 10);
    put(&mut g, 40, 100, w, h, "clay");
    g
}

#[test]
fn a_lump_of_any_size_falls_when_its_last_side_is_cut() {
    for (w, h) in [(10, 6), (40, 20), (100, 50), (160, 60)] {
        let mut g = pit(w, h);
        run(&mut g, 2 * SECOND);
        let was = (w * h) as usize;
        let here = [40, 100, 39 + w, 99 + h];
        assert_eq!(of(&g, "clay", ALL), (was, here), "held on one side");
        dig(&mut g, 38, 100, 2, h + 10);
        run(&mut g, 8);
        let (n, now) = of(&g, "clay", ALL);
        assert_eq!(n, was);
        assert!(now[1] > 100 && now[1] < 110, "it falls: {now:?}");
        assert_eq!(now[3] - now[1], h - 1, "in one piece");
        rest(&mut g);
        assert_eq!(of(&g, "clay", ALL).1, [40, 110, 39 + w, 109 + h]);
    }
}

/// Dug as a player does, with a round hole after another.
#[test]
fn a_ring_dug_round_a_lump_frees_it() {
    let mut g = frozen();
    let all = g.count(SOIL);
    put(&mut g, 80, 100, 80, 40, "clay");
    let mut gone = 0;
    let n = 60;
    for i in 0..=n {
        // Down one side, under it, and up the other.
        let t = i as f32 / n as f32 * 3.0;
        let (x, y) = match t {
            t if t < 1.0 => (76.0, 98.0 + 46.0 * t),
            t if t < 2.0 => (76.0 + 88.0 * (t - 1.0), 144.0),
            t => (164.0, 144.0 - 46.0 * (t - 2.0)),
        };
        let dug = g.dig_circle(x, y, 5.0, true);
        gone += dug.iter().sum::<u32>() as usize;
        run(&mut g, 4);
    }
    let left = of(&g, "clay", ALL).0;
    assert!(left > 2800, "{left}");
    rest(&mut g);
    let (n, at) = of(&g, "clay", ALL);
    assert_eq!(n, left);
    assert!((145..=149).contains(&at[3]), "{at:?}");
    assert_eq!(g.count(SOIL) + gone, all, "none is lost");
}

#[test]
fn a_bridge_and_a_ledge_stay() {
    let mut g = frozen();
    // A crust of three over a cave, and a ledge of two, 90 long.
    dig(&mut g, 20, 103, 80, 30);
    dig(&mut g, 120, 100, 100, 40);
    put(&mut g, 120, 104, 90, 2, "soil");
    let was = g.count(SOIL);
    run(&mut g, 10 * SECOND);
    assert_eq!(of(&g, "frozen soil", [20, 100, 80, 3]).0, 240);
    assert_eq!(of(&g, "frozen soil", [120, 104, 90, 2]).0, 180);
    // The far end of the bridge is cut: it is a ledge.
    dig(&mut g, 97, 100, 3, 3);
    run(&mut g, 10 * SECOND);
    assert_eq!(of(&g, "frozen soil", [20, 100, 77, 3]).0, 231);
    // And both ends.
    dig(&mut g, 20, 100, 3, 3);
    rest(&mut g);
    assert_eq!(of(&g, "frozen soil", [23, 130, 74, 3]).0, 222);
    assert_eq!(g.count(SOIL) + 18, was);
}

/// A thread of one pixel holds a clod, not a lump.
#[test]
fn a_thread_holds_only_a_little() {
    for (size, falls) in [(6, false), (30, true)] {
        let mut g = frozen();
        dig(&mut g, 40, 100, 100, 60);
        put(&mut g, 40, 110, 10, 1, "soil");
        put(&mut g, 50, 105, size, size, "clay");
        // Looks for what holds it.
        put(&mut g, 50 + size, 105, 1, 1, "clay");
        dig(&mut g, 50 + size, 105, 1, 1);
        run(&mut g, 3 * SECOND);
        let (n, at) = of(&g, "clay", ALL);
        assert_eq!(n, (size * size) as usize);
        assert_eq!(at[1] > 105, falls, "{size}: {at:?}");
    }
}

#[test]
fn the_ground_never_falls() {
    for (air, deep) in [(-8.0, None), (-6.0, Some(4.0)), (9.0, Some(4.0))] {
        let mut g = World::new(W, H, 7, air);
        g.set_heat_every(4);
        g.set_ground(deep, 12.0);
        let hills = |x: i32| 70 + ((x * 7) % 23 - 11).abs() / 2 + (x - 128).abs() / 8;
        for x in 1..255 {
            put(&mut g, x, hills(x), 1, 191 - hills(x), "soil");
        }
        g.layer_soil(0, W as i32);
        put(&mut g, 1, 60, 254, 2, "snow");
        run(&mut g, 20 * SECOND);
        let was: Vec<u8> = g.cells.iter().map(|c| c.mat).collect();
        g.listen(true);
        g.wake_all();
        run(&mut g, 20 * SECOND);
        let same = (g.cells.iter().zip(&was)).filter(|(c, m)| c.mat != **m);
        let moved = same.count();
        if air < 0.0 {
            assert_eq!(moved, 0, "{air} {deep:?}");
        }
    }
}

#[test]
fn a_thaw_frees_what_it_held() {
    let mut g = pit(60, 30);
    run(&mut g, SECOND);
    // The wall it hangs on thaws; the lump is farther from the heat.
    for _ in 0..400 {
        warm(&mut g, 1, 95, 42, 60);
        g.step();
    }
    let (n, at) = of(&g, "clay", [60, 1, 60, 190]);
    assert!(n > 900 && at[3] > 135, "{n} {at:?}");
}

/// Held up by a wooden post: what a script put holds, until it burns away.
#[test]
fn wood_and_built_stone_hold_until_they_are_gone() {
    for name in ["dry wood", "stone"] {
        let mut g = frozen();
        dig(&mut g, 40, 100, 90, 50);
        put(&mut g, 60, 100, 50, 25, "clay");
        put(&mut g, 80, 125, 4, 25, name);
        // A roof by itself, with nothing under it.
        put(&mut g, 150, 40, 40, 4, name);
        run(&mut g, 5 * SECOND);
        assert_eq!(of(&g, "clay", ALL).1, [60, 100, 109, 124], "{name} holds");
        for p in 0..W * H {
            let (x, y) = (p % W, p / W);
            if g.cells[p].mat == WOOD && x < 100 {
                g.cells[p].mat = EMBER;
                g.cells[p].h = 700.0;
                g.mark(x, y);
            }
        }
        if name == "stone" {
            dig(&mut g, 80, 125, 4, 25);
        }
        run(&mut g, 120 * SECOND);
        let (n, at) = of(&g, "clay", ALL);
        // On what is left of the post.
        assert!(n > 1000 && at[3] >= 140, "{name}: {n} {at:?}");
        assert_eq!(of(&g, name, [150, 40, 40, 4]).0, 160, "the roof stays");
    }
}

/// What stands on a lump goes down with it: a post, a twig, snow.
#[test]
fn what_a_lump_carries_comes_along() {
    let mut g = pit(80, 30);
    put(&mut g, 60, 80, 3, 20, "dry wood");
    put(&mut g, 70, 98, 10, 2, "snow");
    put(&mut g, 90, 98, 10, 2, "packed snow");
    put(&mut g, 104, 99, 1, 1, "dry wood");
    run(&mut g, SECOND);
    dig(&mut g, 38, 100, 2, 40);
    rest(&mut g);
    assert_eq!(of(&g, "clay", ALL).1, [40, 110, 119, 139]);
    assert_eq!(of(&g, "dry wood", [60, 90, 3, 20]).0, 60, "the post");
    assert_eq!(of(&g, "dry wood", [104, 109, 1, 1]).0, 1, "the twig");
    assert_eq!(of(&g, "packed snow", [90, 100, 10, 10]).0, 20);
    assert!(of(&g, "snow", [68, 100, 14, 10]).0 >= 15);
}

/// Loose soil in a hollow of the lump, and on it, does not hold it.
#[test]
fn a_lump_with_a_hollow_falls_whole() {
    let mut g = pit(80, 40);
    for y in 110..125 {
        for x in 60..90 {
            g.cells[y * W + x].h = 400.0;
            g.mark(x, y);
        }
    }
    dig(&mut g, 60, 110, 30, 5);
    run(&mut g, 2);
    dig(&mut g, 38, 100, 2, 50);
    run(&mut g, 3 * SECOND);
    let (n, at) = of(&g, "clay", ALL);
    assert_eq!((n, at), (80 * 40 - 150, [40, 110, 119, 149]));
}

#[test]
fn a_lump_presses_snow_and_keeps_its_water() {
    let mut g = pit(80, 30);
    put(&mut g, 40, 134, 110, 6, "snow");
    run(&mut g, 2 * SECOND);
    let was = water(&g);
    dig(&mut g, 38, 100, 2, 40);
    rest(&mut g);
    let (n, at) = of(&g, "clay", ALL);
    assert_eq!(n, 2400);
    assert!((104..110).contains(&at[1]), "it lies in the snow: {at:?}");
    assert!(of(&g, "air", [44, at[3] + 1, 70, 139 - at[3]]).0 == 0);
    assert_eq!(water(&g), was);
}

#[test]
fn a_lump_sinks_in_water_and_the_water_goes_over_it() {
    let mut g = frozen();
    dig(&mut g, 40, 100, 150, 60);
    put(&mut g, 40, 100, 60, 20, "clay");
    let warm = Stuff {
        degrees: Some(6.0),
        ..stuff("water").unwrap()
    };
    g.fill_rect(40, 130, 150, 30, warm);
    run(&mut g, SECOND);
    let was = water(&g);
    dig(&mut g, 38, 100, 2, 20);
    put(&mut g, 38, 120, 2, 40, "soil");
    run(&mut g, 5 * SECOND);
    let (n, at) = of(&g, "clay", ALL);
    assert_eq!((n, at), (1200, [40, 140, 99, 159]), "on the floor");
    assert_eq!(water(&g), was);
    // It rose by what the lump takes, and lies level.
    for x in 50..180 {
        let top = (90..160).find(|&y| g.cells[y * W + x as usize].mat == WATER);
        assert!((121..126).contains(&top.unwrap()), "{x}: {top:?}");
    }
}

fn boxed(g: &mut World, key: u64, at: [i32; 4], up: f32) {
    let [x, y, w, h] = at;
    let mut cells = g.cells(x - 4, y - 4, x + w + 4, y + h + 4).unwrap();
    for row in y..y + h {
        cells.cover(row, x, x + w);
        cells.sweep(row, x, x + w);
    }
    let motion = Motion {
        speed: [0.0, -up],
        goes: [0.0, -up],
        centre: [x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0],
        mass: 200.0,
        metre: 24.0,
        ..Motion::default()
    };
    g.cover(key, cells, &motion);
}

#[test]
fn a_large_lump_lies_on_a_body_until_that_goes() {
    let mut g = pit(80, 30);
    let at = |g: &World| of(g, "clay", ALL).1[1];
    boxed(&mut g, 1, [70, 133, 20, 7], 0.0);
    dig(&mut g, 38, 100, 2, 40);
    rest(&mut g);
    assert_eq!(at(&g), 103, "on the body");
    // It goes up with it, and nothing of it is lost.
    for n in 1..=2 {
        boxed(&mut g, 1, [70, 133 - n, 20, 7], 30.0);
        assert_eq!(at(&g), 103 - n);
    }
    assert_eq!(of(&g, "clay", ALL).0, 2400);
    // Cut in two there, the half with nothing under it falls.
    dig(&mut g, 94, 90, 3, 50);
    rest(&mut g);
    assert_eq!(of(&g, "clay", [40, 1, 54, 190]).1, [40, 101, 93, 130]);
    assert_eq!(of(&g, "clay", [97, 1, 40, 190]).1, [97, 110, 119, 139]);
    g.uncover(1);
    rest(&mut g);
    assert_eq!(of(&g, "clay", ALL).1, [40, 110, 119, 139]);
    assert_eq!(of(&g, "clay", ALL).0, 77 * 30);
}

/// The roots of a tree that is a body are in the lump: neither holds the
/// other.
#[test]
fn a_body_stuck_in_a_lump_does_not_hold_it() {
    let mut g = pit(80, 30);
    dig(&mut g, 70, 104, 10, 6);
    boxed(&mut g, 1, [70, 104, 10, 6], 0.0);
    dig(&mut g, 38, 100, 2, 40);
    run(&mut g, SECOND);
    let (n, at) = of(&g, "clay", ALL);
    assert_eq!((n, at[3]), (2340, 139));
}

/// Told once when it goes, and once when it lands.
#[test]
fn a_lump_is_heard() {
    let mut g = pit(80, 30);
    g.listen(true);
    let (mut heard, mut events) = (0, Vec::new());
    dig(&mut g, 38, 100, 2, 40);
    for _ in 0..2 * SECOND {
        g.step();
        g.events(&mut events);
        let slumps = events.iter().filter(|e| e.kind == Happening::Slumped);
        heard += slumps.map(|e| e.amount).sum::<u32>();
    }
    assert_eq!(heard, 4800);
}

#[test]
fn a_huge_lump_is_found_over_some_steps() {
    let mut g = pit(200, 80);
    dig(&mut g, 38, 100, 2, 90);
    let (mut steps, mut most) = (0, 0);
    while of(&g, "clay", ALL).1[1] == 100 {
        g.step();
        most = most.max(g.stats.searched);
        steps += 1;
        assert!(steps < 30);
    }
    assert!(most <= 1 << 14, "{most}");
    rest(&mut g);
    assert_eq!(of(&g, "clay", ALL), (16_000, [40, 110, 239, 189]));
}

/// What is drawn part by part is the whole picture, and the same twice.
#[test]
fn the_picture_of_a_lump_is_never_stale() {
    let play = || {
        let mut g = pit(120, 50);
        put(&mut g, 40, 155, 110, 5, "water");
        put(&mut g, 60, 98, 30, 2, "snow");
        let (mut kept, mut rects) = (vec![0u32; W * H], Vec::new());
        g.redraw();
        for t in 0..200 {
            if t == 20 {
                dig(&mut g, 38, 100, 2, 60);
            }
            g.step();
            g.draw(&mut kept, &mut rects);
            let mut whole = vec![0u32; W * H];
            g.redraw();
            g.draw(&mut whole, &mut rects);
            assert!(kept == whole, "tick {t}");
        }
        g.hash()
    };
    assert_eq!(play(), play());
}

/// The steps after the last side of a lump is cut, in a box of a game's size.
#[test]
#[ignore = "a measure, not a check"]
fn what_a_lump_costs() {
    for (w, h, wet) in [(100, 50, false), (100, 50, true), (250, 100, false)] {
        let mut best = vec![f64::MAX; 90];
        for _ in 0..5 {
            let mut g = World::new(780, 360, 7, -8.0);
            g.set_heat_every(4);
            g.fill_rect(1, 100, 778, 259, stuff("soil").unwrap());
            dig(&mut g, 200, 100, w + 100, h + 60);
            put(&mut g, 200, 100, w, h, "clay");
            if wet {
                put(&mut g, 200, 120 + h, w + 100, 40, "water");
            }
            run(&mut g, 600);
            dig(&mut g, 196, 100, 4, h);
            for best in &mut best {
                let t = std::time::Instant::now();
                g.step();
                *best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let worst = best.iter().copied().fold(0.0, f64::max);
        let falls = best.iter().sum::<f64>() / best.len() as f64;
        println!(
            "{} px, water {wet}: worst step {worst:.3} ms, first {:.3}, mean {falls:.3}",
            w * h,
            best[0]
        );
    }
}
