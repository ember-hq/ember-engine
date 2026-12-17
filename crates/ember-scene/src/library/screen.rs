//! `ScreenEffect`: a shader over the whole view (v0.4 L2, ADR-097).

use crate::material::{MaterialParams, MaterialRef, MaterialSlot, Shading};
use crate::{Node, NodeContext};
use ember_macros::Node;

/// Shades everything drawn before it through `material`: an old screen
/// (`crt`), the whole world under `water`, a `dissolve` between scenes.
///
/// What it covers is a question of `z`, as for a `Darkness2D`: what is
/// drawn before it (lower `z`, lower canvas layers) goes through the
/// shader; what is drawn after it does not. Put it on a `CanvasLayer`
/// above the HUD to cover the HUD too. It covers the game's canvas (in
/// the editor, the preview), not the window's bars.
#[derive(Node, Debug, Clone)]
#[class_name = "ScreenEffect"]
pub struct ScreenEffect {
    name: String,
    /// One built in (`crt`, `water`, `dissolve`, `flash`, `outline`) or
    /// a project file (`shaders/glow.eshader`); empty does nothing.
    #[export]
    pub material: String,
    /// The values its parameters take, by name.
    #[export]
    pub material_params: MaterialParams,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    material_slot: MaterialSlot,
}

impl Default for ScreenEffect {
    fn default() -> Self {
        Self {
            name: "ScreenEffect".into(),
            material: "crt".into(),
            material_params: MaterialParams::default(),
            visible: true,
            z: 100.0,
            material_slot: MaterialSlot::default(),
        }
    }
}

impl ScreenEffect {
    /// An effect through `material` (`"crt"`, `"shaders/x.eshader"`).
    pub fn new(material: &str) -> Self {
        Self {
            material: material.into(),
            ..Self::default()
        }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }
}

impl Node for ScreenEffect {
    fn material(&self) -> Option<MaterialRef<'_>> {
        Some(MaterialRef {
            name: &self.material,
            params: &self.material_params,
            slot: &self.material_slot,
            shading: Shading::Screen,
        })
    }

    fn material_params_mut(&mut self) -> Option<&mut MaterialParams> {
        Some(&mut self.material_params)
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.material_slot.sync(ctx, &self.name, &self.material);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.material_slot.sync(ctx, &self.name, &self.material);
    }
}
