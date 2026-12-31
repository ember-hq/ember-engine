//! Bodies that hold matter back, on the living ground: what they move stays
//! what it was, and the ground they leave alone stays as it lies.

use ember_matter::{mats::*, *};

/// Bits of soil: thawed, loose, cut (`ground.rs`).
const WARM: u8 = 1 << 3;
const LOOSE: u8 = 1 << 4;
const CUT: u8 = 1 << 5;

fn world(air: f32) -> World {
    let mut g = World::new(128, 96, 7, air);
    g.set_heat_every(4);
    g.set_water_speed(4.0);
    g
}
fn put(g: &mut World, x: i32, y: i32, w: i32, h: i32, name: &str) {
    g.fill_rect(x, y, w, h, stuff(name).unwrap());
}
/// A box of `w` x `h` with its corner at `x`, `y`, that goes at `speed`
/// pixels a second.
fn body(g: &mut World, at: [i32; 4], speed: [f32; 2], kg: f32) -> Pushed {
    let [x, y, w, h] = at;
    let (dx, dy) = (speed[0] / 60.0, speed[1] / 60.0);
    let far = 4;
    let mut cells = g.cells(x - far, y - far, x + w + far, y + h + far).unwrap();
    for row in y..y + h {
        cells.cover(row, x, x + w);
        cells.sweep(row + dy as i32, x + dx as i32, x + w + dx as i32);
    }
    let motion = Motion {
        speed,
        goes: speed,
        centre: [x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0],
        mass: kg,
        metre: 24.0,
        ..Motion::default()
    };
    g.cover(1, cells, &motion)
}
/// Every cell that is matter, with all of its bits, in an order of its own.
fn all(g: &World) -> Vec<(u8, u8, u16, u32)> {
    let held = g.cells.iter().filter(|c| !open(c.mat) && c.mat != BODY);
    let mut all: Vec<_> = held
        .map(|c| (c.mat, c.life, c.mass, c.h.to_bits()))
        .collect();
    all.sort_unstable();
    all
}

#[test]
fn what_is_pushed_keeps_all_of_its_bits() {
    let mut g = world(-4.0);
    put(&mut g, 1, 60, 126, 35, "stone");
    // A heap of three layers, some of it with frost on it, and drops in it
    // that have fallen for a while.
    for (x, name) in [(40, "clay"), (50, "turf"), (60, "gravel")] {
        g.pour_circle(x as f32, 52.0, 7.0, stuff(name).unwrap());
    }
    for (i, c) in g.cells.iter_mut().enumerate() {
        if c.mat == SOIL {
            assert_eq!(c.life & (LOOSE | WARM), LOOSE | WARM);
            c.life += (i % 6) as u8;
        } else if c.mat == AIR && i % 7 == 0 && (50..56).contains(&(i / 128)) {
            *c = Cell {
                mat: WATER,
                life: (i % 5) as u8 + 1,
                mass: 700,
                h: 180.0,
            };
        }
    }
    let before = all(&g);
    let pushed = body(&mut g, [36, 44, 30, 12], [0.0, 240.0], 300.0);
    assert!(pushed.mass > 100_000.0, "{pushed:?}");
    let on_it = (36..66).flat_map(|x| (44..56).map(move |y| y * 128 + x));
    let mixed = on_it.filter(|&p| g.cells[p].mat != BODY).count();
    assert_eq!(mixed, 0, "all of it found room");
    let after = all(&g);
    // Water may share a pixel; all else is there to the last bit.
    let solid = |all: &[(u8, u8, u16, u32)]| -> Vec<_> {
        all.iter().copied().filter(|c| c.0 != WATER).collect()
    };
    assert_eq!(solid(&before), solid(&after));
    let water = |all: &[(u8, u8, u16, u32)]| -> u32 {
        (all.iter().filter(|c| c.0 == WATER))
            .map(|c| c.2 as u32)
            .sum()
    };
    assert_eq!(water(&before), water(&after));
}

/// Along thawed, layered ground with a cliff and stones in it, down the
/// cliff and away: the ground is the same to the last bit, and nobody hears
/// a thing.
#[test]
fn undisturbed_ground_stays_and_nothing_is_told() {
    let mut g = world(6.0);
    g.set_ground(Some(6.0), 0.0);
    put(&mut g, 1, 40, 60, 55, "soil");
    put(&mut g, 61, 70, 66, 25, "soil");
    g.layer_soil(0, 128);
    for _ in 0..400 {
        g.step();
    }
    g.listen(true);
    let bits = |g: &World| -> Vec<(u8, u8, u16)> {
        g.cells.iter().map(|c| (c.mat, c.life, c.mass)).collect()
    };
    let before = bits(&g);
    let mut told = Vec::new();
    for t in 0..240 {
        // On the high ground, over its edge, down along it, and off.
        let (x, y) = match t {
            0..90 => (10 + t / 2, 30),
            90..150 => (61, 30 + (t - 90) / 2),
            _ => (61 + (t - 150) / 2, 60),
        };
        body(&mut g, [x, y, 16, 10], [30.0, 0.0], 100.0);
        g.keep_out();
        g.step();
        let mut events = Vec::new();
        g.events(&mut events);
        told.extend(events);
    }
    g.uncover(1);
    for _ in 0..120 {
        g.step();
    }
    g.events(&mut told);
    assert!(told.is_empty(), "{told:?}");
    let after = bits(&g);
    let other = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert_eq!(other, 0, "pixels changed");
    assert!(
        !after
            .iter()
            .any(|c| c.0 == SOIL && c.1 & (LOOSE | CUT) != 0)
    );
}

/// A lump of frozen soil round a stone comes down on a body, lies on it as it
/// was, goes up with it, and falls when the body is gone.
#[test]
fn a_lump_lies_on_a_body_and_rises_with_it() {
    let mut g = world(-6.0);
    put(&mut g, 1, 80, 126, 15, "stone");
    let flat = [40, 60, 20, 6];
    body(&mut g, flat, [0.0; 2], 50.0);
    put(&mut g, 46, 40, 6, 4, "clay");
    // The stones of the ground have this for their water.
    let stone = Cell {
        mat: STONE,
        life: 0,
        mass: 1,
        h: -6.0,
    };
    g.put(48, 41, stone);
    let lump = |g: &World| -> Vec<(i32, i32)> {
        (0..96 * 128)
            .filter(|&p| matches!(g.cells[p as usize].mat, SOIL | STONE) && p / 128 < 80)
            .filter(|p| p % 128 > 0 && p % 128 < 127)
            .map(|p| (p % 128, p / 128))
            .collect()
    };
    // Beside a wall of a body it does not hang on it either.
    let wall = g.cells(52, 30, 56, 60).map(|mut c| {
        (30..60).for_each(|y| c.cover(y, 52, 56));
        c
    });
    let firm = Motion {
        firm: true,
        ..Motion::default()
    };
    g.cover(2, wall.unwrap(), &firm);
    let was = lump(&g);
    assert_eq!(was.len(), 24);
    for _ in 0..600 {
        g.step();
    }
    let down: Vec<_> = was.iter().map(|(x, y)| (*x, y + 16)).collect();
    assert_eq!(lump(&g), down, "it lies on the body");
    // Up two pixels, one at a time.
    for n in 1..=2 {
        body(&mut g, [40, 60 - n, 20, 6], [0.0, -30.0], 50.0);
        let up: Vec<_> = down.iter().map(|(x, y)| (*x, y - n)).collect();
        assert_eq!(lump(&g), up);
    }
    assert_eq!(g.cells[(41 + 14) * 128 + 48], stone);
    g.uncover(1);
    for _ in 0..900 {
        g.step();
    }
    let end: Vec<_> = was.iter().map(|(x, y)| (*x, y + 36)).collect();
    assert_eq!(lump(&g), end, "it fell to the ground");
}

/// These are in the files of players: never change one, only add.
#[test]
fn saved_codes_never_change() {
    let codes = [
        (AIR, 0),
        (SMOKE, 1),
        (STEAM, 2),
        (FIRE, 3),
        (SOIL, 4),
        (STONE, 5),
        (WOOD, 6),
        (CHAR, 7),
        (EMBER, 8),
        (ASH, 9),
        (SNOW, 10),
        (PACKED, 11),
        (ICE, 12),
        (WATER, 13),
    ];
    for (m, code) in codes {
        assert_eq!(saved_code(m), code);
        assert_eq!(from_saved_code(code), Some(m));
    }
    // Where a body is there is no matter to save.
    assert_eq!(saved_code(BODY), 0);
    assert_eq!(from_saved_code(14), None);
    assert_eq!(codes.len() + 1, COUNT, "give the new material a code here");
}

/// Snow on a tree is no ground: asked from under it, the ground is what lies
/// there, and a boot at its foot leaves the snow on it alone.
#[test]
fn what_is_under_a_body_can_be_asked() {
    let mut g = world(-4.0);
    put(&mut g, 1, 90, 126, 5, "stone");
    put(&mut g, 1, 86, 126, 4, "snow");
    body(&mut g, [60, 30, 8, 56], [0.0, 0.0], 300.0);
    put(&mut g, 60, 27, 8, 3, "snow");
    assert_eq!(g.surface(63), Some(27));
    assert_eq!(g.surface_from(63, 30), Some(86));
    assert_eq!(g.surface_from(63, 1000), None);
    assert_eq!(g.press_down_from(60, 8, 30), 8);
    assert_eq!(g.look(63, 27).unwrap().name, "snow");
    let y = g.surface_from(63, 30).unwrap() as i32; // (it sank under the boot)
    assert_eq!(g.look(63, y).unwrap().name, "packed snow");
}
