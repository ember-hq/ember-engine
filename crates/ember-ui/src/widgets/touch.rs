//! On-screen touch controls (v0.5 H1, ADR-115): `TouchButton` and
//! `TouchJoystick` press named actions, so a game written for keys
//! plays on a phone unchanged.
//!
//! They are controls like any other (anchors, offset, `min_size`), so
//! a stick sits in the bottom-left corner of any screen. Their
//! `UiRoot` publishes their zones to the tree's
//! [`TouchControls`](ember_scene::TouchControls) after each layout and
//! hands back what their fingers did ([`Control::set_touch_state`]).
//! The mouse does not press them: turn on the project's `mouse_touch`
//! to try them with one.

use crate::{Control, ControlBase, UiDrawContext, with_alpha};
use ember_core::Color;
use ember_core::math::Rect;
use ember_scene::{LoadedTexture, TouchState, TouchZone, TouchZoneKind};
use glam::Vec2;

/// A [`TouchButton`]'s size until anchors or `min_size` say otherwise.
pub const TOUCH_BUTTON_SIZE: Vec2 = Vec2::new(80.0, 80.0);

/// A [`TouchJoystick`]'s stick radius until set.
pub const JOYSTICK_RADIUS: f32 = 60.0;

/// How big a drawn knob is, as a share of the stick's radius.
pub const KNOB_SHARE: f32 = 0.45;

/// A texture named by path, loaded in `ready`.
#[derive(Default)]
struct Picture {
    path: String,
    loaded: Option<LoadedTexture>,
}

impl Picture {
    fn load(&mut self, ctx: &mut ember_scene::NodeContext, node: &str) {
        self.loaded = if self.path.is_empty() {
            None
        } else {
            ember_scene::load_texture_by_path(ctx, node, &self.path)
        };
    }

    fn draw(&self, ui: &mut UiDrawContext, rect: Rect, tint: Color) -> bool {
        let Some(t) = &self.loaded else {
            return false;
        };
        let id = t.current(ui.render());
        ui.render().draw_sprite(id, rect, None, tint);
        true
    }
}

/// Holds its `action` while a finger is on it: `input.down("jump")`
/// reads the same from the Space key and from the button. A finger that
/// lands on it belongs to it until it lifts (it makes no gesture);
/// sliding off lets go, sliding back presses again. Several buttons and
/// a stick work at once, one finger each.
///
/// Drawn as a soft circle (or a rounded square) with its `text`, or as
/// its `texture` (and `pressed_texture` while held). With `touch_only`,
/// it shows only once the screen has been touched (or the mouse plays a
/// finger): hidden on a desktop, there on a phone.
pub struct TouchButton {
    name: String,
    base: ControlBase,
    /// The action it holds.
    pub action: String,
    /// Written in the middle ("A", "Jump").
    pub text: String,
    /// A circle (`true`) or a rounded square.
    pub round: bool,
    pub touch_only: bool,
    texture: Picture,
    pressed_texture: Picture,
    pressed: bool,
    touch_device: bool,
}

impl TouchButton {
    pub fn new(action: impl Into<String>) -> Self {
        let mut base = ControlBase::new();
        base.min_size = TOUCH_BUTTON_SIZE;
        Self {
            name: "TouchButton".into(),
            base,
            action: action.into(),
            text: String::new(),
            round: true,
            touch_only: false,
            texture: Picture::default(),
            pressed_texture: Picture::default(),
            pressed: false,
            touch_device: false,
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn touch_only(mut self) -> Self {
        self.touch_only = true;
        self
    }

    /// A finger is on it now (as of this frame's routing).
    pub fn is_pressed(&self) -> bool {
        self.pressed
    }

    /// Whether it is drawn: not `touch_only`, or on a touch screen.
    pub fn is_shown(&self) -> bool {
        !self.touch_only || self.touch_device
    }
}

impl Default for TouchButton {
    fn default() -> Self {
        Self::new("")
    }
}

crate::widgets::ui_object!(
    TouchButton,
    "TouchButton",
    [
        "action",
        "text",
        "round",
        "texture",
        "pressed_texture",
        "touch_only"
    ]
);

impl TouchButton {
    fn own_property(&self, key: &str) -> Option<ember_core::Variant> {
        use ember_core::Variant;
        Some(match key {
            "action" => Variant::String(self.action.clone()),
            "text" => Variant::String(self.text.clone()),
            "round" => Variant::Bool(self.round),
            "texture" => Variant::String(self.texture.path.clone()),
            "pressed_texture" => Variant::String(self.pressed_texture.path.clone()),
            "touch_only" => Variant::Bool(self.touch_only),
            // Read only, not saved.
            "pressed" => Variant::Bool(self.pressed),
            _ => return None,
        })
    }
    fn set_own_property(&mut self, key: &str, v: &ember_core::Variant) -> bool {
        use crate::props::*;
        match key {
            "action" => put_string(&mut self.action, v),
            "text" => put_string(&mut self.text, v),
            "round" => put_bool(&mut self.round, v),
            "texture" => put_string(&mut self.texture.path, v),
            "pressed_texture" => put_string(&mut self.pressed_texture.path, v),
            "touch_only" => put_bool(&mut self.touch_only, v),
            _ => false,
        }
    }
    fn own_hint(&self, _key: &str) -> ember_scene::PropertyHint {
        ember_scene::PropertyHint::None
    }
}

impl Control for TouchButton {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn touch_zone(&self) -> Option<TouchZone> {
        Some(TouchZone {
            rect: self.rect(),
            kind: TouchZoneKind::Button {
                action: self.action.clone(),
            },
        })
    }

    fn set_touch_state(&mut self, state: TouchState, touch_device: bool) {
        self.pressed = state.pressed;
        self.touch_device = touch_device;
    }

    fn control_ready(&mut self, ctx: &mut ember_scene::NodeContext) {
        self.texture.load(ctx, &self.name);
        self.pressed_texture.load(ctx, &self.name);
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        if !self.is_shown() {
            return;
        }
        let rect = self.rect();
        let pressed = self.pressed;
        let drawn = (pressed && self.pressed_texture.draw(ui, rect, Color::WHITE))
            || self.texture.draw(
                ui,
                rect,
                if pressed {
                    Color::new(0.7, 0.7, 0.7, 1.0)
                } else {
                    Color::WHITE
                },
            );
        if !drawn {
            let theme = ui.theme();
            let (fill, edge) = if pressed {
                (with_alpha(theme.accent, 0.55), theme.accent)
            } else {
                (
                    with_alpha(theme.panel_bg, 0.45),
                    with_alpha(theme.text, 0.5),
                )
            };
            if self.round {
                let r = rect.w.min(rect.h) / 2.0;
                ui.render().draw_circle(rect.center(), r, fill);
                ui.render().draw_circle_outline(rect.center(), r, 2.0, edge);
            } else {
                let radius = rect.w.min(rect.h) / 4.0;
                ui.draw_background_rounded(rect, radius, fill);
                ui.draw_border_rounded(rect, radius, 2.0, edge);
            }
        }
        if !self.text.is_empty() {
            let size = ui.theme().font_size_large;
            let color = ui.theme().text;
            let m = ui.render().measure_line(None, &self.text, size);
            let at = Vec2::new(
                rect.x + (rect.w - m.width) / 2.0,
                rect.y + (rect.h - m.height) / 2.0 + m.offset_y,
            );
            ui.draw_text(&self.text, at, size, color);
        }
    }
}

crate::control_node!(TouchButton);

/// A thumb stick. A finger that lands in its rect holds it until it
/// lifts; its [`value`](Self::value) is how far and which way the thumb
/// is from the stick's middle: each part -1 to 1, never longer than 1,
/// zero inside the `dead_zone` (a share of the `radius`). `left`,
/// `right`, `up` and `down` (action names; empty for none) are held as
/// strongly as the stick leans their way, so `input.vector("left",
/// "right", "up", "down")` reads a stick, a pad and the arrow keys
/// alike. An action is down past halfway, like a pad's stick.
///
/// Fixed, its middle is the rect's middle. `floating`, its middle is
/// where the thumb lands: make its rect big (the left half of the
/// screen), and the stick comes to the thumb.
pub struct TouchJoystick {
    name: String,
    base: ControlBase,
    pub floating: bool,
    /// How far the knob goes from the middle, in pixels.
    pub radius: f32,
    /// The share of `radius` that reads as zero, 0 to 0.95.
    pub dead_zone: f32,
    pub left: String,
    pub right: String,
    pub up: String,
    pub down: String,
    pub touch_only: bool,
    base_texture: Picture,
    knob_texture: Picture,
    state: TouchState,
    touch_device: bool,
}

impl TouchJoystick {
    pub fn new() -> Self {
        let mut base = ControlBase::new();
        base.min_size = Vec2::splat(JOYSTICK_RADIUS * 2.0 + 32.0);
        Self {
            name: "TouchJoystick".into(),
            base,
            floating: false,
            radius: JOYSTICK_RADIUS,
            dead_zone: 0.25,
            left: String::new(),
            right: String::new(),
            up: String::new(),
            down: String::new(),
            touch_only: false,
            base_texture: Picture::default(),
            knob_texture: Picture::default(),
            state: TouchState::default(),
            touch_device: false,
        }
    }

    /// Hold these four actions as the stick leans.
    pub fn with_actions(mut self, left: &str, right: &str, up: &str, down: &str) -> Self {
        self.left = left.into();
        self.right = right.into();
        self.up = up.into();
        self.down = down.into();
        self
    }

    pub fn floating(mut self) -> Self {
        self.floating = true;
        self
    }

    pub fn touch_only(mut self) -> Self {
        self.touch_only = true;
        self
    }

    /// Where the stick points: each part -1 to 1, `y` down.
    pub fn value(&self) -> Vec2 {
        self.state.value
    }

    /// A finger holds it.
    pub fn is_pressed(&self) -> bool {
        self.state.pressed
    }

    /// The middle and the knob, in screen units, as of this frame.
    pub fn center_and_knob(&self) -> (Vec2, Vec2) {
        if self.state.pressed {
            (self.state.center, self.state.knob)
        } else {
            let c = self.rect().center();
            (c, c)
        }
    }

    pub fn is_shown(&self) -> bool {
        !self.touch_only || self.touch_device
    }
}

impl Default for TouchJoystick {
    fn default() -> Self {
        Self::new()
    }
}

crate::widgets::ui_object!(
    TouchJoystick,
    "TouchJoystick",
    [
        "floating",
        "radius",
        "dead_zone",
        "left",
        "right",
        "up",
        "down",
        "base_texture",
        "knob_texture",
        "touch_only"
    ]
);

impl TouchJoystick {
    fn own_property(&self, key: &str) -> Option<ember_core::Variant> {
        use ember_core::Variant;
        Some(match key {
            "floating" => Variant::Bool(self.floating),
            "radius" => Variant::Float(f64::from(self.radius)),
            "dead_zone" => Variant::Float(f64::from(self.dead_zone)),
            "left" => Variant::String(self.left.clone()),
            "right" => Variant::String(self.right.clone()),
            "up" => Variant::String(self.up.clone()),
            "down" => Variant::String(self.down.clone()),
            "base_texture" => Variant::String(self.base_texture.path.clone()),
            "knob_texture" => Variant::String(self.knob_texture.path.clone()),
            "touch_only" => Variant::Bool(self.touch_only),
            // Read only, not saved.
            "value" => Variant::Vec2(self.state.value),
            "pressed" => Variant::Bool(self.state.pressed),
            _ => return None,
        })
    }
    fn set_own_property(&mut self, key: &str, v: &ember_core::Variant) -> bool {
        use crate::props::*;
        match key {
            "floating" => put_bool(&mut self.floating, v),
            "radius" => put_float(&mut self.radius, v),
            "dead_zone" => put_float(&mut self.dead_zone, v),
            "left" => put_string(&mut self.left, v),
            "right" => put_string(&mut self.right, v),
            "up" => put_string(&mut self.up, v),
            "down" => put_string(&mut self.down, v),
            "base_texture" => put_string(&mut self.base_texture.path, v),
            "knob_texture" => put_string(&mut self.knob_texture.path, v),
            "touch_only" => put_bool(&mut self.touch_only, v),
            _ => false,
        }
    }
    fn own_hint(&self, _key: &str) -> ember_scene::PropertyHint {
        ember_scene::PropertyHint::None
    }
}

impl Control for TouchJoystick {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn touch_zone(&self) -> Option<TouchZone> {
        Some(TouchZone {
            rect: self.rect(),
            kind: TouchZoneKind::Joystick {
                floating: self.floating,
                radius: self.radius,
                dead_zone: self.dead_zone,
                actions: [
                    self.left.clone(),
                    self.right.clone(),
                    self.up.clone(),
                    self.down.clone(),
                ],
            },
        })
    }

    fn set_touch_state(&mut self, state: TouchState, touch_device: bool) {
        self.state = state;
        self.touch_device = touch_device;
    }

    fn control_ready(&mut self, ctx: &mut ember_scene::NodeContext) {
        self.base_texture.load(ctx, &self.name);
        self.knob_texture.load(ctx, &self.name);
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        if !self.is_shown() {
            return;
        }
        let (center, knob) = self.center_and_knob();
        let r = self.radius.max(1.0);
        let k = r * KNOB_SHARE;
        let theme = ui.theme();
        let ring = with_alpha(theme.text, if self.state.pressed { 0.6 } else { 0.35 });
        let fill = with_alpha(theme.panel_bg, 0.35);
        let knob_fill = if self.state.pressed {
            with_alpha(theme.accent, 0.8)
        } else {
            with_alpha(theme.text, 0.45)
        };
        let base_rect = Rect::new(center.x - r, center.y - r, r * 2.0, r * 2.0);
        if !self.base_texture.draw(ui, base_rect, Color::WHITE) {
            ui.render().draw_circle(center, r, fill);
            ui.render().draw_circle_outline(center, r, 2.0, ring);
        }
        let knob_rect = Rect::new(knob.x - k, knob.y - k, k * 2.0, k * 2.0);
        if !self.knob_texture.draw(ui, knob_rect, Color::WHITE) {
            ui.render().draw_circle(knob, k, knob_fill);
        }
    }
}

crate::control_node!(TouchJoystick);

#[cfg(test)]
mod tests {
    use super::*;
    use ember_core::Variant;
    use ember_scene::NodeName;

    #[test]
    fn a_button_publishes_its_rect_and_action() {
        let mut b = TouchButton::new("jump");
        b.set_rect(Rect::new(10.0, 20.0, 80.0, 80.0));
        let zone = b.touch_zone().unwrap();
        assert_eq!(zone.rect, Rect::new(10.0, 20.0, 80.0, 80.0));
        assert_eq!(
            zone.kind,
            TouchZoneKind::Button {
                action: "jump".into()
            }
        );
        let state = TouchState {
            pressed: true,
            ..Default::default()
        };
        b.set_touch_state(state, false);
        assert!(b.is_pressed());
        assert_eq!(b.get_property("pressed"), Some(Variant::Bool(true)));
        assert!(!b.property_list().contains(&"pressed"), "not saved");
    }

    #[test]
    fn touch_only_shows_on_a_touch_screen() {
        let mut b = TouchButton::new("jump").touch_only();
        assert!(!b.is_shown());
        b.set_touch_state(TouchState::default(), true);
        assert!(b.is_shown());
    }

    #[test]
    fn a_joystick_publishes_its_actions_and_reads_its_value() {
        let mut j = TouchJoystick::new()
            .with_actions("l", "r", "u", "d")
            .floating();
        j.set_rect(Rect::new(0.0, 0.0, 200.0, 200.0));
        let TouchZoneKind::Joystick {
            floating, actions, ..
        } = j.touch_zone().unwrap().kind
        else {
            panic!("a joystick zone");
        };
        assert!(floating);
        assert_eq!(actions, ["l", "r", "u", "d"].map(String::from));
        assert_eq!(
            j.center_and_knob(),
            (Vec2::splat(100.0), Vec2::splat(100.0))
        );
        j.set_touch_state(
            TouchState {
                pressed: true,
                value: Vec2::new(0.5, 0.0),
                center: Vec2::new(40.0, 40.0),
                knob: Vec2::new(70.0, 40.0),
                finger: Some(1),
            },
            true,
        );
        assert_eq!(
            j.get_property("value"),
            Some(Variant::Vec2(Vec2::new(0.5, 0.0)))
        );
        assert_eq!(
            j.center_and_knob(),
            (Vec2::new(40.0, 40.0), Vec2::new(70.0, 40.0))
        );
        assert!(j.set_property("radius", &Variant::Float(80.0)));
        assert!(
            !j.set_property("value", &Variant::Vec2(Vec2::ONE)),
            "read only"
        );
    }
}
