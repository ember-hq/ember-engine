//! What a renderer sent the GPU in a frame (v0.5 Q10, ADR-126): a few
//! counters, cheap enough to keep on, read by `ember-editor perf` and
//! the editor's Profiler tab through
//! [`RenderingServer::frame_stats`](crate::RenderingServer::frame_stats).
//!
//! They live here, not in a backend, so that the tools read them from
//! any backend (ADR-135). A backend counts what it has a notion of and
//! leaves the rest at zero. Sprites are gathered into batches of one
//! texture; these counters say how many batches there were and what
//! ended them, so a frame that sends thousands of draw calls shows why.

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
    /// Batches of sprites drawn: the queue's (sprites gathered by
    /// texture, ADR-126) and each sprite that could not wait (an effect,
    /// a material, another blend).
    pub batches: u64,
    /// Sprite batches drawn with another texture than the one before.
    pub texture_switches: u64,
    /// The queue drawn before the frame's end.
    pub flushes: u64,
    /// Vertices the renderer itself built (sprites, normal maps, lights,
    /// shadows); text and shapes are not counted.
    pub vertices: u64,
}

impl RenderStats {
    /// A guess of the GPU draw calls: a sprite batch each, and one for
    /// each other thing that starts one. Text and shapes changing
    /// textures inside the backend are not seen, so a UI sends more.
    pub fn draw_calls_guess(&self) -> u64 {
        (self.batches + self.flushes).max(1)
    }

    /// One line for a log: `~2 draw calls: 4000 draws, …`.
    pub fn line(&self) -> String {
        format!(
            "~{} draw calls: {} draws, {} sprites ({} placed) in {} batches, \
             {} texture switches, {} flushes, {} vertices",
            self.draw_calls_guess(),
            self.draws,
            self.sprites,
            self.placed,
            self.batches,
            self.texture_switches,
            self.flushes,
            self.vertices
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guess_adds_batches_and_breaks() {
        let s = RenderStats {
            batches: 3,
            texture_switches: 2,
            flushes: 4,
            ..Default::default()
        };
        assert_eq!(s.draw_calls_guess(), 7);
        assert!(s.line().starts_with("~7 draw calls"));
        assert_eq!(RenderStats::default().draw_calls_guess(), 1);
    }
}
