//! How walkers keep clear of each other (ADR-165): reciprocal velocity
//! obstacles, as in "Reciprocal n-body Collision Avoidance" (van den Berg,
//! Guy, Lin, Manocha, 2011).
//!
//! Each neighbour leaves a half of all velocities free: those that miss it
//! for a while, if it does its part too. Of what all of them leave, a walker
//! takes the velocity nearest to the one it wants.
//!
//! Only sums, products and roots, in one order: every machine steers alike.

use glam::Vec2;

/// How far ahead, in seconds, they see each other.
const AHEAD: f32 = 0.6;
/// How fast, in seconds, two that lie on each other part.
const PART: f32 = 0.15;
/// The most neighbours one looks at, the nearest ones.
const NEIGHBOURS: usize = 10;
/// Everyone keeps this much to the right: two that meet head on would
/// otherwise wait for each other.
const RIGHT: f32 = 0.06;
/// What is as good as zero.
const SMALL: f32 = 1e-5;

/// One of them, at a step.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Body {
    pub at: Vec2,
    /// How it moved in the last step.
    pub velocity: Vec2,
    /// Where it would go on its own.
    pub wanted: Vec2,
    pub radius: f32,
    /// The fastest it goes.
    pub speed: f32,
    /// Only those on one map meet.
    pub map: usize,
    /// One that stands does not make way: the others go all the way round.
    pub walks: bool,
}

/// What is free beside a line: the velocities to its left.
#[derive(Debug, Clone, Copy)]
struct Line {
    point: Vec2,
    along: Vec2,
}

/// The velocity each of `all` takes. `None`s are not there.
pub(crate) fn steer(all: &[Option<Body>]) -> Vec<Vec2> {
    // From left to right, to find the neighbours of each.
    let mut order: Vec<(f32, usize)> = (all.iter().enumerate())
        .filter_map(|(i, b)| Some((b.as_ref()?.at.x, i)))
        .collect();
    order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let there = || all.iter().flatten();
    let widest = there().map(|b| b.radius).fold(0.0, f32::max);
    let fastest = there()
        .map(|b| b.velocity.length().max(b.speed))
        .fold(0.0, f32::max);
    let mut out: Vec<Vec2> = (all.iter())
        .map(|b| b.map_or(Vec2::ZERO, |b| b.wanted))
        .collect();
    let mut near: Vec<(f32, usize)> = Vec::new();
    let mut lines = Vec::new();
    for (place, &(x, i)) in order.iter().enumerate() {
        let Some(me) = all[i].filter(|b| b.walks) else {
            continue;
        };
        let far = me.radius + widest + (me.speed + fastest) * AHEAD;
        near.clear();
        let mut meet = |j: usize| {
            let Some(other) = all[j].filter(|b| b.map == me.map) else {
                return;
            };
            let d = me.at.distance_squared(other.at);
            let reach = me.radius
                + other.radius
                + (me.speed + other.speed.max(other.velocity.length())) * AHEAD;
            if d <= reach * reach {
                near.push((d, j));
            }
        };
        let close = |e: &&(f32, usize)| (e.0 - x).abs() <= far;
        (order[..place].iter().rev().take_while(close)).for_each(|e| meet(e.1));
        (order[place + 1..].iter().take_while(close)).for_each(|e| meet(e.1));
        if near.is_empty() {
            continue;
        }
        near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.truncate(NEIGHBOURS);
        lines.clear();
        lines.extend(
            (near.iter()).filter_map(|&(_, j)| Some(line(&me, all[j].as_ref()?, apart(i, j)))),
        );
        // Right of where it goes, on a screen: y points down.
        let wanted = me.wanted + Vec2::new(-me.wanted.y, me.wanted.x) * RIGHT;
        out[i] = best(&lines, me.speed, wanted.clamp_length_max(me.speed));
    }
    out
}

/// Which way `i` leaves `j` when both are at one place: each pair its own,
/// and `j` goes the other way.
fn apart(i: usize, j: usize) -> Vec2 {
    let place = |k: usize| Vec2::new((k % 7) as f32, (k / 7) as f32 + (k % 7) as f32 * 0.37);
    (place(i) - place(j)).normalize_or(Vec2::X)
}

/// What `other` leaves free for `me`.
fn line(me: &Body, other: &Body, apart: Vec2) -> Line {
    let between = other.at - me.at;
    let velocity = me.velocity - other.velocity;
    let far = between.length_squared();
    let sum = me.radius + other.radius;
    let (along, turn);
    let round = |seconds: f32| {
        // Off the circle of velocities that meet within `seconds`.
        let w = velocity - between / seconds;
        let long = w.length();
        let out = if long > SMALL && far > SMALL {
            w / long
        } else {
            apart
        };
        (Vec2::new(out.y, -out.x), out * (sum / seconds - long))
    };
    if far > sum * sum {
        let w = velocity - between / AHEAD;
        let ahead = w.dot(between);
        if ahead < 0.0 && ahead * ahead > sum * sum * w.length_squared() {
            (along, turn) = round(AHEAD);
        } else {
            // Past one of its two sides.
            let leg = (far - sum * sum).sqrt();
            let (b, s) = (between, sum);
            along = if b.perp_dot(w) > 0.0 {
                Vec2::new(b.x * leg - b.y * s, b.x * s + b.y * leg) / far
            } else {
                -Vec2::new(b.x * leg + b.y * s, -b.x * s + b.y * leg) / far
            };
            turn = along * velocity.dot(along) - velocity;
        }
    } else {
        (along, turn) = round(PART);
    }
    let share = if other.walks { 0.5 } else { 1.0 };
    Line {
        point: me.velocity + turn * share,
        along,
    }
}

/// The velocity nearest to `wanted`, no faster than `speed`, that all
/// `lines` leave; where they leave none, the one least far on a wrong side.
fn best(lines: &[Line], speed: f32, wanted: Vec2) -> Vec2 {
    match inside(lines, speed, wanted, false) {
        Ok(v) => v,
        Err((bad, v)) => least_bad(lines, bad, speed, v),
    }
}

/// `Err` has the first line that leaves nothing, and the best without it.
/// With `as_far`, `wanted` is a way to go as far as one can.
fn inside(lines: &[Line], speed: f32, wanted: Vec2, as_far: bool) -> Result<Vec2, (usize, Vec2)> {
    let mut v = if as_far { wanted * speed } else { wanted };
    for (i, l) in lines.iter().enumerate() {
        if l.along.perp_dot(l.point - v) > 0.0 {
            match on_line(lines, i, speed, wanted, as_far) {
                Some(found) => v = found,
                None => return Err((i, v)),
            }
        }
    }
    Ok(v)
}

/// The best place on line `i`, among the lines before it.
fn on_line(lines: &[Line], i: usize, speed: f32, wanted: Vec2, as_far: bool) -> Option<Vec2> {
    let l = lines[i];
    let dot = l.point.dot(l.along);
    let root = dot * dot + speed * speed - l.point.length_squared();
    if root < 0.0 {
        return None;
    }
    let root = root.sqrt();
    let (mut low, mut high) = (-dot - root, -dot + root);
    for other in &lines[..i] {
        let down = l.along.perp_dot(other.along);
        let up = other.along.perp_dot(l.point - other.point);
        if down.abs() <= SMALL {
            if up < 0.0 {
                return None;
            }
            continue;
        }
        let t = up / down;
        if down >= 0.0 {
            high = high.min(t);
        } else {
            low = low.max(t);
        }
        if low > high {
            return None;
        }
    }
    let t = if as_far {
        if wanted.dot(l.along) > 0.0 { high } else { low }
    } else {
        l.along.dot(wanted - l.point).max(low).min(high)
    };
    Some(l.point + l.along * t)
}

fn least_bad(lines: &[Line], first: usize, speed: f32, mut v: Vec2) -> Vec2 {
    let mut far = 0.0;
    let mut between = Vec::new();
    for (i, l) in lines.iter().enumerate().skip(first) {
        if l.along.perp_dot(l.point - v) <= far {
            continue;
        }
        between.clear();
        for other in &lines[..i] {
            let cross = l.along.perp_dot(other.along);
            let point = if cross.abs() <= SMALL {
                if l.along.dot(other.along) > 0.0 {
                    continue;
                }
                (l.point + other.point) * 0.5
            } else {
                l.point + l.along * (other.along.perp_dot(l.point - other.point) / cross)
            };
            let along = (other.along - l.along).normalize_or_zero();
            between.push(Line { point, along });
        }
        let out = Vec2::new(-l.along.y, l.along.x);
        // Without one the last bits are to blame: what there is stays.
        if let Ok(found) = inside(&between, speed, out, true) {
            v = found;
        }
        far = l.along.perp_dot(l.point - v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn body(at: Vec2, radius: f32) -> Body {
        Body {
            at,
            velocity: Vec2::ZERO,
            wanted: Vec2::ZERO,
            radius,
            speed: 100.0,
            map: 0,
            walks: true,
        }
    }

    /// Walks `all` to their `goals`; the nearest two ever came, as a share
    /// of their two radiuses, and the steps it took.
    fn walk(all: &mut [Body], goals: &[Vec2], steps: usize) -> (f32, usize) {
        let mut nearest = f32::INFINITY;
        for step in 0..steps {
            for (b, goal) in all.iter_mut().zip(goals) {
                b.wanted = ((*goal - b.at) / DT).clamp_length_max(b.speed);
            }
            let list: Vec<_> = all.iter().copied().map(Some).collect();
            for (b, v) in all.iter_mut().zip(steer(&list)) {
                assert!(v.length() <= b.speed * 1.001, "{v}");
                if b.walks {
                    b.velocity = v;
                    b.at += v * DT;
                }
            }
            for i in 0..all.len() {
                for j in 0..i {
                    let sum = all[i].radius + all[j].radius;
                    nearest = nearest.min(all[i].at.distance(all[j].at) / sum);
                }
            }
            let there = |(b, g): (&Body, &Vec2)| !b.walks || b.at.distance(*g) < 1.0;
            if all.iter().zip(goals).all(there) {
                return (nearest, step);
            }
        }
        (nearest, steps)
    }

    #[test]
    fn two_head_on_pass_each_other() {
        for turn in 0..16 {
            let way = Vec2::from_angle(turn as f32 * 0.4);
            let (a, b) = (way * -100.0, way * 100.0);
            let mut all = [body(a, 8.0), body(b, 8.0)];
            let (near, steps) = walk(&mut all, &[b, a], 600);
            assert!(near > 0.97, "{turn}: {near}");
            // 120 steps on its own.
            assert!(steps < 150, "{turn}: {steps}");
        }
    }

    #[test]
    fn one_that_stands_is_walked_round() {
        let mut still = body(Vec2::ZERO, 12.0);
        still.walks = false;
        let mut all = [body(Vec2::new(-100.0, 0.0), 8.0), still];
        let (near, steps) = walk(&mut all, &[Vec2::new(100.0, 0.0), Vec2::ZERO], 600);
        assert!(near > 0.97 && steps < 160, "{near} {steps}");
        assert_eq!(all[1].at, Vec2::ZERO);
    }

    /// Everyone to the other side of a ring, through its middle.
    #[test]
    fn a_ring_changes_sides() {
        let place = |i: usize| Vec2::from_angle(i as f32 / 24.0 * std::f32::consts::TAU) * 200.0;
        let mut all: Vec<Body> = (0..24).map(|i| body(place(i), 8.0)).collect();
        let goals: Vec<Vec2> = (0..24).map(|i| -place(i)).collect();
        let (near, steps) = walk(&mut all, &goals, 1200);
        assert!(near > 0.9 && steps < 600, "{near} {steps}");
    }

    #[test]
    fn a_heap_at_one_place_parts() {
        let mut all = vec![body(Vec2::new(40.0, 40.0), 8.0); 30];
        for _ in 0..240 {
            let list: Vec<_> = all.iter().copied().map(Some).collect();
            for (b, v) in all.iter_mut().zip(steer(&list)) {
                b.velocity = v;
                b.at += v * DT;
            }
        }
        for i in 0..all.len() {
            for j in 0..i {
                let far = all[i].at.distance(all[j].at);
                assert!(far > 15.5, "{i} {j}: {far}");
            }
            // And then they stand.
            assert!(all[i].velocity.length() < 2.0, "{}", all[i].velocity);
        }
    }

    #[test]
    fn others_on_another_map_are_not_met() {
        let (a, b) = (Vec2::new(-20.0, 0.0), Vec2::new(20.0, 0.0));
        let mut all = [body(a, 8.0), body(b, 8.0)];
        all[0].wanted = Vec2::X * 100.0;
        let at = |all: &[Body]| steer(&all.iter().copied().map(Some).collect::<Vec<_>>())[0];
        assert_ne!(at(&all), all[0].wanted);
        all[1].map = 1;
        assert_eq!(at(&all), all[0].wanted);
    }
}
