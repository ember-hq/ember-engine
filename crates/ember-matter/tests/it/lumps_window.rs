//! Lumps that fall in a world larger than its box: at the end of the part
//! that is stepped, and while the box moves.

use crate::valley;

use ember_matter::{mats::*, *};
use valley::*;

/// Where a slab is put, over the ground at 330 to 370.
const TOP: i32 = 220;
/// A slab of clay, so thin that it is frozen, in the air over world columns `x`, and how it lies now:
/// how many pixels, and x0, y0, x1, y1 in the world.
fn slab(g: &mut World, x: i32, w: i32) {
    let [cx, cy] = g.corner();
    g.fill_rect(x - cx, TOP - cy, w, 10, stuff("clay").unwrap());
}
fn at(g: &World) -> (usize, [i32; 4]) {
    let [cx, cy] = g.corner();
    let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    let mut n = 0;
    for p in 0..g.cells.len() {
        let (x, y) = ((p % g.w) as i32 + cx, (p / g.w) as i32 + cy);
        // Not the clay of the ground.
        if y < ground(x) - 1 && matches!(g.cells[p].mat, SOIL | STONE) {
            n += 1;
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    (n, b)
}
fn run(g: &mut World, steps: usize) {
    for _ in 0..steps {
        g.step();
        fill_earth(g);
    }
}

#[test]
fn the_end_of_the_box_holds_a_lump_until_it_moves() {
    let g = new_earth(640, 384, 670);
    let [cx, _] = g.corner();
    let edge = cx + 640 - 64;
    for far in [edge - 20, edge - 60] {
        let mut g = new_earth(640, 384, 670);
        slab(&mut g, far, 80);
        run(&mut g, 200);
        let (n, now) = at(&g);
        assert_eq!((n, now[1]), (800, TOP), "held at {far}");
        // Two blocks further it is all inside.
        g.move_by(2, 0);
        fill_earth(&mut g);
        run(&mut g, 400);
        let (n, now) = at(&g);
        assert_eq!(n, 800);
        assert_eq!((now[0], now[3] - now[1]), (far, 9), "in one piece");
        assert!(now[1] > TOP + 20, "it fell: {now:?}");
    }
}

#[test]
fn a_box_that_moves_does_not_part_a_falling_lump() {
    let play = |moves: bool| {
        let mut g = new_earth(640, 384, 670);
        slab(&mut g, 640, 100);
        for t in 0..400 {
            g.step();
            if moves && t % 7 == 3 {
                let by = [1, -1][(t / 7) % 2];
                g.move_by(by, 0);
                fill_earth(&mut g);
            }
            if moves && t == 20 {
                g.move_by(0, -1);
                fill_earth(&mut g);
            }
            let (n, now) = at(&g);
            assert_eq!((n, now[3] - now[1]), (1000, 9), "step {t}");
        }
        at(&g)
    };
    assert_eq!(play(true), play(false));
}

/// It leaves the part that is stepped, or the box, while it falls, and falls
/// on when it is back.
#[test]
fn a_lump_left_in_the_air_falls_when_the_box_is_back() {
    for by in [5, 20] {
        let mut g = new_earth(640, 384, 670);
        slab(&mut g, 500, 100);
        run(&mut g, 14);
        let mid = at(&g).1[1];
        assert!(mid > TOP, "it falls");
        g.move_by(by, 0);
        fill_earth(&mut g);
        run(&mut g, 300);
        g.move_by(-by, 0);
        fill_earth(&mut g);
        let (n, now) = at(&g);
        assert!(
            n == 1000 && now[1] - mid < 4,
            "{by}: {n} {now:?} from {mid}"
        );
        run(&mut g, 400);
        let (n, now) = at(&g);
        assert_eq!((n, now[0], now[3] - now[1]), (1000, 500, 9));
        assert!(now[1] > mid + 20, "{now:?} from {mid}");
    }
}

/// The frozen valley with its stones, walked along: none of it falls.
#[test]
fn the_valley_never_falls() {
    let mut g = new_earth(640, 384, 670);
    g.listen(true);
    let mut events = Vec::new();
    for t in 0..2400 {
        step_earth(&mut g, 670 + t);
        if t % 300 == 0 {
            g.wake_all();
        }
        g.events(&mut events);
        for e in &events {
            assert!(e.kind != Happening::Slumped, "{t}: {e:?}");
        }
    }
}
