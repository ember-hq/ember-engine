//! `NavAgent2D` (ADR-165): agents walk round walls and each other, say
//! when they arrived or cannot, and take odd games as they come. How two
//! make way for each other is tested in `src/nav/steer.rs`.

use crate::common::Harness;
use ember_core::Variant;
use ember_core::rng::Rng;
use ember_scene::{
    AgentArrived, AgentBlocked, CollisionShape2D, KinematicBody2D, NavAgent2D, NavMap2D, NavMode,
    Node, Node2D, NodeId, NodeName, NodeTree, ProcessMode, StaticBody2D, Timer,
};
use glam::Vec2;
use std::sync::{Arc, Mutex};

const DT: f32 = 1.0 / 60.0;

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

type Said = Arc<Mutex<Vec<(&'static str, NodeId)>>>;

struct World {
    tree: NodeTree,
    h: Harness,
    root: NodeId,
    said: Said,
}

impl World {
    fn empty() -> Self {
        let mut tree = NodeTree::with_root(Node2D::default());
        let root = tree.root().unwrap();
        let said = Said::default();
        let (a, b) = (said.clone(), said.clone());
        tree.connect::<AgentArrived>(root, move |_, s| {
            a.lock().unwrap().push(("arrived", s.agent))
        });
        tree.connect::<AgentBlocked>(root, move |_, s| {
            b.lock().unwrap().push(("blocked", s.agent))
        });
        let h = Harness::new();
        Self {
            tree,
            h,
            root,
            said,
        }
    }

    /// With a map of `size` from the origin.
    fn new(size: Vec2, mode: NavMode) -> (Self, NodeId) {
        let mut w = Self::empty();
        let map = w.map(Vec2::ZERO, size, 8.0);
        w.tree.get_as_mut::<NavMap2D>(map).unwrap().mode = mode;
        (w, map)
    }

    fn map(&mut self, at: Vec2, size: Vec2, radius: f32) -> NodeId {
        let mut map = NavMap2D::new().at(at);
        (map.size, map.cell_size, map.agent_radius) = (size, 8.0, radius);
        self.add(self.root, map)
    }

    fn add(&mut self, parent: NodeId, node: impl Node) -> NodeId {
        let id = self.tree.insert(node);
        self.tree.attach(id, parent).unwrap();
        id
    }

    fn wall(&mut self, at: Vec2, size: Vec2) -> NodeId {
        let id = self.add(self.root, StaticBody2D::new().at(at));
        self.add(id, CollisionShape2D::rect(size));
        id
    }

    /// A walker and its agent.
    fn walker(&mut self, at: Vec2) -> (NodeId, NodeId) {
        let body = self.add(self.root, Node2D::default().at(at));
        (body, self.add(body, NavAgent2D::new()))
    }

    fn agent(&mut self, id: NodeId) -> &mut NavAgent2D {
        self.tree.get_as_mut(id).unwrap()
    }

    fn at(&self, id: NodeId) -> Vec2 {
        self.tree.global_position(id)
    }

    fn step(&mut self) {
        self.tree.physics_process(&mut self.h.servers(), DT);
    }

    fn steps(&mut self, n: usize) {
        (0..n).for_each(|_| self.step());
    }

    /// Steps until `done`; how many.
    fn until(&mut self, most: usize, mut done: impl FnMut(&mut Self) -> bool) -> usize {
        for n in 0..most {
            if done(self) {
                return n;
            }
            self.step();
        }
        panic!("not done after {most} steps");
    }

    fn said(&self) -> Vec<(&'static str, NodeId)> {
        std::mem::take(&mut *self.said.lock().unwrap())
    }
}

const MODES: [NavMode; 2] = [NavMode::Grid, NavMode::Mesh];

#[test]
fn it_walks_its_parent_round_a_wall() {
    for mode in MODES {
        let (mut w, _) = World::new(v(320.0, 240.0), mode);
        w.wall(v(160.0, 80.0), v(16.0, 160.0));
        let (body, agent) = w.walker(v(40.0, 40.0));
        w.agent(agent).go_to(v(280.0, 40.0));
        assert!(w.agent(agent).is_walking());
        let mut last = w.at(body);
        let steps = w.until(900, |w| {
            let at = w.at(body);
            assert!(
                at.distance(last) <= 80.0 * DT * 1.01,
                "{mode:?}: a jump at {at}"
            );
            // Never in the wall.
            assert!((at.x - 160.0).abs() > 8.0 || at.y > 160.0, "{mode:?}: {at}");
            last = at;
            !w.agent(agent).is_walking()
        });
        // Down and up round it, without a stop.
        assert!(steps > 210 && steps < 330, "{mode:?}: {steps}");
        assert!(w.at(body).distance(v(280.0, 40.0)) <= 4.0);
        assert_eq!(w.said(), [("arrived", agent)]);
        assert_eq!(w.agent(agent).velocity, Vec2::ZERO);
        let at = w.at(body);
        w.steps(30);
        assert_eq!(w.at(body), at, "it stays");
        assert_eq!(w.said(), []);
    }
}

/// A `KinematicBody2D` goes by `move_and_slide`, and one whose body catches
/// on a corner the map does not see gets round it.
#[test]
fn a_body_goes_by_move_and_slide() {
    let (mut w, map) = World::new(v(320.0, 240.0), NavMode::Grid);
    w.tree.get_as_mut::<NavMap2D>(map).unwrap().cell_size = 16.0;
    w.wall(v(8.0, 72.0), v(16.0, 48.0));
    let body = w.add(w.root, KinematicBody2D::new().at(v(18.0, 160.0)));
    w.add(body, CollisionShape2D::rect(v(16.0, 16.0)));
    let agent = w.add(body, NavAgent2D::new());
    // Straight up it is free for its middle, and its side hits the wall.
    w.agent(agent).go_to(v(18.0, 20.0));
    w.until(400, |w| !w.agent(agent).is_walking());
    assert!(w.at(body).distance(v(18.0, 20.0)) <= 4.0, "{}", w.at(body));
    assert_eq!(w.said(), [("arrived", agent)]);
    // Standing, it leaves the body to others.
    let node = w.tree.get_as_mut::<KinematicBody2D>(body).unwrap();
    assert_eq!(node.velocity, Vec2::ZERO);
    node.velocity = v(5.0, 0.0);
    w.step();
    let node = w.tree.get_as::<KinematicBody2D>(body).unwrap();
    assert_eq!(node.velocity, v(5.0, 0.0));
}

#[test]
fn without_moves_parent_it_only_says_where() {
    let (mut w, _) = World::new(v(320.0, 240.0), NavMode::Grid);
    let (body, agent) = w.walker(v(40.0, 40.0));
    w.agent(agent).moves_parent = false;
    w.agent(agent).go_to(v(280.0, 40.0));
    w.steps(5);
    assert_eq!(w.at(body), v(40.0, 40.0));
    assert!((w.agent(agent).velocity - v(80.0, 0.0)).length() < 0.01);
    w.agent(agent).stop();
    w.steps(2);
    assert_eq!(w.agent(agent).velocity, Vec2::ZERO);
    assert_eq!(w.said(), []);
}

/// Done when: a wall put across the way is walked round within half a
/// second of `refresh`, by a hundred agents too, and `blocked` comes when
/// the last way closes.
#[test]
fn a_wall_across_the_way_is_walked_round() {
    for mode in MODES {
        let (mut w, map) = World::new(v(640.0, 640.0), mode);
        // Two gates in a wall.
        for (at, long) in [(50.0, 100.0), (320.0, 360.0), (590.0, 100.0)] {
            w.wall(v(320.0, at), v(16.0, long));
        }
        let agents: Vec<(NodeId, NodeId)> = (0..100)
            .map(|i| {
                w.walker(v(
                    20.0 + (i % 5) as f32 * 20.0,
                    20.0 + (i / 5) as f32 * 30.0,
                ))
            })
            .collect();
        for (_, a) in &agents {
            w.agent(*a).avoids = false;
            w.agent(*a).go_to(v(620.0, 320.0));
        }
        w.steps(60);
        let gate = w.wall(v(320.0, 120.0), v(16.0, 40.0));
        let refresh = |w: &mut World| w.tree.get_as_mut::<NavMap2D>(map).unwrap().refresh();
        refresh(&mut w);
        w.steps(30);
        for (_, a) in &agents {
            let way = w.agent(*a).way().to_vec();
            assert!(!way.is_empty());
            // Nothing leads through the first gate any more.
            for p in way
                .windows(2)
                .filter(|p| (p[0].x - 320.0) * (p[1].x - 320.0) <= 0.0)
            {
                assert!(p[0].y.min(p[1].y) > 400.0, "{mode:?}: {way:?}");
            }
        }
        assert_eq!(w.said(), []);
        w.wall(v(320.0, 520.0), v(16.0, 40.0));
        refresh(&mut w);
        w.steps(30);
        let mut said = w.said();
        said.sort();
        let all: Vec<_> = agents.iter().map(|(_, a)| ("blocked", *a)).collect();
        assert_eq!(said, all, "{mode:?}");
        let (body, agent) = agents[0];
        assert!(w.agent(agent).is_blocked() && !w.agent(agent).is_walking());
        assert!(w.agent(agent).problem().contains("no way from"));
        let at = w.at(body);
        w.steps(20);
        assert_eq!(
            (w.at(body), w.said()),
            (at, vec![]),
            "it stands, and said so once"
        );
        // The first gate opens: on they go, unasked.
        w.tree.remove(gate);
        refresh(&mut w);
        w.until(1500, |w| {
            !w.agent(agent).is_walking() && !w.agent(agent).is_blocked()
        });
        assert!(w.at(body).distance(v(620.0, 320.0)) <= 4.0);
    }
}

#[test]
fn it_follows_a_node_and_waits_beside_it() {
    let (mut w, _) = World::new(v(640.0, 320.0), NavMode::Grid);
    w.wall(v(320.0, 100.0), v(16.0, 200.0));
    let prey = w.add(w.root, Node2D::default().at(v(200.0, 40.0)));
    let (body, agent) = w.walker(v(40.0, 40.0));
    w.agent(agent).stop_distance = 30.0;
    w.agent(agent).follow(prey);
    w.until(200, |w| !w.agent(agent).is_walking());
    let far = w.at(body).distance(v(200.0, 40.0));
    assert!(far <= 30.0 && far > 28.0, "{far}");
    assert_eq!(w.said(), [("arrived", agent)]);
    w.steps(30);
    assert_eq!(w.said(), []);
    // Round the wall, slower than the agent: it comes up behind it again.
    for i in 0..600 {
        let down = (i as f32).min(250.0);
        let right = (i as f32 - 250.0).max(0.0);
        let to = v(200.0 + right * 0.9, 40.0 + down);
        let node = w.tree.get_as_mut::<Node2D>(prey).unwrap();
        node.transform.position = to;
        w.step();
        assert!(w.at(body).distance(to) < 60.0, "step {i}");
    }
    w.until(100, |w| !w.agent(agent).is_walking());
    // A little move does not stir it.
    assert!(w.at(body).distance(w.at(prey)) <= 34.0);
    // Gone: it stands and says so once.
    w.said();
    w.tree.remove(prey);
    w.steps(5);
    assert_eq!(w.said(), [("blocked", agent)]);
    assert!(w.agent(agent).problem().contains("gone"));
    assert!(!w.agent(agent).is_walking());
}

/// A spot inside a wall is no place to go, but what leans on one is.
#[test]
fn what_leans_on_a_wall_is_reached_beside_it() {
    let (mut w, _) = World::new(v(320.0, 240.0), NavMode::Grid);
    w.wall(v(160.0, 120.0), v(100.0, 100.0));
    let (body, agent) = w.walker(v(40.0, 40.0));
    w.agent(agent).go_to(v(106.0, 120.0));
    w.until(300, |w| !w.agent(agent).is_walking());
    assert_eq!(w.said(), [("arrived", agent)]);
    assert!(w.at(body).distance(v(106.0, 120.0)) < 16.0);
    w.agent(agent).go_to(v(160.0, 120.0));
    w.steps(2);
    assert_eq!(w.said(), [("blocked", agent)]);
    // Another place that is none: it says so again. The same: it does not.
    w.agent(agent).go_to(v(160.0, 100.0));
    w.steps(2);
    assert_eq!(w.said(), [("blocked", agent)]);
    w.agent(agent).go_to(v(160.0, 100.0));
    w.steps(2);
    assert_eq!(w.said(), []);
}

/// A door it can only get to from one side: it goes to that side.
#[test]
fn a_closed_door_is_reached_from_this_side() {
    for mode in MODES {
        let (mut w, _) = World::new(v(320.0, 160.0), mode);
        w.wall(v(160.0, 30.0), v(12.0, 60.0));
        w.wall(v(160.0, 130.0), v(12.0, 60.0));
        w.wall(v(160.0, 80.0), v(8.0, 40.0));
        for x in [40.0, 280.0] {
            let (body, agent) = w.walker(v(x, 40.0));
            w.agent(agent).go_to(v(160.0, 80.0));
            w.until(300, |w| !w.agent(agent).is_walking());
            assert_eq!(w.said(), [("arrived", agent)], "{mode:?}");
            assert!(w.at(body).distance(v(160.0, 80.0)) < 24.0);
        }
    }
}

/// Of the maps it is on, the tightest it fits in; else the one it names.
#[test]
fn it_finds_its_map() {
    let mut w = World::empty();
    w.map(v(1000.0, 0.0), v(200.0, 200.0), 8.0);
    let wide = w.map(Vec2::ZERO, v(200.0, 200.0), 20.0);
    w.map(Vec2::ZERO, v(200.0, 200.0), 8.0);
    w.wall(v(100.0, 75.0), v(10.0, 150.0));
    let way = |w: &mut World, radius: f32, map: &str| {
        let (body, agent) = w.walker(v(50.0, 50.0));
        let a = w.agent(agent);
        (a.radius, a.avoids) = (radius, false);
        a.map = map.into();
        a.go_to(v(150.0, 50.0));
        w.step();
        let way = w.agent(agent).way().to_vec();
        w.tree.remove(body);
        way.iter().map(|p| p.y).fold(0.0, f32::max)
    };
    // How far below the wall it turns.
    let (small, large) = (way(&mut w, 8.0, ""), way(&mut w, 15.0, ""));
    assert!(small > 150.0 && small < 165.0, "{small}");
    assert!(large > 165.0, "{large}");
    w.tree.get_mut(wide).unwrap().set_name("Wide".into());
    assert_eq!(way(&mut w, 8.0, "../../Wide"), large);
    assert_eq!(way(&mut w, 30.0, ""), large, "the widest there is");
}

/// Everyone goes through one door, both ways or one way, and arrives.
#[test]
fn a_crowd_gets_through_a_narrow_door() {
    for mode in MODES {
        for both in [false, true] {
            for body in [false, true] {
                let (mut w, map) = World::new(v(480.0, 320.0), mode);
                // A door one agent wide.
                w.wall(v(240.0, 74.0), v(16.0, 148.0));
                w.wall(v(240.0, 246.0), v(16.0, 148.0));
                let _ = map;
                let mut goals = Vec::new();
                for i in 0..30 {
                    let place = v(30.0 + (i % 5) as f32 * 30.0, 60.0 + (i / 5) as f32 * 36.0);
                    let (mut from, mut to) = (place, v(480.0 - place.x, place.y));
                    if both && i % 2 == 1 {
                        std::mem::swap(&mut from, &mut to);
                    }
                    let (walker, agent) = if body {
                        // On no layer: they do not stop each other.
                        let mut k = KinematicBody2D::new().at(from);
                        k.collision_layer = 2;
                        let walker = w.add(w.root, k);
                        w.add(walker, CollisionShape2D::circle(8.0));
                        (walker, w.add(walker, NavAgent2D::new()))
                    } else {
                        w.walker(from)
                    };
                    w.agent(agent).go_to(to);
                    goals.push((walker, agent, to));
                }
                let steps = w.until(3600, |w| {
                    for (walker, ..) in &goals {
                        let at = w.at(*walker);
                        let in_wall = (at.x - 240.0).abs() < 8.0 && (at.y - 160.0).abs() > 12.0;
                        assert!(!in_wall, "{mode:?} {both} {body}: {at}");
                    }
                    goals.iter().all(|(_, a, _)| !w.agent(*a).is_walking())
                });
                println!("{mode:?} both {both} body {body}: {steps} steps");
                for (walker, _, to) in &goals {
                    assert!(w.at(*walker).distance(*to) < 40.0);
                }
                assert_eq!(w.said().len(), 30);
            }
        }
    }
}

/// All sent to one place: they settle round it and stand.
#[test]
fn a_crowd_settles_round_one_place() {
    for follow in [false, true] {
        let (mut w, _) = World::new(v(400.0, 400.0), NavMode::Grid);
        let prey = w.add(w.root, Node2D::default().at(v(200.0, 200.0)));
        let agents: Vec<(NodeId, NodeId)> = (0..40)
            .map(|i| {
                w.walker(v(
                    20.0 + (i % 8) as f32 * 50.0,
                    20.0 + (i / 8) as f32 * 80.0,
                ))
            })
            .collect();
        for (_, a) in &agents {
            if follow {
                w.agent(*a).follow(prey);
            } else {
                w.agent(*a).go_to(v(200.0, 200.0));
            }
        }
        let steps = w.until(1200, |w| {
            agents.iter().all(|(_, a)| !w.agent(*a).is_walking())
        });
        println!("follow {follow}: {steps} steps");
        let before: Vec<Vec2> = agents.iter().map(|(b, _)| w.at(*b)).collect();
        for (i, a) in before.iter().enumerate() {
            assert!(a.distance(v(200.0, 200.0)) < 100.0, "{a}");
            for b in &before[..i] {
                assert!(a.distance(*b) > 12.0, "{a} on {b}");
            }
        }
        assert_eq!(w.said().len(), 40);
        w.steps(120);
        let after: Vec<Vec2> = agents.iter().map(|(b, _)| w.at(*b)).collect();
        assert_eq!(before, after, "nobody stirs");
        assert_eq!(w.said(), []);
    }
}

/// One that was never sent anywhere is walked round, unless it is not to
/// be avoided.
#[test]
fn one_that_stands_is_walked_round() {
    for avoids in [true, false] {
        let (mut w, _) = World::new(v(320.0, 240.0), NavMode::Grid);
        let (_, idle) = w.walker(v(160.0, 100.0));
        w.agent(idle).avoids = avoids;
        let (body, agent) = w.walker(v(40.0, 100.0));
        w.agent(agent).go_to(v(280.0, 100.0));
        let mut nearest = f32::MAX;
        w.until(400, |w| {
            nearest = nearest.min(w.at(body).distance(v(160.0, 100.0)));
            !w.agent(agent).is_walking()
        });
        assert_eq!(nearest > 15.0, avoids, "{nearest}");
        assert_eq!(w.agent(idle).velocity, Vec2::ZERO);
    }
}

/// Two in a corridor one wide, and a heap on one spot.
#[test]
fn nobody_is_stuck_for_ever() {
    for mode in MODES {
        let (mut w, _) = World::new(v(400.0, 24.0), mode);
        w.wall(v(200.0, -4.0), v(400.0, 8.0));
        w.wall(v(200.0, 28.0), v(400.0, 8.0));
        let (a, b) = (v(20.0, 12.0), v(380.0, 12.0));
        let (one, two) = (w.walker(a), w.walker(b));
        w.agent(one.1).go_to(b);
        w.agent(two.1).go_to(a);
        let steps = w.until(900, |w| {
            !w.agent(one.1).is_walking() && !w.agent(two.1).is_walking()
        });
        println!("corridor {mode:?}: {steps} steps");
        assert!(w.at(one.0).distance(b) <= 4.0 && w.at(two.0).distance(a) <= 4.0);

        let (mut w, _) = World::new(v(400.0, 400.0), mode);
        let heap: Vec<_> = (0..20).map(|_| w.walker(v(200.0, 200.0))).collect();
        for (i, (_, a)) in heap.iter().enumerate() {
            w.agent(*a).go_to(v(20.0 + i as f32 * 19.0, 20.0));
        }
        w.until(900, |w| heap.iter().all(|(_, a)| !w.agent(*a).is_walking()));
        for (i, (b, _)) in heap.iter().enumerate() {
            assert!(w.at(*b).distance(v(20.0 + i as f32 * 19.0, 20.0)) < 20.0);
        }
    }
}

/// Done when: the same map and agents give the same steps twice.
#[test]
fn the_same_game_gives_the_same_steps() {
    let run = || {
        let (mut w, map) = World::new(v(600.0, 600.0), NavMode::Grid);
        let mut rng = Rng::new(5);
        let mut some = || v(rng.next_f32() * 600.0, rng.next_f32() * 600.0);
        for _ in 0..25 {
            w.wall(some(), v(40.0, 24.0));
        }
        let agents: Vec<_> = (0..40).map(|_| w.walker(some())).collect();
        for (_, a) in &agents {
            w.agent(*a).go_to(some());
        }
        let mut seen = Vec::new();
        for i in 0..400 {
            if i == 100 {
                w.wall(v(300.0, 300.0), v(200.0, 20.0));
                w.tree.get_as_mut::<NavMap2D>(map).unwrap().refresh();
            }
            w.step();
            seen.extend(
                agents
                    .iter()
                    .map(|(b, _)| w.at(*b).to_array().map(f32::to_bits)),
            );
        }
        let said: Vec<_> = w.said().iter().map(|(what, _)| *what).collect();
        (seen, said)
    };
    let first = run();
    assert!(first.1.len() > 20, "{}", first.1.len());
    assert!(first == run());
}

#[test]
fn a_paused_game_moves_nobody() {
    let (mut w, _) = World::new(v(320.0, 240.0), NavMode::Grid);
    let ((a, one), (b, two)) = (w.walker(v(40.0, 40.0)), w.walker(v(40.0, 140.0)));
    for agent in [one, two] {
        w.agent(agent).go_to(v(280.0, 100.0));
    }
    w.tree.set_process_mode(two, ProcessMode::Always);
    w.tree.set_paused(true);
    w.steps(30);
    assert_eq!(w.at(a), v(40.0, 40.0));
    assert!(w.at(b).distance(v(40.0, 140.0)) > 30.0);
    // A hit-stop holds everyone where they are, and then they go on.
    w.tree.set_paused(false);
    w.tree.set_time_scale(0.0);
    let at = w.at(b);
    w.steps(10);
    assert_eq!(w.at(b), at);
    w.tree.set_time_scale(1.0);
    w.steps(10);
    assert!(w.at(a).x > 45.0 && w.at(b).x > at.x);
}

/// Numbers that are none, nodes that go, maps that are not there: nobody
/// stops the game, and each says what is wrong once.
#[test]
fn odd_games_are_told_of_and_never_panic() {
    let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 0.0, 1e30];
    for mode in MODES {
        for x in odd {
            let (mut w, map) = World::new(v(320.0, 240.0), mode);
            w.wall(v(160.0, 80.0), v(16.0, 160.0));
            let (body, agent) = w.walker(v(40.0, 40.0));
            let (_, other) = w.walker(v(44.0, 40.0));
            w.agent(other).go_to(v(280.0, 40.0));
            for key in ["speed", "radius", "stop_distance"] {
                let a = w.agent(agent);
                let was = a.get_property(key).unwrap();
                a.set_property(key, &Variant::Float(x.into()));
                a.go_to(v(280.0, 40.0));
                w.steps(20);
                w.agent(agent).set_property(key, &was);
            }
            w.agent(agent).go_to(v(x, 40.0));
            w.steps(5);
            w.tree
                .get_as_mut::<Node2D>(body)
                .unwrap()
                .transform
                .position = v(x, x);
            w.steps(5);
            w.tree
                .get_as_mut::<Node2D>(body)
                .unwrap()
                .transform
                .position = v(40.0, 40.0);
            w.tree.get_as_mut::<NavMap2D>(map).unwrap().agent_radius = x;
            w.tree.get_as_mut::<NavMap2D>(map).unwrap().refresh();
            w.steps(5);
            w.tree.physics_process(&mut w.h.servers(), x);
            assert!(w.at(other).is_finite());
        }
        // Its map goes while it walks, and comes back.
        let (mut w, map) = World::new(v(320.0, 240.0), mode);
        let (body, agent) = w.walker(v(40.0, 40.0));
        w.agent(agent).go_to(v(280.0, 40.0));
        w.steps(10);
        w.tree.remove(map);
        w.steps(10);
        assert_eq!(w.said(), [("blocked", agent)]);
        assert!(w.agent(agent).problem().contains("no NavMap2D"));
        w.map(Vec2::ZERO, v(320.0, 240.0), 8.0);
        w.until(300, |w| {
            !w.agent(agent).is_walking() && !w.agent(agent).is_blocked()
        });
        assert!(w.at(body).x > 270.0);
        // A parent that is nowhere, one that is the root, and no place to
        // find.
        let timer = w.add(w.root, Timer::default());
        for parent in [timer, w.root] {
            let agent = w.add(parent, NavAgent2D::new().at(v(20.0, 20.0)));
            w.agent(agent).go_to(v(90.0, 20.0));
            w.steps(10);
        }
        let (_, agent) = w.walker(v(40.0, 40.0));
        w.agent(agent).map = "../Nowhere".into();
        w.agent(agent).go_to(v(90.0, 20.0));
        w.steps(3);
        assert!(w.agent(agent).problem().contains("../Nowhere"));
        // After itself it is there at once.
        w.agent(agent).map.clear();
        w.agent(agent).follow(agent);
        w.steps(3);
        assert!(!w.agent(agent).is_walking());
    }
}

/// From the side of a corner it was pushed behind, it looks again.
#[test]
fn put_somewhere_else_it_finds_its_way_from_there() {
    let (mut w, _) = World::new(v(320.0, 240.0), NavMode::Grid);
    w.wall(v(160.0, 80.0), v(16.0, 160.0));
    let (body, agent) = w.walker(v(280.0, 40.0));
    w.agent(agent).go_to(v(200.0, 40.0));
    w.steps(20);
    w.tree
        .get_as_mut::<Node2D>(body)
        .unwrap()
        .transform
        .position = v(40.0, 40.0);
    w.until(600, |w| !w.agent(agent).is_walking());
    assert!(w.at(body).distance(v(200.0, 40.0)) <= 4.0);
}

/// A search too long for one step goes on in the next ones, also when
/// others ask the map meanwhile or it changes every step.
#[test]
fn a_long_search_takes_several_steps() {
    for disturbed in [0, 1, 2] {
        let (mut w, map) = World::new(v(2400.0, 2400.0), NavMode::Grid);
        // Nearly all of the map is before the wall.
        w.wall(v(2200.0, 1150.0), v(16.0, 2300.0));
        let crumb = w.wall(v(2300.0, 1200.0), v(8.0, 8.0));
        let some: Vec<_> = (0..6)
            .map(|i| w.walker(v(1500.0 + 20.0 * i as f32, 40.0)))
            .collect();
        for (_, agent) in &some {
            w.agent(*agent).speed = 800.0;
            w.agent(*agent).go_to(v(2300.0, 40.0));
        }
        let mut steps = 0;
        let waited = w.until(2000, |w| {
            steps += 1;
            if disturbed == 1 {
                let map = w.tree.get_as_mut::<NavMap2D>(map).unwrap();
                let _ = map.path(v(40.0, 40.0), v(900.0, 600.0));
            } else if disturbed == 2 {
                let up = (steps % 2) as f32 * 40.0;
                w.tree
                    .get_as_mut::<StaticBody2D>(crumb)
                    .unwrap()
                    .transform
                    .position = v(2300.0, 1200.0 + up);
                w.tree.get_as_mut::<NavMap2D>(map).unwrap().refresh();
            }
            some.iter().all(|(_, a)| !w.agent(*a).way().is_empty())
        });
        assert!(waited > 6, "{disturbed}: {waited}");
        w.until(1500, |w| {
            some.iter().all(|(_, a)| !w.agent(*a).is_walking())
        });
        let said = w.said();
        assert!(
            said.iter().all(|s| s.0 == "arrived"),
            "{disturbed}: {said:?}"
        );
    }
}
