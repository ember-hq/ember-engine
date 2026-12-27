//! What the renderer sent the GPU in a frame (v0.5 Q10, ADR-126): a few
//! counters, cheap enough to keep on, read by `ember-editor perf` and
//! the editor's Profiler tab.
//!
//! macroquad gathers draws into one GPU draw call until something
//! changes between two of them: the texture, the model matrix, the
//! material or one of its uniforms, the render target, the clip. These
//! counters say how often each happened, so a frame that sends
//! thousands of draw calls shows why.

/// The counts of one frame. See the module docs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Draw requests (`RenderingServer::draw_count` counts them too).
    pub draws: u64,
    /// Sprites drawn, and how many of them under a model matrix (a turn,
    /// a flip or a skew) were drawn placed: the matrix's move given with
    /// each vertex, so that they share draw calls.
    pub sprites: u64,
    pub placed: u64,
    /// Draws under a model matrix that macroquad got as is: each new
    /// matrix starts a draw call.
    pub model_draws: u64,
    /// A sprite with another texture than the sprite just before.
    pub texture_switches: u64,
    /// A material picked, or one of its uniforms or textures set.
    pub material_changes: u64,
    /// The queue drawn before the frame's end.
    pub flushes: u64,
    /// Drawing moved to another picture (render target) or back.
    pub target_switches: u64,
    /// Vertices the renderer itself built (sprites, normal maps, lights,
    /// shadows); text and shapes are not counted.
    pub vertices: u64,
}

impl RenderStats {
    /// An upper guess of the GPU draw calls: one, plus one for each
    /// thing that starts a new one.
    pub fn draw_calls_guess(&self) -> u64 {
        1 + self.model_draws
            + self.texture_switches
            + self.material_changes
            + self.flushes
            + self.target_switches
    }

    /// One line for a log: `sprites 4000 (0 on the CPU), …`.
    pub fn line(&self) -> String {
        format!(
            "~{} draw calls: {} draws, {} sprites ({} placed), {} under a model matrix, \
             {} texture switches, {} material changes, {} flushes, {} target switches, {} vertices",
            self.draw_calls_guess(),
            self.draws,
            self.sprites,
            self.placed,
            self.model_draws,
            self.texture_switches,
            self.material_changes,
            self.flushes,
            self.target_switches,
            self.vertices
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guess_adds_every_break_to_one() {
        let s = RenderStats {
            model_draws: 3,
            texture_switches: 2,
            material_changes: 1,
            flushes: 4,
            target_switches: 5,
            ..Default::default()
        };
        assert_eq!(s.draw_calls_guess(), 16);
        assert!(s.line().starts_with("~16 draw calls"));
        assert_eq!(RenderStats::default().draw_calls_guess(), 1);
    }
}
