//! The living ground in a world larger than its box (ADR-153): layers, frost
//! and slumps where the box moves, blocks sleep and are saved.

use crate::valley;

use ember_matter::{mats::*, *};
use valley::*;

/// The weather of a stretch: air, sun, one flake each so many steps, steps.
type Weather = (f32, f32, u32, u32);

const NIGHT: Weather = (-18.0, -60.0, 0, 12_960);
const DAY: Weather = (-6.0, 150.0, 0, 8_640);
const WARM: Weather = (4.0, 300.0, 0, 8_640);
const SNOWY: Weather = (-6.0, 100.0, 4, 8_640);

fn live(g: &mut World, weather: &[Weather]) {
    for &(air, sun, every, steps) in weather {
        g.set_ambient(air);
        g.sky = sun;
        for t in 0..steps {
            g.flakes = (every > 0 && t % every.max(1) == 0) as u32;
            g.step();
        }
    }
    g.flakes = 0;
}

fn frozen(g: &World, x: i32, y: i32) -> bool {
    let [cx, cy] = g.corner();
    g.look(x - cx, y - cy).unwrap().name == "frozen soil"
}

/// Rows of frozen soil a column, on ground from 600 to 660 cleared of snow
/// and under the snow from 670 to 730; degrees 5, 12, 20 and 40 deep on both.
fn state(g: &World) -> [f32; 10] {
    let mut out = [0.0; 10];
    for (i, from) in [600, 670].into_iter().enumerate() {
        let xs = from..from + 60;
        let rows = xs
            .clone()
            .map(|x| (0..80).filter(|d| frozen(g, x, ground(x) + d)).count())
            .sum::<usize>();
        out[i * 5] = rows as f32 / 60.0;
        for (n, deep) in [5, 12, 20, 40].into_iter().enumerate() {
            let [cx, cy] = g.corner();
            let sum: f32 = xs
                .clone()
                .map(|x| g.look(x - cx, ground(x) + deep - cy).unwrap().degrees)
                .sum();
            out[i * 5 + n + 1] = sum / 60.0;
        }
    }
    out
}

/// The same weather, stepped through and slept through.
fn both(weather: &[Weather]) -> [[f32; 10]; 2] {
    [false, true].map(|away| {
        let mut g = new_earth(640, 512, 670);
        let [cx, _] = g.corner();
        for x in 596..664 {
            g.fill_rect(x - cx, 0, 1, 0, stuff("air").unwrap());
            let top = ground(x) - g.corner()[1];
            g.fill_rect(x - cx, top - 14, 1, 14, stuff("air").unwrap());
        }
        for _ in 0..120 {
            g.step();
        }
        if away {
            g.move_by(50, 0);
        }
        live(&mut g, weather);
        if away {
            g.move_by(-50, 0);
        }
        g.step();
        state(&g)
    })
}

/// `--release -- --ignored --nocapture` prints how near it is.
#[test]
#[ignore = "a measure, not a check"]
fn how_near_the_frost_is() {
    let winter = [NIGHT, DAY].repeat(4);
    let cases: [(&str, &[Weather]); 6] = [
        ("a clear night", &[NIGHT]),
        ("a warm day", &[WARM]),
        ("a snowy day", &[SNOWY]),
        ("a night and a warm day", &[NIGHT, WARM]),
        ("four cold days", &winter),
        ("two warm days", &[WARM, WARM]),
    ];
    println!("frozen rows, degrees 5, 12, 20, 40 deep: bare ground, then under snow");
    for (name, weather) in cases {
        let [here, away] = both(weather);
        println!("{name:24} stepped {here:.1?}\n{:24} slept   {away:.1?}", "");
    }
}

#[test]
fn frost_that_slept_is_much_as_if_it_had_not() {
    for (weather, bare, covered) in [(NIGHT, 1.0, 1.0), (WARM, 2.0, 1.0), (SNOWY, 1.0, 1.0)] {
        let [here, away] = both(&[weather]);
        assert!((here[0] - away[0]).abs() <= bare, "{here:.1?} {away:.1?}");
        assert!(
            (here[5] - away[5]).abs() <= covered,
            "{here:.1?} {away:.1?}"
        );
        // The warm earth is still under it.
        assert!(away[4] > 3.0 && away[9] > 3.0, "{away:.1?}");
    }
}

/// The water and ice in the pond at 800, kg/m3.
fn pond_water(g: &World) -> u32 {
    (740..860)
        .flat_map(|x| (ground(x) - 20..ground(x)).map(move |y| (x, y)))
        .map(|(x, y)| cell(g, x, y))
        .filter(|c| matches!(c.mat, ICE | WATER))
        .map(|c| c.mass as u32)
        .sum()
}

/// The bed of a pond is soaked and not frozen from the first step on, stepped
/// or slept, and the pond keeps its water, with no gap under its ice. The
/// water on the bed is not hot either.
#[test]
fn a_pond_keeps_its_water_on_a_bed_that_is_not_frozen() {
    for weather in [(-6.0, 0.0, 0, 8_640), NIGHT, WARM] {
        let [here, away] = [false, true].map(|away| {
            let mut g = new_earth(640, 512, 800);
            let pond = pond_water(&g);
            if away {
                g.move_by(50, 0);
            }
            live(&mut g, &[weather]);
            if away {
                g.move_by(-50, 0);
            }
            g.step();
            let after = pond_water(&g);
            // Snow of the banks may melt into it.
            assert!(after * 100 >= pond * 99, "{pond}, then {after}");
            let rows = |x: i32| (0..60).filter(|d| frozen(&g, x, ground(x) + d)).count();
            assert_eq!(
                (770..830).map(rows).sum::<usize>(),
                0,
                "{weather:?}, {away}"
            );
            for x in 752..848 {
                let gap = (top(&g, x)..ground(x)).filter(|&y| open(cell(&g, x, y).mat));
                assert_eq!(gap.count(), 0, "{x}, {weather:?}, {away}");
                assert!(cell(&g, x, ground(x) - 1).mat >= ICE, "it slid at {x}");
            }
            let [cx, cy] = g.corner();
            let degrees = |x: i32| g.look(x - cx, ground(x) + 5 - cy).unwrap().degrees;
            (770..830).map(degrees).sum::<f32>() / 60.0
        });
        assert!((here - away).abs() <= 1.0, "{here} here, {away} away");
    }
}

/// The world's cells of a rectangle, for comparing two boxes.
fn cells(g: &World, xs: std::ops::Range<i32>, ys: std::ops::Range<i32>) -> Vec<Cell> {
    ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
        .map(|(x, y)| cell(g, x, y))
        .collect()
}

fn same(a: &World, b: &World, xs: std::ops::Range<i32>, ys: std::ops::Range<i32>) {
    let (a, b) = (cells(a, xs.clone(), ys.clone()), cells(b, xs.clone(), ys));
    let wrong = a.iter().zip(&b).filter(|(a, b)| a != b).count();
    assert_eq!(wrong, 0, "of {} cells", a.len());
    assert!(a.iter().filter(|c| c.mat == STONE).count() > 20, "stones");
}

fn empty(at: (i32, i32)) -> World {
    let mut g = World::window(640, 384, 7, -8.0, at);
    tune(&mut g);
    g.set_ground(Some(4.0), 12.0);
    g
}

/// The same ground, whichever part is filled first, wherever the box was
/// then, whatever the weather is by then: to the last bit.
#[test]
fn the_order_the_parts_are_filled_in_changes_nothing() {
    // The box from 640 to 1280 and from 128 to 512, all at once.
    let mut one = empty((10, 2));
    fill_earth(&mut one);
    let (xs, ys) = (640..1280, 128..512);

    // From the left, the right, above and below, a row or a column at a time.
    for moves in [
        &[(1, 0); 6][..],
        &[(-1, 0); 5],
        &[(0, 1); 4],
        &[(0, -1); 3],
        &[(-2, 1), (0, -2), (3, 0), (0, 2)],
    ] {
        let sum = moves.iter().fold((0, 0), |s, m| (s.0 + m.0, s.1 + m.1));
        let mut g = empty((10 - sum.0, 2 - sum.1));
        fill_earth(&mut g);
        for &(dx, dy) in moves {
            g.move_by(dx, dy);
            fill_earth(&mut g);
        }
        assert_eq!(g.corner(), one.corner());
        same(&g, &one, xs.clone(), ys.clone());
    }

    // The last parts first, and what a column holds from the bottom up.
    let mut g = empty((10, 2));
    let mut parts = g.wanted();
    parts.reverse();
    for part in parts {
        g.begin_fill(part);
        let [cx, cy] = g.corner();
        let mut put = |x: i32, y: i32, h: i32, name: &str| {
            g.fill_rect(x - cx, y - cy, 1, h, stuff(name).unwrap());
        };
        for x in (part[0]..part[0] + part[2]).rev() {
            let top = ground(x);
            if let Some((deep, level)) = pond(x) {
                put(x, level, deep, "water");
            } else {
                put(x, top - 10, 10, "snow");
                put(x, top - 13, 3, "fresh snow");
            }
            for from in [90, 25, 7, 0] {
                let long = if from == 90 { 2000 } else { 90 - from };
                put(x, top + from, long, "soil");
            }
        }
        g.layer_soil(part[0] - cx, part[2]);
        g.end_fill(part);
    }
    same(&g, &one, xs.clone(), ys.clone());

    // Seen for the first time on a warm day: filled as when it all began.
    let mut g = empty((30, 2));
    fill_earth(&mut g);
    g.step();
    g.set_ambient(9.0);
    g.set_ground(Some(6.0), 3.0);
    for _ in 0..50 {
        g.step();
    }
    g.move_by(-20, 0);
    fill_earth(&mut g);
    // The air is today's.
    let ground = |g: &World| {
        let mut all = cells(g, xs.clone(), ys.clone());
        all.retain(|c| c.mat != AIR);
        all
    };
    assert!(ground(&g) == ground(&one));
}

/// Everything soil is but its warmth and frost: its material, its water,
/// its layer, whether it is loose or cut.
fn shape(g: &World, xs: std::ops::Range<i32>) -> Vec<(u8, u16, u8)> {
    xs.flat_map(|x| (ground(x) - 30..ground(x) + 90).map(move |y| (x, y)))
        .map(|(x, y)| cell(g, x, y))
        .map(|c| match c.mat {
            SOIL => (SOIL, c.mass, c.life & 0b1111_0000),
            STONE => (STONE, c.mass, 0),
            _ => (0, 0, 0),
        })
        .collect()
}

/// A yard with a pit in the frost, one side thawed by the sun, and a heap.
fn dug_yard() -> World {
    let mut g = new_earth(640, 384, 670);
    let [cx, cy] = g.corner();
    for i in 0..5 {
        g.dig_circle(
            (640 + i * 8 - cx) as f32,
            (ground(640) + 8 - cy) as f32,
            11.0,
            true,
        );
    }
    let at = ((720 - cx) as f32, (ground(720) - 40 - cy) as f32);
    g.pour_circle(at.0, at.1, 6.0, stuff("clay").unwrap());
    g.set_ambient(7.0);
    g.sky = 400.0;
    for _ in 0..2400 {
        step_earth(&mut g, 670);
    }
    g.set_ambient(-4.0);
    g.sky = 0.0;
    for _ in 0..3600 {
        step_earth(&mut g, 670);
    }
    g
}

#[test]
fn a_dug_yard_comes_back_and_loads_as_it_was() {
    let mut g = dug_yard();
    let was = shape(&g, 560..780);
    let kinds = |bits: u8| {
        was.iter()
            .filter(|c| c.0 == SOIL && c.2 & bits != 0)
            .count()
    };
    let (loose, cut) = (kinds(1 << 4), kinds(1 << 5));
    assert!(loose > 20 && cut > 20, "{loose} loose, {cut} cut");
    let thaw = (560..780)
        .flat_map(|x| (0..12).map(move |d| (x, ground(x) + d)))
        .filter(|&(x, y)| cell(&g, x, y).mat == SOIL)
        .map(|(x, y)| frozen(&g, x, y))
        .collect::<Vec<_>>();
    assert!(thaw.contains(&true) && thaw.contains(&false), "partly");

    // Away and back at once, packed meanwhile: to the last bit but the heat.
    let whole = cells(&g, 560..780, 200..440);
    let saved = g.edits();
    let alike = |g: &World| {
        for (a, b) in whole.iter().zip(cells(g, 560..780, 200..440)) {
            assert_eq!((a.mat, a.mass, a.life), (b.mat, b.mass, b.life));
            assert!(a.mat == AIR || (a.h - b.h).abs() <= 0.5, "{a:?} {b:?}");
        }
    };
    g.move_by(40, 0);
    // One block is packed a step.
    for _ in 0..58 {
        g.step();
    }
    assert!(g.away().1 < 60 * 32_768);
    g.move_by(-40, 0);
    alike(&g);

    // From a save. What was not dug is filled in again, and slept.
    let mut new = World::window(640, 384, 7, 3.0, (0, 0));
    tune(&mut new);
    new.set_ground(Some(4.0), 12.0);
    assert!(new.set_edits(&saved));
    fill_earth(&mut new);
    assert!(shape(&new, 560..780) == was, "loaded");
    new.step();
    // The weather may wet it.
    let kinds = |s: &[(u8, u16, u8)]| s.iter().map(|c| (c.0, c.2)).collect::<Vec<_>>();
    assert!(kinds(&shape(&new, 560..780)) == kinds(&was), "loaded");

    // And after five minutes away, in frost.
    g.move_by(40, 0);
    for _ in 0..20_000 {
        g.step();
    }
    g.move_by(-40, 0);
    assert!(shape(&g, 560..780) == was, "back");

    // A bank still crumbles and lumps freeze together: as many as in a yard
    // that nobody left.
    let changed = |away: bool| {
        let mut g = dug_yard();
        if away {
            g.move_by(40, 0);
            for _ in 0..58 {
                g.step();
            }
            g.move_by(-40, 0);
        }
        for _ in 0..600 {
            g.step();
        }
        let now = kinds(&shape(&g, 560..780));
        now.iter()
            .zip(kinds(&was))
            .filter(|(a, b)| **a != *b)
            .count()
    };
    let (here, away) = (changed(false), changed(true));
    assert!(away.abs_diff(here) <= 4, "{here} here, {away} away");
}

/// Nights that freeze and days that thaw are no edits, and undisturbed
/// ground stays where it is when it comes back thawed.
#[test]
fn frost_is_no_edit_and_moves_nothing() {
    let mut g = new_earth(640, 384, 1500);
    let was = shape(&g, 1400..1600);
    live(&mut g, &[NIGHT, DAY]);
    assert_eq!(g.edits().blocks.len(), 0, "{:?}", g.edits().blocks.keys());
    // Under its snow it would stay frozen.
    let [cx, cy] = g.corner();
    for x in 1400..1600 {
        g.fill_rect(x - cx, 0, 1, ground(x) - cy, stuff("air").unwrap());
    }
    g.move_by(30, 0);
    fill_earth(&mut g);
    live(&mut g, &[NIGHT, WARM, WARM]);
    g.move_by(-30, 0);
    for _ in 0..1200 {
        g.step();
    }
    let solid = |s: &[(u8, u16, u8)]| s.iter().map(|c| (c.0, c.2)).collect::<Vec<_>>();
    assert!(solid(&shape(&g, 1400..1600)) == solid(&was), "it slumped");
    let thawed = (1400..1600)
        .filter(|&x| !frozen(&g, x, ground(x) + 1))
        .count();
    assert!(thawed > 100, "{thawed} columns thawed");
}

fn earth_in(g: &World) -> usize {
    g.count(SOIL) + g.count(STONE)
}

/// A cut bank that runs on into the sleeping edge: nothing of it is lost,
/// made, or left in the air.
#[test]
fn a_slump_at_the_edge_loses_nothing() {
    let mut g = new_earth(640, 512, 1500);
    g.set_ambient(9.0);
    g.sky = 300.0;
    let (cx, cy) = (g.corner()[0], g.corner()[1]);
    // Thawed through, wide pits over both edges of the stepped part, and one
    // down through its floor.
    let (left, right) = (BLOCK as i32, g.w as i32 - BLOCK as i32);
    let mut thaw = |x: i32, y: i32| {
        let c = g.cells[y as usize * g.w + x as usize];
        if c.mat == SOIL {
            g.put(x as usize, y as usize, Cell { h: 25.0, ..c });
        }
    };
    for y in 0..512 {
        for x in (left - 50..left + 60).chain(right - 60..right + 50) {
            thaw(x, y);
        }
    }
    for edge in [left, right] {
        for (dx, dy) in [(-14, 10), (0, 12), (14, 10), (-8, 26), (8, 26), (0, 38)] {
            let top = ground(edge + dx + cx) - cy;
            g.dig_circle((edge + dx) as f32, (top + dy) as f32, 11.0, true);
        }
    }
    g.pour_circle(
        left as f32,
        (ground(left + cx) - cy - 30) as f32,
        7.0,
        stuff("soil").unwrap(),
    );
    g.pour_circle(
        left as f32,
        (ground(left + cx) - cy - 60) as f32,
        6.0,
        stuff("water").unwrap(),
    );
    let (had, water) = (earth_in(&g), all_water(&g));
    let before = shape(&g, left + cx - 40..left + cx + 40);
    for t in 0..4500 {
        g.step();
        assert_eq!(earth_in(&g), had, "step {t}");
    }
    assert_eq!(all_water(&g), water);
    assert!(
        shape(&g, left + cx - 40..left + cx + 40) != before,
        "it slid"
    );
    let hanging = |g: &World, xs: std::ops::Range<i32>| {
        xs.flat_map(|x| (1..g.h as i32 - 1).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let p = y as usize * g.w + x as usize;
                let c = g.cells[p];
                let bare = |q: usize| open(g.cells[q].mat);
                matches!(c.mat, SOIL | STONE)
                    && (c.life & 1 << 4 != 0 && c.mat == SOIL && bare(p + g.w)
                        || [p - 1, p + 1, p - g.w, p + g.w].into_iter().all(bare))
            })
            .count()
    };
    let w = g.w as i32;
    assert_eq!(hanging(&g, 1..w - 1), 0, "in the air");

    // The box moves on: the edges are stepped now, and come to rest too.
    for dx in [-1, 2] {
        let mut kept = earth_in(&g);
        g.move_by(dx, 0);
        let before = earth_in(&g);
        fill_earth(&mut g);
        kept = kept.max(earth_in(&g)) - before.min(kept);
        assert!(kept < 60_000);
        let had = earth_in(&g);
        for _ in 0..3000 {
            g.step();
        }
        assert_eq!(earth_in(&g), had);
        assert_eq!(hanging(&g, 1..w - 1), 0, "in the air after {dx}");
    }
}

/// Moving the box, filling and catching up are no events; what waited to be
/// told is told at its place.
#[test]
fn events_and_glows_move_with_the_box() {
    let mut g = new_earth(640, 384, 670);
    g.listen(true);
    let (mut out, mut heard) = (Vec::new(), Vec::new());
    for _ in 0..600 {
        g.step();
        g.events(&mut out);
    }
    // Calm, cold and at rest: nothing is heard while it moves over new
    // ground and back over what slept.
    for dx in [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -10, 3] {
        g.move_by(dx, 0);
        fill_earth(&mut g);
        for _ in 0..90 {
            g.step();
            g.events(&mut out);
            heard.append(&mut out);
        }
    }
    assert_eq!(heard, vec![]);

    // A drop falls before the box moves on, twice: once within it, once
    // out of it.
    for far in [2, 30] {
        let [cx, cy] = g.corner();
        let x = cx + 300;
        let place = [x as f32, ground(x) as f32 - 25.0];
        g.fill_rect(300, ground(x) - 24 - cy, 12, 3, stuff("stone").unwrap());
        g.fill_rect(304, ground(x) - 60 - cy, 3, 1, stuff("water").unwrap());
        // It has fallen, and nobody has asked yet.
        for _ in 0..38 {
            g.step();
        }
        g.move_by(far, 0);
        fill_earth(&mut g);
        for _ in 0..3 {
            g.step();
            g.events(&mut out);
            let [cx, cy] = g.corner();
            for e in &out {
                if e.kind == Happening::Splashed {
                    heard.push(*e);
                    let at = [e.at[0] + cx as f32, e.at[1] + cy as f32];
                    assert!((at[0] - place[0]).abs() < 12.0, "{at:?} for {place:?}");
                    assert!((at[1] - place[1]).abs() < 7.0, "{at:?} for {place:?}");
                }
            }
        }
        assert!(!heard.is_empty(), "moved by {far}");
        heard.clear();
        g.move_by(-far, 0);
    }

    // A fire keeps its place and its strength.
    let [cx, cy] = g.corner();
    let x = cx + 320;
    g.fill_rect(310, ground(x) - 20 - cy, 20, 4, stuff("stone").unwrap());
    g.fill_rect(310, ground(x) - 26 - cy, 20, 6, stuff("ember").unwrap());
    for _ in 0..20 {
        g.step();
    }
    let mut glows = Vec::new();
    g.glows(4, &mut glows);
    let was = glows[0];
    for dx in [1, 1, -3, 1, 2, 2] {
        let before = g.corner();
        g.move_by(dx, 0);
        g.glows(4, &mut glows);
        let by = (g.corner()[0] - before[0]) as f32;
        assert!(by == dx as f32 * 64.0 && glows.len() == 1);
        let at = glows[0].at[0] + g.corner()[0] as f32;
        assert!((at - was.at[0] - cx as f32).abs() < 3.0, "{at}");
        assert!(glows[0].weight * 3 > was.weight, "{glows:?} {was:?}");
        fill_earth(&mut g);
        for _ in 0..8 {
            g.step();
        }
    }
    // Out of the box it gives no light; in the edge again, it does.
    g.move_by(20, 0);
    g.glows(4, &mut glows);
    assert!(glows.is_empty());
    g.move_by(-20, 0);
    g.glows(4, &mut glows);
    assert_eq!(glows.len(), 1);
}

/// Soil, a stone and snow on a body that goes while the edge of the box is over them:
/// nothing hangs in the air afterwards, and nothing is lost.
#[test]
fn what_lay_on_a_body_falls_once_the_box_is_back() {
    let mut g = new_earth(640, 512, 670);
    let (x, y) = (650, ground(650) - 60);
    let [cx, cy] = g.corner();
    let mut on = g.cells(x - cx, y - cy, x - cx + 30, y - cy + 3).unwrap();
    for row in 0..3 {
        on.cover(y - cy + row, x - cx, x - cx + 30);
    }
    g.cover(1, on, &Motion::default());
    // A frozen lump with a stone of the ground in it, and snow.
    g.fill_rect(x - cx + 8, y - cy - 4, 8, 4, stuff("soil").unwrap());
    let stone = Cell {
        mat: STONE,
        life: 0,
        mass: 1,
        h: -8.0,
    };
    g.put((x - cx + 10) as usize, (y - cy - 2) as usize, stone);
    g.fill_rect(x - cx + 8, y - cy - 7, 8, 3, stuff("snow").unwrap());
    let above = |g: &World| {
        let all = (y - 40..y + 30).flat_map(|y| (x - 4..x + 34).map(move |x| (x, y)));
        all.filter(|&(x, y)| !matches!(cell(g, x, y).mat, AIR | BODY))
            .count()
    };
    for _ in 0..200 {
        g.step();
    }
    assert!(above(&g) > 8 * 4 + 12);
    // Its block is the box's sleeping one on the left now.
    let left = (x - cx).div_euclid(BLOCK as i32);
    g.move_by(left, 0);
    fill_earth(&mut g);
    let before = all_water(&g);
    g.uncover(1);
    for _ in 0..200 {
        g.step();
    }
    g.move_by(-left, 0);
    for _ in 0..600 {
        g.step();
    }
    assert_eq!(above(&g), 0, "it hangs in the air");
    assert_eq!(all_water(&g), before);
}
