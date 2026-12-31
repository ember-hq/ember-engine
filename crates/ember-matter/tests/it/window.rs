//! A world larger than its box (ADR-153): the box moves, blocks leave, sleep,
//! come back and are saved.

use crate::valley;

use ember_matter::{mats::*, *};
use valley::*;

/// Walks from `from` to `to`, `pace` pixels a step.
fn walk(g: &mut World, from: i32, to: i32, pace: i32) {
    let mut x = from;
    while x != to {
        x += (to - x).clamp(-pace, pace);
        step(g, x);
    }
}

fn dig(g: &mut World, x: i32, r: f32) -> u32 {
    let y = ground(x);
    let [cx, cy] = g.corner();
    g.dig_circle((x - cx) as f32, (y - cy) as f32, r, true)
        .iter()
        .sum()
}

/// The pixels of a disc that are open.
fn open_in(g: &World, x: i32, r: i32) -> usize {
    let y = ground(x);
    (-r..=r)
        .flat_map(|dx| (-r..=r).map(move |dy| (dx, dy)))
        .filter(|(dx, dy)| dx * dx + dy * dy < r * r && open(cell(g, x + dx, y + dy).mat))
        .count()
}

#[test]
fn moving_changes_nothing_that_stays() {
    let mut g = new(512, 384, 500);
    for _ in 0..300 {
        step(&mut g, 500);
    }
    let places: Vec<(i32, i32)> = (400..600)
        .flat_map(|x| [(x, ground(x) - 40), (x, top(&g, x))])
        .collect();
    let see = |g: &World| {
        places
            .iter()
            .map(|&(x, y)| cell(g, x, y))
            .collect::<Vec<_>>()
    };
    let mut pixels = vec![0; g.w * g.h];
    let mut rects = Vec::new();
    g.redraw();
    g.draw(&mut pixels, &mut rects);
    let shown = |g: &World, pixels: &[u32]| {
        let ([cx, cy], [sx, sy]) = (g.corner(), g.seam());
        places
            .iter()
            .map(|&(x, y)| {
                let (x, y) = ((x - cx) as usize + sx, (y - cy) as usize + sy);
                pixels[y % g.h * g.w + x % g.w]
            })
            .collect::<Vec<_>>()
    };
    let (cells, colours) = (see(&g), shown(&g, &pixels));
    assert!(colours.iter().any(|c| *c != 0));
    for (dx, dy) in [(1, 0), (0, -1), (-2, 0), (0, 1), (1, 1), (0, -1)] {
        let before = g.corner();
        g.move_by(dx, dy);
        assert_eq!(
            g.corner(),
            [before[0] + dx * BLOCK as i32, before[1] + dy * BLOCK as i32]
        );
        fill(&mut g);
        assert_eq!(see(&g), cells);
        // Only what came in is drawn, and one row for its edge.
        let drawn = g.draw(&mut pixels, &mut rects) as usize;
        let came = (dx.unsigned_abs() as usize * g.h + dy.unsigned_abs() as usize * g.w) * BLOCK;
        assert!(drawn <= came + 2 * g.w * 4, "{drawn} pixels for {came}");
        assert_eq!(shown(&g, &pixels), colours);
        // As if all of it were drawn again.
        let mut again = vec![0; pixels.len()];
        g.redraw();
        g.draw(&mut again, &mut rects);
        assert!(again == pixels, "after {dx}, {dy}");
    }
}

#[test]
fn a_hole_is_there_after_walking_away_and_back_and_after_a_save() {
    let mut g = new(512, 384, 500);
    for _ in 0..60 {
        step(&mut g, 500);
    }
    assert!(dig(&mut g, 500, 10.0) > 250);
    for _ in 0..600 {
        step(&mut g, 500);
    }
    let hole = open_in(&g, 500, 10);
    assert!(hole > 100, "{hole}");
    walk(&mut g, 500, 3500, 3);
    assert!(g.corner()[0] > 3000);
    let saved = g.edits();
    walk(&mut g, 3500, 500, 3);
    let after = open_in(&g, 500, 10);
    assert!(after.abs_diff(hole) < 20, "{hole}, then {after}");

    // And in a new game, given what was saved.
    let mut g = World::window(512, 384, 99, -8.0, (0, 0));
    tune(&mut g);
    assert!(g.set_edits(&saved));
    fill(&mut g);
    assert!(g.corner()[0] > 3000);
    walk(&mut g, 3500, 500, 3);
    let after = open_in(&g, 500, 10);
    assert!(
        after.abs_diff(hole) < 20,
        "{hole}, then {after} from a save"
    );
}

/// To the last unit: blocks that leave, are packed, sleep and come back lose
/// and make none but what is counted.
#[test]
fn water_is_conserved_across_leaving_and_returning() {
    let mut g = new(512, 384, 800);
    let mut had = all_water(&g);
    for (n, (air, sun, flakes)) in [
        (-18.0, -60.0, 0),
        (4.0, 400.0, 0),
        (-6.0, 0.0, 6),
        (9.0, 200.0, 0),
    ]
    .into_iter()
    .enumerate()
    {
        g.set_ambient(air);
        (g.sky, g.flakes, g.wind) = (sun, flakes, 100);
        let (from, to) = if n % 2 == 0 { (800, 2150) } else { (2150, 800) };
        let mut x = from;
        while x != to {
            x += (to - x).clamp(-2, 2);
            g.step();
            if look_at(&mut g, x) {
                // New ground brings water of its own.
                let before = all_water(&g);
                fill(&mut g);
                had += all_water(&g) - before;
            }
        }
        assert_eq!(all_water(&g), had, "walk {n}");
    }
    assert!(g.away().0 > 40);
    // And a jump that leaves no block in the box.
    g.move_by(100, 0);
    assert_eq!(g.water(), 0);
    assert_eq!(all_water(&g), had);
}

/// Loading then stepping is as not having saved, to a quarter of a degree at
/// the start.
#[test]
fn a_loaded_world_goes_on_as_the_old_one() {
    let mut g = new(512, 384, 1500);
    dig(&mut g, 1500, 9.0);
    dig(&mut g, 1420, 6.0);
    for _ in 0..900 {
        step(&mut g, 1500);
    }
    let mut new = World::window(512, 384, 7, -8.0, (0, 0));
    tune(&mut new);
    let saved = g.edits();
    assert!(new.set_edits(&saved));
    fill(&mut new);
    assert_eq!(
        new.edits().blocks,
        saved.blocks,
        "saved again it is the same"
    );
    assert_eq!((new.corner(), new.tick), (g.corner(), g.tick));
    for _ in 0..1200 {
        step(&mut g, 1500);
        step(&mut new, 1500);
    }
    let mut far = 0;
    for x in 1300..1700 {
        far = far.max((top(&g, x) - top(&new, x)).abs());
    }
    assert!(far <= 2, "{far} pixels apart");
    let deep = |g: &World| cell(g, 1500, ground(1500) + 15).h;
    assert!((deep(&g) - deep(&new)).abs() < 0.5);
    // Nonsense is refused and harms nothing.
    let mut bad = saved.clone();
    bad.clock = "1 2 3".into();
    assert!(!new.set_edits(&bad));
    bad = saved.clone();
    bad.blocks.insert("7".into(), "?".into());
    assert!(!new.set_edits(&bad));
    assert_eq!(new.corner(), g.corner());
}

#[test]
fn a_box_with_walls_is_saved_whole() {
    let mut g = World::new(200, 150, 3, -8.0);
    g.fill_rect(1, 100, 198, 49, stuff("soil").unwrap());
    g.fill_rect(20, 90, 60, 10, stuff("snow").unwrap());
    g.fill_rect(120, 95, 30, 5, stuff("water").unwrap());
    for _ in 0..200 {
        g.step();
    }
    let saved = g.edits();
    let mut new = World::new(200, 150, 3, -8.0);
    assert!(new.set_edits(&saved));
    assert_eq!(new.water(), g.water());
    for (a, b) in g.cells.iter().zip(&new.cells) {
        assert_eq!((a.mat, a.mass, a.life), (b.mat, b.mass, b.life));
    }
    assert_eq!(World::new(64, 64, 3, -8.0).edits(), Edits::default());
}

/// Nobody touched it: a day later there is nothing to save, and what is made
/// again looks the same.
#[test]
fn untouched_ground_is_not_saved() {
    let mut g = new(512, 384, 1500);
    (g.flakes, g.wind) = (1, 60);
    for t in 0..7200 {
        g.flakes = (t % 8 == 0) as u32;
        step(&mut g, 1500);
    }
    let saved = g.edits();
    println!("{:?}", saved.blocks.keys());
    assert!(saved.blocks.is_empty(), "{:?}", saved.blocks.keys());
    let mut new = World::window(512, 384, 7, -8.0, (0, 0));
    tune(&mut new);
    assert!(new.set_edits(&saved));
    fill(&mut new);
    for _ in 0..120 {
        new.step();
    }
    let (mut far, mut sum) = (0, 0);
    for x in 1350..1650 {
        let off = top(&g, x) - top(&new, x);
        far = far.max(off.abs());
        sum += off;
    }
    println!(
        "at most {far} pixels apart, {} on the mean",
        sum as f32 / 300.0
    );
    assert!(far <= 6 && sum.abs() < 600, "{far}, {sum}");
}

/// The weather of a stretch: air, sun, one flake each so many steps, steps.
type Weather = (f32, f32, u32, u32);

/// What a stretch of the valley is like: rows of ice on the pond at 800, rows
/// of snow and the water in it, degrees 2, 8 and 20 pixels down.
fn state(g: &World) -> [f32; 6] {
    let mean = |f: &dyn Fn(i32) -> f32| (600..720).map(f).sum::<f32>() / 120.0;
    let column = |x: i32, m: &dyn Fn(&Cell) -> bool| {
        (ground(x) - 40..ground(x))
            .filter(|&y| m(&cell(g, x, y)))
            .count() as f32
    };
    let snow = |c: &Cell| matches!(c.mat, SNOW | PACKED);
    let ice = (790..810)
        .map(|x| column(x, &|c| c.mat == ICE))
        .sum::<f32>()
        / 20.0;
    [
        ice,
        mean(&|x| column(x, &snow)),
        mean(&|x| {
            (ground(x) - 40..ground(x))
                .map(|y| cell(g, x, y))
                .filter(|c| c.mat >= SNOW)
                .map(|c| c.mass as f32)
                .sum()
        }),
        mean(&|x| cell(g, x, ground(x) + 2).h),
        mean(&|x| cell(g, x, ground(x) + 8).h),
        mean(&|x| cell(g, x, ground(x) + 20).h),
    ]
}

/// The same weather, stepped through and slept through.
fn both(weather: &[Weather]) -> [[f32; 6]; 2] {
    [false, true].map(|away| {
        let mut g = new(640, 384, 700);
        for _ in 0..600 {
            step(&mut g, 700);
        }
        if away {
            g.move_by(50, 0);
        }
        for &(air, sun, every, steps) in weather {
            g.set_ambient(air);
            g.sky = sun;
            for t in 0..steps {
                g.flakes = (every > 0 && t % every.max(1) == 0) as u32;
                g.step();
            }
        }
        g.flakes = 0;
        if away {
            g.move_by(-50, 0);
        }
        for _ in 0..240 {
            step(&mut g, 700);
        }
        state(&g)
    })
}

const NIGHT: Weather = (-18.0, -60.0, 0, 12_960);
const WARM: Weather = (4.0, 300.0, 0, 8_640);
const SNOWY: Weather = (-6.0, 100.0, 4, 8_640);

/// `--release -- --ignored --nocapture` prints how near it is.
#[test]
#[ignore = "a measure, not a check"]
fn how_near_the_catch_up_is() {
    let cases: [(&str, &[Weather]); 5] = [
        ("a clear night", &[NIGHT]),
        ("a warm day", &[WARM]),
        ("a snowy day", &[SNOWY]),
        ("a warm day and a night", &[WARM, NIGHT]),
        ("two days", &[SNOWY, NIGHT, WARM, NIGHT]),
    ];
    println!("ice on a pond, snow, its water, degrees 2, 8 and 20 deep");
    for (name, weather) in cases {
        let [here, away] = both(weather);
        println!("{name:24} stepped {here:.1?}\n{:24} slept   {away:.1?}", "");
    }
}

#[test]
fn a_block_that_slept_is_much_as_if_it_had_not() {
    for (weather, ice) in [(NIGHT, true), (SNOWY, false)] {
        let [here, away] = both(&[weather]);
        for (i, far) in [1.5, 3.0, 60.0, 1.0, 1.0, 1.0].into_iter().enumerate() {
            assert!((here[i] - away[i]).abs() <= far, "{here:.1?} {away:.1?}");
        }
        assert_eq!(away[0] >= 1.0, ice, "{away:.1?}");
    }
    // The same each time.
    assert_eq!(both(&[WARM])[1], both(&[WARM])[1]);
}

#[test]
fn a_fire_that_was_left_is_out() {
    let mut g = new(384, 256, 600);
    let [cx, cy] = g.corner();
    let (x, y) = (600 - cx, ground(600) - 14 - cy);
    g.dig_circle(x as f32, y as f32 + 8.0, 14.0, true);
    g.fill_rect(x - 10, y, 20, 4, stuff("ember").unwrap());
    g.fill_rect(x - 10, y - 4, 20, 4, stuff("dry wood").unwrap());
    for _ in 0..200 {
        g.step();
    }
    assert!(g.count(FIRE) + g.count(SMOKE) > 0 && g.count(EMBER) > 60);
    let had = all_water(&g);
    g.move_by(20, 0);
    for _ in 0..20_000 {
        g.step();
    }
    g.move_by(-20, 0);
    for _ in 0..3 {
        g.step();
    }
    assert_eq!(g.count(FIRE) + g.count(SMOKE) + g.count(EMBER), 0);
    assert!(g.count(ASH) > 5, "{} ash", g.count(ASH));
    assert_eq!(all_water(&g), had);
}

/// What comes to the sleeping edge does not pile up before it.
#[test]
fn the_edges_hold_nothing_back() {
    // A stone slope down to the right, one in four, and water let go on it.
    let slope = |walls: bool| {
        let (w, h) = (448, 256);
        let mut g = if walls {
            World::new(w, h, 5, 6.0)
        } else {
            World::window(w, h, 5, 6.0, (0, 0))
        };
        for part in g.wanted() {
            g.begin_fill(part);
            for x in 0..w as i32 {
                g.fill_rect(x, 80 + x / 4, 1, 200, stuff("stone").unwrap());
            }
            g.end_fill(part);
        }
        if walls {
            for x in 0..w as i32 {
                g.fill_rect(x, 80 + x / 4, 1, 200, stuff("stone").unwrap());
            }
        }
        let water = g.pour_circle(230.0, 110.0, 11.0, stuff("water").unwrap());
        assert!(water > 300);
        for _ in 0..3000 {
            g.step();
        }
        assert_eq!(g.water() + g.steam_out, water as u64 * 1000);
        // How deep it stands before the edge.
        let last = if walls { w - 2 } else { w - BLOCK - 1 };
        (0..h)
            .filter(|y| g.cells[y * w + last].mat == WATER)
            .count()
    };
    let (walls, window) = (slope(true), slope(false));
    assert!(
        walls >= 6 && window <= 1,
        "{walls} with walls, {window} without"
    );
}

/// It snowed on one place for long; walking on, the snow is as deep as in a
/// box that held it all.
#[test]
fn a_blizzard_leaves_no_edge_in_the_snow() {
    let snow = |w: usize| {
        let mut g = new(w, 384, 1500);
        // A flake each 96 pixels and step.
        (g.flakes, g.wind) = ((w - 128) as u32 / 96, 120);
        for _ in 0..4000 {
            step(&mut g, 1500);
        }
        g.flakes = 0;
        walk(&mut g, 1500, 1700, 1);
        let deep = |x: i32| (ground(x) - top(&g, x)) as f32;
        (1600..1800)
            .step_by(20)
            .map(|x| (x..x + 20).map(deep).sum::<f32>() / 20.0)
            .collect::<Vec<_>>()
    };
    // The edges of the small one were at 1692.
    let (small, large) = (snow(512), snow(896));
    println!("{small:.0?} {large:.0?}");
    for (a, b) in small.iter().zip(&large) {
        // They slide and drift their own way; bare ground would be 40 short.
        assert!((a - b).abs() < 18.0, "{small:.0?} {large:.0?}");
    }
}

/// A pond that comes in half: nothing runs over its water to the end of the
/// block, to freeze there in the pond's middle.
#[test]
fn a_pond_that_comes_in_has_no_drop_in_its_middle() {
    // The pond's middle is the border of two blocks.
    let middle = 40 * BLOCK as i32;
    let mut w = World::window(512, 384, 7, -8.0, (30, 0));
    tune(&mut w);
    let fill = |w: &mut World| {
        for part in w.wanted() {
            w.begin_fill(part);
            let [x0, _, wide, _] = part;
            for x in x0..x0 + wide {
                let d = (x - middle).abs();
                let deep = if d < 50 { 13 - 13 * d * d / 2500 } else { 0 };
                let at = x - w.corner()[0];
                let top = if d < 50 {
                    200
                } else {
                    200 - (d - 50).min(30) / 2
                };
                w.fill_rect(at, top + deep, 1, 400, stuff("soil").unwrap());
                if deep > 2 {
                    w.fill_rect(at, top + 2, 1, deep - 2, stuff("water").unwrap());
                } else if d < 50 {
                    // The banks are wet: that runs down on the full pond.
                    w.fill_rect(at, top + 1, 1, 1, stuff("water").unwrap());
                } else {
                    w.fill_rect(at, top - 8, 1, 8 + deep, stuff("fresh snow").unwrap());
                }
            }
            w.end_fill(part);
        }
    };
    fill(&mut w);
    let mut thin = Vec::new();
    for _ in 0..12 {
        for _ in 0..40 {
            w.step();
        }
        w.move_by(1, 0);
        fill(&mut w);
        let [cx, _] = w.corner();
        for x in middle - 30..middle + 30 {
            let at = x - cx;
            if at < 0 || at >= w.w as i32 {
                continue;
            }
            let c = w.cells[201 * w.w + at as usize];
            if !open(c.mat) {
                thin.push((x, c.mass));
            }
        }
    }
    assert!(thin.is_empty(), "{thin:?}");
}
