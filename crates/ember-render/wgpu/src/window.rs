//! What a window's host and its renderer say to each other.
//!
//! The game owns the renderer; the host owns the window. The host tells
//! the renderer when the window changed size, and may ask for a picture
//! of the next frame, through a [`WindowLink`] they both hold.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ember_core::Image;

#[derive(Default)]
struct Shared {
    /// A new size the renderer has not taken yet: pixels, and pixels
    /// per unit.
    size: Option<(u32, u32, f32)>,
    capture_asked: bool,
    captured: Option<Image>,
    /// How long the renderer waited for the display.
    waited: Duration,
}

/// The host's end of a renderer that draws in a window.
#[derive(Clone, Default)]
pub struct WindowLink(Rc<RefCell<Shared>>);

impl WindowLink {
    /// The window is now `width` × `height` pixels, `scale` of them to
    /// a unit. The renderer follows at its next frame.
    pub fn resize(&self, width: u32, height: u32, scale: f32) {
        self.0.borrow_mut().size = Some((width, height, scale));
    }

    /// Ask for a picture of the next frame, as the window shows it.
    pub fn capture(&self) {
        self.0.borrow_mut().capture_asked = true;
    }

    /// The picture asked for, once its frame is drawn. `None` until
    /// then, and on a system whose windows cannot be read.
    pub fn take_capture(&self) -> Option<Image> {
        self.0.borrow_mut().captured.take()
    }

    /// How long the renderer waited for the display to take a frame,
    /// since the last call: not the game's work.
    pub fn take_waited(&self) -> Duration {
        std::mem::take(&mut self.0.borrow_mut().waited)
    }

    pub(crate) fn waited(&self, time: Duration) {
        self.0.borrow_mut().waited += time;
    }

    pub(crate) fn take_size(&self) -> Option<(u32, u32, f32)> {
        self.0.borrow_mut().size.take()
    }

    pub(crate) fn capture_asked(&self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().capture_asked)
    }

    pub(crate) fn captured(&self, image: Image) {
        self.0.borrow_mut().captured = Some(image);
    }
}

/// The size of the surface for a window of `width` × `height` pixels
/// with `scale` of them to a unit, on a GPU that takes `most` a side:
/// the window's own, or the same shape made smaller, which the system
/// stretches over the window. The scale follows, so the window is as
/// many units across.
pub(crate) fn surface_size(width: u32, height: u32, scale: f32, most: u32) -> (u32, u32, f32) {
    let (width, height) = (width.max(1), height.max(1));
    let longest = width.max(height);
    if longest <= most {
        return (width, height, scale);
    }
    let less = |side: u32| (u64::from(side) * u64::from(most) / u64::from(longest)).max(1) as u32;
    (
        less(width),
        less(height),
        scale * most as f32 / longest as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_is_the_windows_size_up_to_what_the_gpu_takes() {
        assert_eq!(surface_size(1920, 1080, 2.0, 4096), (1920, 1080, 2.0));
        assert_eq!(surface_size(4096, 4096, 1.5, 4096), (4096, 4096, 1.5));
        assert_eq!(surface_size(0, 0, 1.0, 4096), (1, 1, 1.0));
    }

    #[test]
    fn a_larger_window_keeps_its_shape_and_its_units() {
        let (w, h, scale) = surface_size(5120, 1440, 2.0, 4096);
        assert_eq!((w, h), (4096, 1152));
        assert_eq!(w as f32 / scale, 2560.0);
        assert_eq!(h as f32 / scale, 720.0);
        assert_eq!(surface_size(1, 100_000, 1.0, 2048).0, 1);
        let (w, h, _) = surface_size(u32::MAX, u32::MAX, 1.0, 2048);
        assert_eq!((w, h), (2048, 2048));
    }
}
