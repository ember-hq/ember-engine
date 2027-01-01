//! `Dissolve2D`: one look of a place turning into another (ADR-158).

use ember_macros::Node;

use crate::material::{MaterialParams, MaterialRef, MaterialSlot, Shading};
use crate::{Node, NodeContext};

/// Dissolves its first child's subtree into its second's as `progress`
/// goes from 0 to 1. Key `progress` on the timeline, tween it or set it
/// from a script. Both looks keep running; only what is drawn changes.
#[derive(Node, Debug, Clone)]
#[class_name = "Dissolve2D"]
pub struct Dissolve2D {
    name: String,
    /// How far along: 0 the first child alone, 1 the second alone.
    #[export]
    pub progress: f32,
    /// The shader between the two: `dissolve` (built in) or a project
    /// .eshader file with the uniforms `progress` and `inverse`.
    #[export]
    pub material: String,
    /// The shader's other values, by name.
    #[export]
    pub material_params: MaterialParams,
    #[export]
    pub visible: bool,
    /// Where both looks sort among the other nodes, as one block.
    #[export]
    pub z: f32,
    material_slot: MaterialSlot,
    /// The material it was told is no dissolve.
    told: String,
}

impl Default for Dissolve2D {
    fn default() -> Self {
        Self {
            name: "Dissolve2D".into(),
            progress: 0.0,
            material: "dissolve".into(),
            material_params: MaterialParams::default(),
            visible: true,
            z: 0.0,
            material_slot: MaterialSlot::default(),
            told: String::new(),
        }
    }
}

impl Dissolve2D {
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// Set how far along it is.
    pub fn at(mut self, progress: f32) -> Self {
        self.progress = progress;
        self
    }

    /// The look to draw where only one can be: the nearer.
    pub(crate) fn nearer(&self) -> usize {
        usize::from(self.progress >= 0.5)
    }

    fn sync(&mut self, ctx: &mut NodeContext) {
        self.material_slot
            .sync(ctx, &self.name, &self.material, &self.material_params);
        let Some(code) = self.material_slot.code(&self.material) else {
            return;
        };
        let has = |name| code.params.iter().any(|p| p.name == name);
        if (has("progress") && has("inverse")) || self.told == self.material {
            return;
        }
        self.told.clone_from(&self.material);
        ctx.tree().report_error(format!(
            "`{}` cannot dissolve ({}): a dissolve's shader has the uniforms `progress` and \
             `inverse`",
            self.material, self.name
        ));
    }
}

impl Node for Dissolve2D {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn material(&self) -> Option<MaterialRef<'_>> {
        Some(MaterialRef {
            name: &self.material,
            params: &self.material_params,
            slot: &self.material_slot,
            // The tree lays its looks through it, not the node itself.
            shading: Shading::Own,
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
        self.sync(ctx);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.sync(ctx);
    }
}
