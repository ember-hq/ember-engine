//! The mixer and the orders that wait for it: what the device's
//! callback holds, and what a [`Tap`](crate::Tap) renders with no
//! device.

use std::sync::mpsc::Receiver;

use ember_servers::mixer::{Mixer, Order};

pub(crate) struct Feed {
    pub mixer: Mixer,
    pub orders: Receiver<Order>,
}

impl Feed {
    /// Take the orders that came, then the next frames.
    pub fn fill(&mut self, out: &mut [[f32; 2]]) {
        while let Ok(order) = self.orders.try_recv() {
            self.mixer.tell(order);
        }
        self.mixer.render(out);
    }
}
