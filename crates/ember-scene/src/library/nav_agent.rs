//! `NavAgent2D`: walks its parent over a [`NavMap2D`], clear of the other
//! agents (ADR-165).
//!
//! All agents are steered at once, before the physics pass
//! (`NodeTree::steer_agents`): each finds its way, or waits for its turn to
//! look for one, then they keep clear of each other, then the map keeps
//! them out of its walls. So `velocity` is there for the scripts of the
//! same step, and the order of the nodes changes nothing but who is first.

use crate::nav::grid::Way;
use crate::nav::steer::{self, Body};
use crate::{KinematicBody2D, NavMap2D, Node, NodeContext, NodeId, NodeName, NodeTree, Servers};
use ember_core::math::Transform2D;
use ember_core::{Aabb, Variant};
use ember_macros::Node;
use glam::Vec2;
use std::cmp::Reverse;

/// Emitted by a [`NavAgent2D`] that came to where it was sent, or to the
/// node it follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentArrived {
    pub agent: NodeId,
}

/// Emitted by a [`NavAgent2D`] that has no way to where it was sent, or not
/// any more. [`NavAgent2D::problem`] says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentBlocked {
    pub agent: NodeId,
}

/// The most searches in a step, and the cells they may look at. One that
/// needs more goes on in the next step.
const SEARCHES: usize = 8;
const WORK: usize = 8_000;
/// How often a search begins again before it is done at once.
const PATIENCE: u32 = 4;
/// Seconds between two looks for a way to something that moves.
const AGAIN: f32 = 0.25;
/// Every so many seconds it asks itself whether it gets on.
const WINDOW: f32 = 0.5;
/// What is as near as being there, in pixels.
const THERE: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    Place(Vec2),
    Node(NodeId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Now {
    #[default]
    Idle,
    /// Waits for its first way.
    Looks,
    Walks,
    Arrived,
    Blocked,
}

/// What it is doing (not saved).
#[derive(Debug, Clone, Default)]
struct Walk {
    goal: Option<Goal>,
    now: Now,
    map: Option<NodeId>,
    /// From where it was to where it goes, and the point it heads for.
    way: Vec<Vec2>,
    next: usize,
    /// Where the goal was when the way was found, and the map's revision.
    goal_was: Vec2,
    revision: u64,
    /// Wants another way: for how many steps it has waited. The ones that
    /// cannot do without come first.
    waits: Option<u32>,
    urgent: bool,
    /// The ends of its search, while that goes on.
    begun: Option<(Vec2, Vec2)>,
    /// How often something came between, so that it began again.
    again: u32,
    /// Seconds until it may look again.
    rest: f32,
    /// Where it and the goal were when it arrived.
    stopped: (Vec2, Vec2),
    was_at: Option<Vec2>,
    /// The seconds since it last asked itself whether it gets on, and how
    /// long its way was then.
    since: f32,
    left: f32,
    /// For how many seconds it has not got on.
    stuck: f32,
    /// Its way keeps to the middles of the cells.
    wide: bool,
    /// For so many seconds it walks through the others.
    through: f32,
    problem: String,
    /// What to say in the log, and the kinds of things it said already.
    says: Option<String>,
    told: u8,
}

/// The kinds of things an agent says, each once.
const ODD_NUMBER: u8 = 1;
const NO_MAP: u8 = 2;
const NO_PLACE: u8 = 4;
const GONE: u8 = 8;
const PARENT: u8 = 16;

impl Walk {
    fn tell(&mut self, kind: u8, what: &str) {
        if self.told & kind == 0 {
            self.told |= kind;
            self.says = Some(what.into());
        }
    }
}

/// Walks the node it is a child of: round the walls of a [`NavMap2D`], and
/// clear of the other agents on it (ADR-165).
///
/// [`go_to`](Self::go_to) sends it to a place and [`follow`](Self::follow)
/// after a node. Each physics step `velocity` is where to go now. With
/// `moves_parent` it moves its parent by it: a `KinematicBody2D` with
/// `move_and_slide`, any other node by its position.
///
/// Its map is the node `map` names. Without one it takes, of the maps it is
/// on, the one with the smallest `agent_radius` it fits in; on none, the
/// nearest.
///
/// It looks for another way when its map changed, or when what it follows
/// moved; a few agents do so each step, the others wait for their turn.
///
/// It emits [`AgentArrived`] (`arrived` in a script) and [`AgentBlocked`]
/// (`blocked`). Blocked, it stands and goes on as soon as the map has a way
/// again.
#[derive(Node, Debug, Clone)]
#[class_name = "NavAgent2D"]
pub struct NavAgent2D {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// How fast it walks, in pixels a second.
    #[export]
    pub speed: f32,
    /// Half its width, in pixels: how far it keeps from the other agents. From
    /// walls it keeps the map's agent_radius.
    #[export]
    pub radius: f32,
    /// How near is near enough, in pixels: it stops there and emits arrived.
    #[export]
    pub stop_distance: f32,
    /// On: it moves its parent, a KinematicBody2D with move_and_slide, any
    /// other node by its position. Off: read velocity and move it yourself.
    #[export]
    pub moves_parent: bool,
    /// On: it and the other agents on its map keep clear of each other. Off:
    /// they walk through it, and it through them.
    #[export]
    pub avoids: bool,
    /// The path to its NavMap2D. Empty: the map it is on; of several, the one
    /// with the smallest agent_radius it fits in.
    #[export]
    pub map: String,
    /// Where to go now, in pixels a second. The agent sets it each physics
    /// step.
    #[export]
    pub velocity: Vec2,
    walk: Walk,
    /// It moved its parent in the last step.
    moving: bool,
}

impl Default for NavAgent2D {
    fn default() -> Self {
        Self {
            name: "NavAgent2D".into(),
            transform: Transform2D::IDENTITY,
            speed: 80.0,
            radius: 8.0,
            stop_distance: 4.0,
            moves_parent: true,
            avoids: true,
            map: String::new(),
            velocity: Vec2::ZERO,
            walk: Walk::default(),
            moving: false,
        }
    }
}

impl NavAgent2D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// Goes to a place of the world from the next physics step on. Calling
    /// it again with another place changes where it goes.
    pub fn go_to(&mut self, place: Vec2) {
        let near = self.radius.max(1.0);
        let same = match self.walk.goal {
            Some(Goal::Place(old)) => old.distance(place) <= near,
            _ => false,
        };
        self.head_for(Goal::Place(place), same);
    }

    /// Goes after `node` until [`stop`](Self::stop), and waits
    /// `stop_distance` from it while it stands.
    pub fn follow(&mut self, node: NodeId) {
        let goal = Goal::Node(node);
        self.head_for(goal, self.walk.goal == Some(goal));
    }

    fn head_for(&mut self, goal: Goal, same: bool) {
        let w = &mut self.walk;
        w.goal = Some(goal);
        let goes_on = match w.now {
            Now::Walks => true,
            Now::Blocked | Now::Looks => same,
            Now::Arrived => matches!(goal, Goal::Node(_)) && same,
            Now::Idle => false,
        };
        if !goes_on {
            w.now = Now::Looks;
            w.way.clear();
            w.map = None;
        }
        if !same {
            w.begun = None;
            w.wide = false;
            w.stuck = 0.0;
            w.rest = 0.0;
        }
    }

    /// Stops where it is and forgets where it was going. No signal.
    pub fn stop(&mut self) {
        self.velocity = Vec2::ZERO;
        self.walk = Walk {
            told: self.walk.told,
            was_at: self.walk.was_at,
            ..Walk::default()
        };
    }

    /// On its way: not stopped, arrived or blocked.
    pub fn is_walking(&self) -> bool {
        matches!(self.walk.now, Now::Looks | Now::Walks)
    }

    /// There is no way to where it was sent.
    pub fn is_blocked(&self) -> bool {
        self.walk.now == Now::Blocked
    }

    /// The points still before it, in the world: where it heads first.
    pub fn way(&self) -> &[Vec2] {
        self.walk.way.get(self.walk.next..).unwrap_or_default()
    }

    /// Why it is blocked, or what is wrong with it; empty when nothing is.
    pub fn problem(&self) -> &str {
        &self.walk.problem
    }

    /// Says in the log what there is to say.
    fn log(&mut self) {
        if let Some(says) = self.walk.says.take() {
            ember_core::log_warn!("⚠️  {}: {says}", self.name);
        }
    }
}

/// `v`, or 0 for what is no length, and no more than can be reckoned with.
fn length(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1e6)
    } else {
        0.0
    }
}

/// One agent during a step: what it does is out of its node meanwhile, so
/// that the maps can be asked.
struct Walker {
    id: NodeId,
    walk: Walk,
    avoids: bool,
    /// It is its turn to process.
    runs: bool,
    at: Vec2,
    velocity: Vec2,
    goal: Vec2,
    speed: f32,
    radius: f32,
    stop: f32,
    wanted: Vec2,
    /// Arrived or blocked in this step.
    signal: Option<Now>,
}

impl Walker {
    fn new(id: NodeId, agent: &mut NavAgent2D, runs: bool, at: Vec2, dt: f32) -> Self {
        let mut walk = std::mem::take(&mut agent.walk);
        for (name, v) in [
            ("speed", agent.speed),
            ("radius", agent.radius),
            ("stop_distance", agent.stop_distance),
        ] {
            if !(v >= 0.0 && v.is_finite()) {
                walk.tell(ODD_NUMBER, &format!("{name} is {v}: it counts as 0"));
            }
        }
        let (speed, radius) = (length(agent.speed), length(agent.radius));
        let moved = walk.was_at.map_or(Vec2::ZERO, |was| at - was);
        walk.was_at = Some(at);
        // Further than this it was put there, not walked.
        let far = (2.0 * speed * dt).max(4.0 * radius).max(32.0);
        Self {
            id,
            walk,
            avoids: agent.avoids,
            runs,
            at,
            velocity: if moved.length() <= far {
                moved / dt
            } else {
                Vec2::ZERO
            },
            goal: at,
            speed,
            radius,
            stop: length(agent.stop_distance),
            wanted: Vec2::ZERO,
            signal: None,
        }
    }

    fn block(&mut self, problem: String) {
        let w = &mut self.walk;
        w.way.clear();
        (w.waits, w.begun, w.again) = (None, None, 0);
        w.problem = problem;
        if w.now != Now::Blocked {
            w.now = Now::Blocked;
            self.signal = Some(Now::Blocked);
        }
    }

    fn arrive(&mut self) {
        let w = &mut self.walk;
        w.now = Now::Arrived;
        w.stopped = (self.at, self.goal);
        w.way.clear();
        (w.stuck, w.through, w.wide) = (0.0, 0.0, false);
        (w.waits, w.begun) = (None, None);
        self.wanted = Vec2::ZERO;
        self.signal = Some(Now::Arrived);
    }

    /// Takes the `way` found to `goal`.
    fn take(&mut self, way: Vec<Vec2>, goal: Vec2, revision: u64) {
        let w = &mut self.walk;
        (w.way, w.next) = (way, 1);
        (w.goal_was, w.revision) = (goal, revision);
        (w.waits, w.urgent, w.begun, w.again) = (None, false, None, 0);
        (w.rest, w.since) = (AGAIN, 0.0);
        w.now = Now::Walks;
        w.problem.clear();
    }

    /// Looks for a way, at `most` cells for now; how many cells that took.
    fn search(&mut self, map: &mut NavMap2D, most: usize) -> usize {
        // The search goes on from where it began. One that something always
        // comes between is done at once in the end, or it might never be.
        let (ends, most) = match self.walk.begun {
            Some(ends) if map.is_halfway() => (ends, most),
            Some(_) => {
                self.walk.again += 1;
                let most = if self.walk.again > PATIENCE {
                    usize::MAX
                } else {
                    most
                };
                ((self.at, self.goal), most)
            }
            None => ((self.at, self.goal), most),
        };
        let (at, goal) = ends;
        let (way, work) = map.way(at, goal, !self.walk.wide, most);
        match way {
            Way::NotYet => {
                self.walk.begun = Some(ends);
                return work;
            }
            Way::Found(way) => {
                self.take(way, goal, map.revision());
                // It walked on meanwhile.
                let w = &mut self.walk;
                if self.at != at && !map.sees(self.at, w.way[1], false) {
                    w.next = 0;
                }
                return work;
            }
            Way::Nowhere => {}
        }
        let w = &mut self.walk;
        (w.goal_was, w.revision, w.rest) = (goal, map.revision(), AGAIN);
        let name = map.name();
        self.block(if map.problem().is_empty() {
            format!("{name} has no way from {at} to {goal}")
        } else {
            format!("{name}: {}", map.problem())
        });
        work
    }

    /// Where it would go on its own, along its way.
    fn follow_way(&mut self, map: &mut NavMap2D, dt: f32) {
        let (at, goal, speed, stop) = (self.at, self.goal, self.speed, self.stop);
        let w = &mut self.walk;
        let Some(last) = w.way.len().checked_sub(1) else {
            return;
        };
        while w.next < last {
            let (corner, after) = (w.way[w.next], w.way[w.next + 1]);
            let d = at.distance(corner);
            let past = d <= speed * dt || (at - corner).dot(after - corner) > 0.0;
            if d > THERE && !(past && map.sees(at, after, false)) {
                break;
            }
            w.next += 1;
        }
        let to = w.way[w.next];
        let d = at.distance(to);
        let sees = d <= THERE || map.sees(at, to, false);
        if !sees && w.rest <= 0.0 && map.can_walk(at) {
            // Pushed round a corner.
            w.waits.get_or_insert(0);
        }
        let near = d <= stop.max(THERE) || at.distance(goal) <= stop;
        // Not where the goal was before it moved on.
        let current = w.goal_was.distance(goal) <= stop.max(THERE);
        if w.next == last && near && current && sees {
            self.arrive();
            return;
        }
        let rest = w.way[w.next..].windows(2).map(|p| p[0].distance(p[1]));
        let left = d + rest.sum::<f32>();
        if w.since == 0.0 {
            w.left = left;
        }
        w.since += dt;
        if w.since >= WINDOW {
            let got_on = w.left - left >= 0.2 * speed * w.since;
            w.stuck = if got_on { 0.0 } else { w.stuck + w.since };
            w.since = 0.0;
        }
        self.wanted = ((to - at) / dt).clamp_length_max(speed);
    }

    /// What the others see of it.
    fn body(&self, maps: &[NodeId]) -> Option<Body> {
        let map = maps.iter().position(|m| Some(*m) == self.walk.map)?;
        let there = self.avoids && self.walk.through <= 0.0 && self.at.is_finite();
        there.then_some(Body {
            at: self.at,
            velocity: self.velocity,
            wanted: self.wanted,
            radius: self.radius,
            speed: self.speed,
            map,
            walks: self.walks(),
        })
    }

    fn walks(&self) -> bool {
        self.runs && self.walk.now == Now::Walks
    }

    /// Nearer to `other` than both radiuses and `more` of them.
    fn touches(&self, other: &Self, more: f32) -> bool {
        let sum = self.radius + other.radius;
        other.avoids
            && self.walk.map == other.walk.map
            && self.at.distance(other.at) < sum * (1.0 + more)
    }
}

/// Helps those that do not get on: one in a crowd round its goal has
/// arrived, one that catches on a corner goes round it wider, and two that
/// cannot pass walk through each other.
fn unstick(all: &mut [Walker], dt: f32) {
    for i in 0..all.len() {
        let w = &all[i];
        if !w.walks() {
            continue;
        }
        let (stuck, through) = (w.walk.stuck, w.walk.through);
        if through > 0.0 {
            // At least until it is out of the others.
            let inside = (all.iter().enumerate()).any(|(j, o)| j != i && w.touches(o, 0.0));
            all[i].walk.through = (through - dt).max(if inside { dt } else { 0.0 });
            continue;
        }
        let far = w.at.distance(w.goal);
        // So near that one before it has the place.
        let close = far <= w.stop + 2.0 * w.radius;
        if stuck <= 0.0 && !close {
            continue;
        }
        // Of those with its goal, the ones right before it.
        let ahead = |o: &&Walker| {
            let (goal, going) = match o.walk.now {
                Now::Arrived => (o.walk.stopped.1, true),
                now => (o.goal, now == Now::Walks),
            };
            going
                && goal.distance(w.goal) <= w.radius + o.radius
                && o.at.distance(w.goal) < far
                && w.touches(o, 0.25)
        };
        let crowd = (all.iter().filter(ahead)).any(|o| o.walk.now == Now::Arrived);
        let queue = all.iter().any(|o| ahead(&o));
        let last = w.walk.next + 1 == w.walk.way.len();
        if crowd || (close && last && queue) || (stuck > 0.0 && last && far <= w.stop + w.radius) {
            all[i].arrive();
            continue;
        }
        let w = &mut all[i].walk;
        if stuck <= 0.0 {
            continue;
        }
        if !w.wide {
            w.wide = true;
            w.waits.get_or_insert(0);
        } else if stuck >= 2.0 * WINDOW && !queue {
            (w.through, w.stuck) = (2.0 * WINDOW, 0.0);
        }
    }
}

/// Where a map is, to find the one an agent is on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    id: NodeId,
    extent: Aabb,
    radius: f32,
}

/// The map for an agent at `at` that names none: the one it is on; of
/// several the tightest it fits in, then the widest. On none, the nearest.
pub(crate) fn nearest_map(
    places: impl Iterator<Item = Place>,
    at: Vec2,
    radius: f32,
) -> Option<NodeId> {
    let mut best: Option<((f32, bool, f32), NodeId)> = None;
    for place in places {
        let out = at.distance(at.clamp(place.extent.min, place.extent.max));
        if !out.is_finite() || !place.radius.is_finite() {
            continue;
        }
        let fits = place.radius >= radius;
        let rank = (out, !fits, if fits { place.radius } else { -place.radius });
        if best.is_none_or(|(old, _)| rank < old) {
            best = Some((rank, place.id));
        }
    }
    best.map(|(_, id)| id)
}

impl NodeTree {
    /// Where the `NavMap2D` `id` is.
    pub(crate) fn nav_place(&self, id: NodeId) -> Option<Place> {
        let map = self.get_as::<NavMap2D>(id)?;
        let (b, origin) = (map.extent(), self.global_position(id));
        let (a, b) = (b.min + origin, b.max + origin);
        Some(Place {
            id,
            extent: Aabb {
                min: a.min(b),
                max: a.max(b),
            },
            radius: map.agent_radius,
        })
    }

    /// Steers every `NavAgent2D` for a step of `dt` seconds.
    pub(crate) fn steer_agents(&mut self, servers: &mut Servers, dt: f32) {
        let (agents, maps) = self.nav_nodes();
        // In a hit-stop they stay as they are.
        if agents.is_empty() || dt <= 0.0 {
            return;
        }
        let mut places = Vec::with_capacity(maps.len());
        for &id in maps.iter() {
            self.read_nav_map(id, true);
            places.extend(self.nav_place(id));
        }
        let mut all = Vec::with_capacity(agents.len());
        for &id in agents.iter() {
            let runs = self.processes(id);
            let at = self.global_position(id);
            if let Some(agent) = self.get_as_mut::<NavAgent2D>(id) {
                all.push(Walker::new(id, agent, runs, at, dt));
            }
        }
        for w in all.iter_mut().filter(|w| w.runs) {
            self.decide(w, &places, dt);
        }
        self.search_ways(&mut all);
        for w in all.iter_mut().filter(|w| w.walks()) {
            if let Some(map) = w.walk.map.and_then(|m| self.get_as_mut::<NavMap2D>(m)) {
                w.follow_way(map, dt);
            }
        }
        unstick(&mut all, dt);
        let bodies: Vec<Option<Body>> = all.iter().map(|w| w.body(&maps)).collect();
        let steered = steer::steer(&bodies);
        let mut signals = Vec::new();
        for ((mut w, body), steered) in all.into_iter().zip(bodies).zip(steered) {
            let map = w.walk.map.and_then(|m| self.get_as::<NavMap2D>(m));
            let velocity = match map.filter(|_| w.walks()) {
                None => Vec2::ZERO,
                // Out of the wall first, or on its own.
                Some(map) if body.is_none() || !map.can_walk(w.at) => w.wanted,
                Some(_) => steered,
            };
            let map = map.filter(|_| velocity != Vec2::ZERO);
            let velocity = map.map_or(velocity, |map| {
                let to = w.at + velocity * dt;
                let end = map.slide(w.at, to);
                if end == to {
                    velocity
                } else {
                    (end - w.at) / dt
                }
            });
            signals.extend(w.signal.map(|what| (w.id, what)));
            if let Some(agent) = self.get_as_mut::<NavAgent2D>(w.id) {
                agent.walk = std::mem::take(&mut w.walk);
                if w.runs {
                    agent.velocity = velocity;
                }
                agent.log();
            }
        }
        if signals.is_empty() {
            return;
        }
        let mut ctx = NodeContext::new(self, servers, NodeId::default(), 0.0);
        for (agent, what) in signals {
            match what {
                Now::Arrived => ctx.emit(AgentArrived { agent }),
                _ => ctx.emit(AgentBlocked { agent }),
            }
        }
    }

    /// What `w` has to do: where its goal is, and whether it needs a way.
    fn decide(&mut self, w: &mut Walker, places: &[Place], dt: f32) {
        let Some(goal) = w.walk.goal else {
            // The others walk round it all the same.
            w.walk.map = self.map_for(w, places).ok();
            return;
        };
        w.walk.rest -= dt;
        w.goal = match goal {
            Goal::Place(p) => p,
            Goal::Node(id) if self.contains(id) => self.global_position(id),
            Goal::Node(_) => {
                let what = "what it followed is gone: it stands";
                w.walk.tell(GONE, what);
                w.walk.now = Now::Walks;
                w.block(what.into());
                w.walk.goal = None;
                return;
            }
        };
        if !w.goal.is_finite() || !w.at.is_finite() {
            let what = match w.at.is_finite() {
                true => "where it goes has to be numbers: it stands",
                false => "where it is is not a number: it stands",
            };
            w.walk.tell(NO_PLACE, what);
            w.block(what.into());
            return;
        }
        if w.walk.now == Now::Arrived {
            // It goes on when what it follows, or itself, was moved away.
            let (at, goal) = w.walk.stopped;
            let moved = (w.radius / 2.0).max(1.0);
            let away = w.goal.distance(goal) > moved || w.at.distance(at) > moved;
            let follows = matches!(w.walk.goal, Some(Goal::Node(_)));
            if !follows || !away || w.at.distance(w.goal) <= w.stop {
                return;
            }
            w.walk.now = Now::Looks;
        }
        let known = w.walk.map.filter(|m| self.contains(*m));
        let id = match known.map_or_else(|| self.map_for(w, places), Ok) {
            Ok(id) => id,
            Err(what) => {
                w.walk.map = None;
                w.walk.tell(NO_MAP, &what);
                w.block(what);
                return;
            }
        };
        let other = w.walk.map.replace(id) != Some(id);
        if other {
            w.walk.begun = None;
        }
        let Some(map) = self.get_as_mut::<NavMap2D>(id) else {
            return;
        };
        let (at, goal) = (w.at, w.goal);
        let changed = other || w.walk.revision != map.revision();
        let moved = w.walk.goal_was.distance(goal);
        let wants = match w.walk.now {
            Now::Walks => {
                let enough = (w.radius / 2.0).max(1.0).max(at.distance(goal) * 0.05);
                let walk = &mut w.walk;
                let on_last = walk.next + 1 == walk.way.len();
                if let ([.., before, last], false) = (&mut walk.way[..], changed)
                    && moved > 0.0
                {
                    // The last line turns to where the goal is now.
                    let before = if on_last { at } else { *before };
                    if map.sees(before, goal, false) {
                        *last = goal;
                        if moved <= enough {
                            walk.goal_was = goal;
                        }
                    }
                }
                if changed && !other {
                    // What it has may still do, and another be better now.
                    walk.revision = map.revision();
                    let ahead = std::iter::once(&at).chain(&walk.way[walk.next..]);
                    let ahead: Vec<Vec2> = ahead.copied().collect();
                    walk.urgent |= !ahead.windows(2).all(|l| map.sees(l[0], l[1], false));
                }
                walk.urgent |= other;
                changed || (moved > enough && walk.rest <= 0.0)
            }
            Now::Blocked => changed || (moved > 1.0 && w.walk.rest <= 0.0),
            _ => true,
        };
        if !wants && w.walk.waits.is_none() {
            return;
        }
        if !w.walk.wide && map.sees(at, goal, true) {
            // Nothing to look for.
            let revision = map.revision();
            w.take(vec![at, goal], goal, revision);
            return;
        }
        w.walk.waits = Some(w.walk.waits.map_or(0, |n| n + 1));
    }

    /// The map `w` walks on, or why there is none.
    fn map_for(&self, w: &Walker, places: &[Place]) -> Result<NodeId, String> {
        let path = self.get_as::<NavAgent2D>(w.id).map_or("", |a| &a.map);
        if !path.is_empty() {
            return (self.find(w.id, path))
                .filter(|id| self.get_as::<NavMap2D>(*id).is_some())
                .ok_or_else(|| format!("`map` is {path:?}, where no NavMap2D is: it stands"));
        }
        nearest_map(places.iter().copied(), w.at, w.radius)
            .ok_or_else(|| "there is no NavMap2D to walk on: it stands".into())
    }

    /// Finds ways for those that wait, the longest first, until the step
    /// has done enough.
    fn search_ways(&mut self, all: &mut [Walker]) {
        let mut queue: Vec<(bool, bool, u32, usize)> = (all.iter().enumerate())
            .filter_map(|(i, w)| {
                let waited = w.walk.waits.filter(|_| w.runs)?;
                let urgent = w.walk.urgent || w.walk.now != Now::Walks;
                Some((w.walk.begun.is_some(), urgent, waited, i))
            })
            .collect();
        // One that has begun first: a map keeps one search.
        queue.sort_unstable_by_key(|&(begun, urgent, waited, i)| {
            (!begun, !urgent, Reverse(waited), i)
        });
        let mut work = 0;
        for (.., i) in queue.into_iter().take(SEARCHES) {
            if work >= WORK {
                break;
            }
            let map = all[i].walk.map;
            if let Some(map) = map.and_then(|m| self.get_as_mut::<NavMap2D>(m)) {
                work += all[i].search(map, WORK - work);
            }
        }
    }
}

impl Node for NavAgent2D {
    fn wants_process(&self) -> bool {
        false
    }

    fn physics_process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        let (velocity, dt) = (self.velocity, ctx.delta());
        // One that stands leaves its parent to others.
        let moving = self.moves_parent && velocity != Vec2::ZERO;
        if dt <= 0.0 || (!moving && !self.moving) {
            return;
        }
        self.moving = moving;
        let Some(parent) = ctx.parent_id() else {
            return;
        };
        let tree = ctx.tree();
        if let Some(body) = tree.get_as_mut::<KinematicBody2D>(parent) {
            body.velocity = velocity;
            if moving {
                ctx.move_and_slide(parent);
            }
            return;
        }
        if !moving {
            return;
        }
        let place = (tree.get(parent))
            .and_then(|n| n.get_property("position"))
            .and_then(|v| v.as_vec2());
        let Some(place) = place else {
            let what = "its parent has no position to move: put it under the node that walks";
            self.walk.tell(PARENT, what);
            self.log();
            return;
        };
        let to_parent = tree.parent_transform(parent).inverse();
        let to = place + to_parent.transform_vector2(velocity * dt);
        if to.is_finite()
            && let Some(node) = tree.get_mut(parent)
        {
            node.set_property("position", &Variant::Vec2(to));
            tree.touch(parent);
        }
    }
}
