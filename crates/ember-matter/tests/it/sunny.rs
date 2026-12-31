//! Snow that slept through sun and frost at once (ADR-153): what the sun
//! gives and the cold air takes is weighed for the same hours.

use crate::valley;

use ember_matter::{mats::*, *};
use valley::*;

/// The weather of a stretch: air, sun, steps.
type Weather = (f32, f32, u32);

const SUNNY: Weather = (-6.5, 370.0, 8_640);
const NIGHT: Weather = (-18.0, -60.0, 12_960);
const WARM: Weather = (4.0, 300.0, 8_640);

/// What the snow's surface is like from 600 to 720.
#[derive(Debug, Clone, Copy, Default)]
struct Surface {
    /// Columns whose top is dry snow, slush, a crust, ice, water.
    dry: usize,
    slush: usize,
    crust: usize,
    ice: usize,
    water: usize,
    /// Rows of it over the ground, and the water in a column, kg/m3.
    deep: f32,
    held: f32,
    /// The part of that water that is melted.
    wept: f32,
    /// Rows of water and of ice in all columns.
    wet: usize,
    hard: usize,
}

fn surface(g: &World) -> Surface {
    let mut s = Surface::default();
    let mut water = 0;
    for x in 600..720 {
        let column: Vec<Cell> = (ground(x) - 40..ground(x))
            .map(|y| cell(g, x, y))
            .filter(|c| c.mat >= SNOW)
            .collect();
        let Some(c) = column.first() else { continue };
        *match c.mat {
            SNOW | PACKED if c.h > 0.0 => &mut s.slush,
            SNOW => &mut s.dry,
            PACKED => &mut s.crust,
            ICE => &mut s.ice,
            _ => &mut s.water,
        } += 1;
        s.deep += column.len() as f32 / 120.0;
        let wept = |c: &Cell| c.mass as f32 * (c.h / MELT).clamp(0.0, 1.0);
        s.wept += column.iter().map(wept).sum::<f32>() / 120.0;
        water += column.iter().map(|c| c.mass as u32).sum::<u32>();
        s.wet += column.iter().filter(|c| c.mat == WATER).count();
        s.hard += column.iter().filter(|c| c.mat == ICE).count();
    }
    s.held = water as f32 / 120.0;
    s
}

/// The same weather, stepped through and slept through.
fn both(weather: &[Weather]) -> [Surface; 2] {
    [false, true].map(|away| {
        let mut g = new(640, 384, 700);
        g.set_ambient(-6.5);
        for _ in 0..600 {
            g.step();
        }
        if away {
            g.move_by(50, 0);
        }
        for &(air, sun, steps) in weather {
            g.set_ambient(air);
            g.sky = sun;
            for _ in 0..steps {
                g.step();
            }
        }
        if away {
            g.move_by(-50, 0);
        }
        g.step();
        surface(&g)
    })
}

/// Five weathers: ten hours of day, or a night.
const FIVE: [(&str, Weather); 5] = [
    ("-6.5, sun 370", SUNNY),
    ("-10, sun 370", (-10.0, 370.0, 8_640)),
    ("+3, sun 400", (3.0, 400.0, 8_640)),
    ("+3, no sun", (3.0, 0.0, 8_640)),
    ("a night at -15", (-15.0, 0.0, 12_960)),
];

/// The sun melts what is left of it once the surface gave the air its 10 W/m2
/// for each degree, live and in a catch-up. A row of the 12.5 goes by settling
/// alone. The rows left, and the melted part of the water in a column.
#[test]
fn five_weathers_melt_what_they_should() {
    let expected = [
        (10.0..11.0, 100.0..300.0),
        (11.2..12.0, 0.0..1.0),
        (6.0..7.5, 700.0..1100.0),
        (11.2..12.0, 0.0..20.0),
        (11.2..12.0, 0.0..1.0),
    ];
    for ((name, weather), (deep, wept)) in FIVE.into_iter().zip(expected) {
        for s in both(&[weather]) {
            assert!(
                deep.contains(&s.deep) && wept.contains(&s.wept),
                "{name}: {s:.1?}"
            );
            assert!((s.held - 2672.9).abs() < 3.0, "{name}: {s:.1?}");
            let top = if wept.end > 50.0 {
                s.slush
            } else {
                s.dry + s.slush
            };
            assert!(top > 100, "{name}: {s:.1?}");
            assert!(wept.end > 1.0 || s.dry == 120, "{name}: {s:.1?}");
        }
    }
}

/// `--release -- --ignored --nocapture` prints what five weathers melt.
#[test]
#[ignore = "a measure, not a check"]
fn what_five_weathers_melt() {
    let [start, _] = both(&[]);
    println!("start   {start:.1?}");
    for (name, weather) in FIVE {
        let [here, away] = both(&[weather]);
        println!("{name}\n   stepped {here:.1?}\n   slept   {away:.1?}");
    }
}

/// `--release -- --ignored --nocapture` prints how near it is.
#[test]
#[ignore = "a measure, not a check"]
fn how_near_the_sun_is() {
    let days = [SUNNY, NIGHT].repeat(3);
    let cases: [(&str, &[Weather]); 9] = [
        ("an hour of sun", &[(-6.5, 370.0, 1_000)]),
        ("some hours of sun", &[(-6.5, 370.0, 3_000)]),
        ("a cold sunny day", &[SUNNY]),
        ("the same at -2", &[(-2.0, 370.0, 8_640)]),
        ("the same at -12", &[(-12.0, 370.0, 8_640)]),
        ("a sunny day, a night", &[SUNNY, NIGHT]),
        ("a night, a sunny day", &[NIGHT, SUNNY]),
        ("three days and nights", &days),
        ("a warm day", &[WARM]),
    ];
    for (name, weather) in cases {
        let [here, away] = both(weather);
        println!("{name}\n   stepped {here:.1?}\n   slept   {away:.1?}");
    }
}

/// The top pixel of the snow, its depth (within `far` rows) and the water in
/// it.
fn alike(weather: &[Weather], far: f32, top: fn(&Surface) -> usize) {
    let [here, away] = both(weather);
    let said = format!("{weather:?}\nstepped {here:.1?}\nslept   {away:.1?}");
    assert!(top(&here) > 100 && top(&away) > 100, "{said}");
    // No film of water, no line of ice.
    assert!(away.ice + away.water <= 6, "{said}");
    assert!(away.wet <= 6 && away.hard <= here.hard + 6, "{said}");
    assert!((here.deep - away.deep).abs() <= far, "{said}");
    assert!((here.held - away.held).abs() <= 3.0, "{said}");
}

#[test]
fn a_cold_sunny_day_leaves_no_film_on_snow() {
    for steps in [1_000, 3_000, SUNNY.2] {
        alike(&[(SUNNY.0, SUNNY.1, steps)], 1.0, |s| s.slush);
    }
}

#[test]
fn a_night_after_a_sunny_day_leaves_a_crust() {
    alike(&[SUNNY, NIGHT], 1.0, |s| s.crust);
}

#[test]
fn a_warm_day_leaves_wet_snow() {
    alike(&[WARM], 1.0, |s| s.slush);
}

#[test]
fn the_sun_after_a_night_melts_its_crust() {
    alike(&[NIGHT, SUNNY], 1.5, |s| s.slush);
}
