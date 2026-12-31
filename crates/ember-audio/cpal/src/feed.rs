//! The mixer and the orders that wait for it: what the device's
//! callback holds, and what a [`Tap`](crate::Tap) renders with no
//! device.

use std::sync::mpsc::Receiver;

use ember_servers::SoundId;
use ember_servers::mixer::{Mixer, Order};

/// What the game's thread tells the device's.
pub(crate) enum Told {
    Order(Order),
    /// What a sound's left and right are multiplied by.
    Sides(SoundId, f32, f32),
}

pub(crate) struct Feed {
    pub mixer: Mixer,
    pub orders: Receiver<Told>,
}

impl Feed {
    /// Take the orders that came, then the next frames.
    pub fn fill(&mut self, out: &mut [[f32; 2]]) {
        while let Ok(told) = self.orders.try_recv() {
            match told {
                Told::Order(order) => self.mixer.tell(order),
                Told::Sides(sound, left, right) => self.mixer.set_sides(sound, left, right),
            }
        }
        self.mixer.render(out);
    }
}
