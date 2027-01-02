//! Looking at the running game (ADR-164): its collision shapes drawn over
//! the picture, and a free camera that pans and zooms away from what the
//! game's own camera shows, picks a node and drags it.

use super::live_view::LiveAsk;
use super::preview::{self, game_camera};
use super::toolbar::LOOK_H;
use super::{Edit, EditorApp, MenuBar, Request, Toolbar, game_canvas, style};
use crate::icons::Icon;
use ember_core::math::Rect;
use ember_core::{Color, Variant};
use ember_input::Input;
use ember_scene::{DrawContext, NodeContext, NodeId, NodeTree, OutlineKind};
use ember_servers::{Camera2d, RenderingServer};
use ember_ui::prelude::*;
use glam::Vec2;
use std::cell::RefCell;

/// Zoom of the free camera, and how far it may go.
const ZOOM: std::ops::RangeInclusive<f32> = 0.05..=20.0;
/// The wheel points that double the zoom.
const POINTS_PER_DOUBLING: f32 = 120.0;
/// The first buttons are over the game, the others in the View menu.
const OVER_GAME: usize = 2;
/// How far the mouse goes before a press on a node moves it.
const DRAG_AFTER: f32 = 3.0;

thread_local! {
    static ASKED: RefCell<Option<Option<bool>>> = const { RefCell::new(None) };
}

/// Run `work`, and take what its editor scripts asked of the shapes.
pub(super) fn asking_shapes<T>(work: impl FnOnce() -> T) -> (T, Option<bool>) {
    let before = ASKED.replace(Some(None));
    let done = work();
    (done, ASKED.replace(before).flatten())
}

/// `editor.show_shapes`, where someone listens.
pub(crate) fn ask_shapes(on: bool) -> Result<(), String> {
    ASKED.with_borrow_mut(|asked| {
        let asked = asked
            .as_mut()
            .ok_or("collision shapes are shown in the editor window")?;
        *asked = Some(on);
        Ok(())
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum LookAction {
    Shapes,
    Free,
}

struct Drag {
    node: NodeId,
    /// Where the press was, in the window, and where the node was.
    from: Vec2,
    start: Vec2,
    moving: bool,
}

#[derive(Default)]
pub(super) struct RunningView {
    shapes: bool,
    /// The free camera, in the game's world.
    free: Option<Camera2d>,
    /// The mouse last frame while panning.
    pan: Option<Vec2>,
    drag: Option<Drag>,
    /// The buttons over the game and the View menu's entries.
    buttons: Vec<(NodeId, LookAction)>,
    /// What a one-off picture replaced, to put back once it is taken.
    once: Option<(bool, Option<Camera2d>)>,
}

impl RunningView {
    pub(super) fn action(&self, button: NodeId) -> Option<LookAction> {
        let (_, action) = self.buttons.iter().find(|(b, _)| *b == button)?;
        Some(*action)
    }

    pub(super) fn free(&self) -> bool {
        self.free.is_some()
    }

    /// The game stopped: its camera is gone with it.
    pub(super) fn end(&mut self) {
        self.free = None;
        self.pan = None;
        self.drag = None;
        self.once = None;
    }
}

impl EditorApp {
    /// Draw the running game's collision shapes over it.
    pub fn set_show_shapes(&mut self, on: bool) {
        self.running_view.shapes = on;
    }

    pub fn shows_shapes(&self) -> bool {
        self.running_view.shapes
    }

    /// Look around the running game with a camera of the editor's own,
    /// from where the game's is now.
    pub fn set_free_camera(&mut self, on: bool) {
        let size = self.canvas_size();
        self.running_view.free = match &self.play {
            Some(play) if on => Some(
                play.tree()
                    .view()
                    .map_or(Camera2d::IDENTITY, |v| v.camera(size)),
            ),
            _ => None,
        };
        self.running_view.drag = None;
        self.running_view.pan = None;
        self.aim();
        if self.running_view.free.is_some() {
            self.status = "Free camera: drag with the right button, scroll to zoom, \
                           click to pick, drag a picked node"
                .into();
        }
    }

    pub fn free_camera(&self) -> Option<Camera2d> {
        self.running_view.free
    }

    /// Put the free camera's middle on `center`, at `zoom`.
    pub fn look_at(&mut self, center: Vec2, zoom: f32) {
        if self.play.is_none() {
            return;
        }
        let size = self.canvas_size();
        let zoom = zoom.clamp(*ZOOM.start(), *ZOOM.end());
        self.running_view.free = Some(Camera2d {
            offset: center - size / (2.0 * zoom),
            zoom,
        });
        self.aim();
    }

    /// For one picture: these shapes and, with `look`, this middle and
    /// zoom. Put back once the picture is taken.
    pub(super) fn picture_once(&mut self, shapes: bool, look: Option<(Vec2, f32)>) {
        self.put_back();
        let before = (self.running_view.shapes, self.running_view.free);
        self.running_view.once = Some(before);
        self.running_view.shapes = shapes || before.0;
        if let Some((center, zoom)) = look {
            self.look_at(center, zoom);
        }
    }

    pub(super) fn put_back(&mut self) {
        if let Some((shapes, free)) = self.running_view.once.take() {
            self.running_view.shapes = shapes;
            self.running_view.free = free;
            self.aim();
        }
    }

    fn canvas_size(&self) -> Vec2 {
        let canvas = game_canvas(self.viewport, &self.layout);
        Vec2::new(canvas.w, canvas.h)
    }

    /// Give the running tree the camera to be seen through.
    fn aim(&mut self) {
        let camera = self.running_view.free;
        if let Some(play) = self.play.as_mut() {
            play.look_from(camera);
        }
    }

    /// Each frame: the buttons, and the camera kept on the tree (a scene
    /// change brings a new one).
    pub(super) fn poll_running(&mut self, ctx: &mut NodeContext) {
        if self.running_view.once.is_some() && self.bridge.picture.lock().is_ok_and(|p| p.is_none())
        {
            self.put_back();
        }
        self.aim();
        let Some(panels) = self.panels else { return };
        let tree = ctx.tree();
        if self.running_view.buttons.is_empty() {
            self.add_look_buttons(tree, panels);
        }
        let shown = self.game_here() && !self.play_script;
        for (i, &(id, action)) in self.running_view.buttons.iter().enumerate() {
            let on = match action {
                LookAction::Shapes => self.running_view.shapes,
                LookAction::Free => self.running_view.free(),
            };
            if let Some(b) = super::node_mut::<Button>(tree, id) {
                b.set_selected(on);
                if i < OVER_GAME {
                    b.text_color = on.then(|| style::palette().accent_fg);
                }
                // The menu's entries always show.
                if i < OVER_GAME {
                    b.base_mut().visible = shown;
                } else if action == LookAction::Free && b.is_disabled() == shown {
                    b.set_disabled(!shown);
                }
            }
        }
    }

    /// The buttons over the game with their words, or as icons alone.
    pub(super) fn say_words(&self, tree: &mut NodeTree, words: bool) {
        for &(id, _) in self.running_view.buttons.iter().take(OVER_GAME) {
            if let Some(b) = super::node_mut::<Button>(tree, id)
                && let Some(icon) = &mut b.icon
            {
                icon.only = !words;
            }
        }
    }

    /// Before Pick, and in the View menu.
    fn add_look_buttons(&mut self, tree: &mut NodeTree, panels: super::Panels) {
        let Some(pick) = super::node_mut::<Toolbar>(tree, panels.toolbar).map(|t| t.pick) else {
            return;
        };
        let Some(row) = tree.parent(pick) else { return };
        let at = tree.children(row).iter().position(|&c| c == pick);
        let icons = super::node_mut::<Toolbar>(tree, panels.toolbar).and_then(|t| t.icons);
        for (i, (text, tip, icon, action)) in [
            (
                "Shapes",
                "Draw collision shapes over the running game",
                Icon::CollisionShape2D,
                LookAction::Shapes,
            ),
            (
                "Free camera",
                "Pan and zoom away from the game's camera",
                Icon::Camera2D,
                LookAction::Free,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut b = Button::new(text)
                .flat()
                .with_align(Alignment::Center)
                .with_padding(Vec2::new(style::space::SM, 0.0))
                .with_min_size(Vec2::new(0.0, LOOK_H))
                .with_tooltip(tip);
            if let Some(sheet) = icons {
                b.set_icon(Some(ButtonIcon {
                    size: 14.0,
                    ..ButtonIcon::new(sheet.image(icon))
                }));
            }
            let id = tree.insert(b);
            let _ = tree.attach_at(id, row, at.unwrap_or(0) + i);
            self.running_view.buttons.push((id, action));
        }
        let Some(bar) = super::node_mut::<MenuBar>(tree, panels.menu).cloned() else {
            return;
        };
        for (text, action) in [
            ("Collision Shapes", LookAction::Shapes),
            ("Free Camera", LookAction::Free),
        ] {
            if let Some(entry) = bar.add_entry(tree, "View", text, "") {
                self.running_view.buttons.push((entry, action));
            }
        }
    }

    pub(super) fn look_action(&mut self, action: LookAction, tree: &mut NodeTree) {
        self.close_menus(tree);
        match action {
            LookAction::Shapes => self.set_show_shapes(!self.shows_shapes()),
            LookAction::Free => self.set_free_camera(!self.running_view.free()),
        }
    }

    /// The mouse on the game with the free camera: `true` when it is the
    /// editor's (the game gets none of it).
    pub(super) fn look_frame(&mut self, input: &Input, fonts: &dyn RenderingServer) -> bool {
        let Some(mut camera) = self.running_view.free else {
            return false;
        };
        let mouse = input.mouse_pos;
        let over = self.over_game(mouse);
        let preview = game_camera(self.viewport, &self.layout);
        let canvas = preview.screen_to_world(mouse);

        let wheel = ember_input::wheel_points(input.mouse_wheel).y;
        if over && wheel != 0.0 {
            let under = camera.screen_to_world(canvas);
            let zoom = camera.zoom * 2f32.powf(wheel / POINTS_PER_DOUBLING);
            camera.zoom = zoom.clamp(*ZOOM.start(), *ZOOM.end());
            camera.offset = under - canvas / camera.zoom;
        }

        let panning = input.mouse_right_down || input.mouse_middle_down;
        if panning && (over || self.running_view.pan.is_some()) {
            if let Some(last) = self.running_view.pan {
                camera.offset -= (canvas - preview.screen_to_world(last)) / camera.zoom;
            }
            self.running_view.pan = Some(mouse);
        } else {
            self.running_view.pan = None;
        }
        self.running_view.free = Some(camera);
        self.aim();

        if over && input.mouse_left_pressed {
            self.running_view.drag = self.pick_live_at(mouse, fonts).and_then(|node| {
                let start = self.play.as_ref()?.tree().get(node)?;
                let start = start.get_property("position")?.as_vec2()?;
                Some(Drag {
                    node,
                    from: mouse,
                    start,
                    moving: false,
                })
            });
        }
        if !input.mouse_left_down {
            self.running_view.drag = None;
        }
        self.drag_picked(mouse);
        over || self.running_view.pan.is_some() || self.running_view.drag.is_some()
    }

    fn drag_picked(&mut self, mouse: Vec2) {
        let Some(drag) = self.running_view.drag.as_mut() else {
            return;
        };
        drag.moving |= drag.from.distance(mouse) > DRAG_AFTER;
        if !drag.moving {
            return;
        }
        let (node, from, start) = (drag.node, drag.from, drag.start);
        let Some(play) = self.play.as_ref() else {
            return;
        };
        let camera = preview::live_camera(play.tree(), node, self.viewport, &self.layout);
        let moved = camera.screen_to_world(mouse) - camera.screen_to_world(from);
        let own = play
            .tree()
            .parent_transform(node)
            .inverse()
            .transform_vector2(moved);
        self.ask_live(LiveAsk::Set {
            node,
            key: "position".into(),
            edit: Edit::Set(Variant::Vec2(start + own)),
        });
    }

    /// Over the game just drawn: the shapes, and with the free camera,
    /// the frame of what the game's own shows.
    pub(super) fn draw_running(&self, ctx: &mut DrawContext, tree: &NodeTree) {
        if !self.running_view.shapes && self.running_view.free.is_none() {
            return;
        }
        let size = self.canvas_size();
        let preview = game_camera(self.viewport, &self.layout);
        let world = tree.world_camera(size).map_or(preview, |c| c.then(preview));
        let r = ctx.render();
        let before = r.camera();
        // Inside the game's picture, as the game itself is drawn.
        let corner = preview.world_to_screen(Vec2::ZERO);
        let picture = size * preview.zoom;
        r.push_clip_rect(Rect::new(corner.x, corner.y, picture.x, picture.y));
        r.set_camera(world);
        // The same width on screen at any zoom.
        let width = preview::screen_unit(world, glam::Affine2::IDENTITY);
        if self.running_view.shapes {
            let low = world.screen_to_world(corner);
            let high = world.screen_to_world(corner + picture);
            let shown = Rect::from_min_size(low.min(high), (high - low).abs());
            super::nav_view::draw_game(r, tree, shown, width);
            for outline in tree.collision_outlines() {
                let colour = outline_colour(outline.kind, outline.touching);
                let points = &outline.points;
                for (i, &a) in points.iter().enumerate() {
                    let b = points[(i + 1) % points.len()];
                    let w = if outline.touching { 2.0 * width } else { width };
                    r.draw_line(a, b, w, colour);
                }
            }
        }
        if self.running_view.free.is_some()
            && let Some(view) = tree.view()
        {
            let game = view.camera(size);
            let shows = size / game.zoom;
            let frame = Rect::new(game.offset.x, game.offset.y, shows.x, shows.y);
            r.draw_rect_outline(frame, 1.5 * width, style::palette().accent);
        }
        r.set_camera(before);
        r.pop_clip_rect();
    }
}

fn outline_colour(kind: OutlineKind, touching: bool) -> Color {
    let p = style::palette();
    match kind {
        OutlineKind::Area => p.picked,
        OutlineKind::Disabled => preview::collision_disabled(),
        OutlineKind::Tile if !touching => p.collision.with_alpha(0.55),
        OutlineKind::Joint => p.accent,
        _ if touching => p.accent,
        _ => p.collision,
    }
}

/// `Request::Look` from a button press.
pub(super) fn request(action: LookAction) -> Request {
    Request::Look(action)
}
