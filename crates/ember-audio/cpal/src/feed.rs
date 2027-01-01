//! The mixer and the orders that wait for it: what the device's
//! callback holds, and what a [`Tap`](crate::Tap) renders with no
//! device.

use std::sync::mpsc::{Receiver, SyncSender};

use ember_servers::mixer::{Mixer, Order};
use ember_servers::{Buses, SoundId};

/// What the game's thread tells the device's.
pub(crate) enum Told {
    Order(Order),
    /// What a sound's left and right are multiplied by.
    Sides(SoundId, f32, f32),
    /// A mix's effects and ducking.
    Buses(Box<Buses>),
    /// The bus a sound draws on.
    Bus(SoundId, usize),
}

pub(crate) struct Feed {
    /// On: silence, and every sound stays where it is.
    pub held: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub mixer: Mixer,
    pub orders: Receiver<Told>,
    /// Where replaced buses go, for the game's thread to free.
    pub spent: SyncSender<Buses>,
}

impl Feed {
    /// Take the orders that came, then the next frames.
    pub fn fill(&mut self, out: &mut [[f32; 2]]) {
        if self.held.load(std::sync::atomic::Ordering::Relaxed) {
            out.fill([0.0; 2]);
            return;
        }
        while let Ok(told) = self.orders.try_recv() {
            match told {
                Told::Order(order) => self.mixer.tell(order),
                Told::Sides(sound, left, right) => self.mixer.set_sides(sound, left, right),
                Told::Buses(buses) => {
                    // Full only if the game never calls `flush`.
                    let _ = self.spent.try_send(self.mixer.set_buses(*buses));
                }
                Told::Bus(sound, bus) => self.mixer.set_bus(sound, bus),
            }
        }
        self.mixer.render(out);
    }
}
