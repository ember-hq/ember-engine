//! A backend, as the tools see it (ADR-135, the first door of ADR-134).
//!
//! `ember-editor play`, `render`, `test` and `perf` play a game with no
//! window on screen and read what was drawn. They need three things a
//! [`RenderingServer`] alone does not give: a renderer that draws on a
//! picture of a given size, something that calls them frame after frame
//! while that renderer can draw, and a word on whether it can start at
//! all here. [`Backend`] is those three. The tools are written against
//! it, so a second backend is one more `impl`, not a second set of
//! tools.
//!
//! The rest of what the tools read is on the trait every renderer
//! already has: [`read_back`](RenderingServer::read_back),
//! [`wait_for_gpu`](RenderingServer::wait_for_gpu) and
//! [`frame_stats`](RenderingServer::frame_stats).
//!
//! The window a player sees, its input and its platform are not here:
//! that is the host's door, which comes next (ADR-134, 0b).

use crate::{MockRenderer, RenderingServer};

/// A way to draw, for the tools that run with no window. See the module
/// docs. Never built: a backend is a type, picked by name.
pub trait Backend: 'static {
    /// What draws.
    type Renderer: RenderingServer + 'static;

    /// The name it is asked for by (`--backend <name>`).
    const NAME: &'static str;

    /// Whether [`offscreen`](Self::offscreen) pictures hold what was
    /// drawn. `false` for a backend that only goes through the motions.
    const DRAWS: bool;

    /// `Err` with what is missing when this backend cannot start here
    /// (no display for the window its GPU context needs, say), in words
    /// for the person at the terminal.
    fn ready() -> Result<(), String> {
        Ok(())
    }

    /// A renderer that draws every frame on a picture of `width` ×
    /// `height` pixels, one pixel per unit, each frame starting black.
    /// [`read_back`](RenderingServer::read_back) gives the picture.
    ///
    /// Call it inside [`run_hidden`](Self::run_hidden)'s `frame`, not
    /// before: a GPU backend has its context only from then on.
    fn offscreen(width: u32, height: u32) -> Self::Renderer;

    /// Call `frame` again and again until it returns `false`, with
    /// whatever this backend needs alive around it (a hidden window and
    /// its GPU context). Frames are not paced by a display. `title`
    /// names the window, where one exists.
    fn run_hidden(title: &str, frame: impl FnMut() -> bool + 'static);
}

/// No GPU, no window, no pictures: the game runs, its scripts run, its
/// draws are asked for and dropped. For a machine with no display, and
/// the proof that the tools need nothing of a backend beyond
/// [`Backend`]. Text is measured by the mock's fixed widths, so a
/// layout is not the one a player sees.
pub struct Headless;

impl Backend for Headless {
    type Renderer = MockRenderer;
    const NAME: &'static str = "headless";
    const DRAWS: bool = false;

    fn offscreen(_width: u32, _height: u32) -> MockRenderer {
        let mut renderer = MockRenderer::new();
        renderer.forget_each_frame = true;
        renderer
    }

    fn run_hidden(_title: &str, mut frame: impl FnMut() -> bool + 'static) {
        while frame() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_core::Color;
    use ember_core::math::Rect;

    /// A tool written against the trait alone: a few frames, each drawn.
    fn play<B: Backend>(frames: u32) -> (u32, u64) {
        use std::cell::RefCell;
        use std::rc::Rc;
        let seen = Rc::new(RefCell::new((0, 0)));
        let (out, mut renderer) = (seen.clone(), None);
        B::run_hidden("test", move || {
            let r = renderer.get_or_insert_with(|| B::offscreen(64, 36));
            r.begin_frame(Rect::new(0.0, 0.0, 64.0, 36.0));
            r.draw_rect(Rect::new(1.0, 1.0, 2.0, 2.0), Color::WHITE);
            r.end_frame();
            r.wait_for_gpu();
            let mut seen = out.borrow_mut();
            seen.0 += 1;
            seen.1 = r.draw_count();
            seen.0 < frames
        });
        let (frames, draws) = *seen.borrow();
        (frames, draws)
    }

    #[test]
    fn the_headless_backend_runs_frames_until_told_to_stop() {
        assert_eq!(Headless::ready(), Ok(()));
        assert_eq!(play::<Headless>(5), (5, 5));
    }

    /// A long run must not keep every draw it was ever asked for.
    #[test]
    fn the_headless_renderer_forgets_the_frame_before() {
        let mut r = Headless::offscreen(8, 8);
        for _ in 0..3 {
            r.begin_frame(Rect::new(0.0, 0.0, 8.0, 8.0));
            r.draw_rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            r.end_frame();
        }
        assert_eq!(r.calls().len(), 1, "only the last frame's calls are kept");
        assert_eq!(r.draw_count(), 3, "the count goes on");
    }

    #[test]
    fn a_headless_picture_is_black_and_the_stats_are_zero() {
        let mut r = Headless::offscreen(8, 8);
        let picture = r
            .read_back(Rect::new(0.0, 0.0, 8.0, 4.0))
            .expect("a picture");
        assert_eq!((picture.width(), picture.height()), (8, 4));
        assert_eq!(r.frame_stats(), crate::RenderStats::default());
    }
}
