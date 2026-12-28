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
