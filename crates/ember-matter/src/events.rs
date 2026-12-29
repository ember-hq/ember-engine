//! What happened, for sounds: counted by kind and block, told a few times a
//! second. Listening reads the world and never changes it.

use crate::mats::*;
use crate::world::{BLOCK, World};

/// What can happen to matter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Happening {
    /// Wood or char began to glow.
    Caught,
    /// Water put out an ember.
    Hissed,
    /// Snow or ice became water.
    Melted,
    /// Water became ice.
    Froze,
    /// Water fell on something, or soil into water.
    Splashed,
    /// Firm ground came loose.
    Slumped,
    /// Wood burnt through: only embers are left from its top to its bottom.
    Collapsed,
}

impl Happening {
    pub const ALL: [Happening; 7] = [
        Happening::Caught,
        Happening::Hissed,
        Happening::Melted,
        Happening::Froze,
        Happening::Splashed,
        Happening::Slumped,
        Happening::Collapsed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Happening::Caught => "caught",
            Happening::Hissed => "hissed",
            Happening::Melted => "melted",
            Happening::Froze => "froze",
            Happening::Splashed => "splashed",
            Happening::Slumped => "slumped",
            Happening::Collapsed => "collapsed",
        }
    }

    /// The fewest ticks between two events of this kind in one block.
    fn pause(self) -> u32 {
        match self {
            Happening::Melted | Happening::Froze => 30,
            _ => 15,
        }
    }
}

/// One thing that happened in one block.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Event {
    pub kind: Happening,
    /// Its middle, in pixels of the world.
    pub at: [f32; 2],
    /// How many pixels.
    pub amount: u32,
}

#[derive(Clone, Copy, Default)]
struct Slot {
    n: u32,
    x: u64,
    y: u64,
    /// The tick its first pixel came, and when it may be told.
    first: u32,
    next: u32,
}

/// Pixels gather this many ticks before they are told: a splash is one.
const GATHER: u32 = 4;
/// How far a drop falls before it makes a sound, in pixels.
pub(crate) const A_FALL: u8 = 4;
/// The thickest wood looked through for `Collapsed`, in pixels each way.
const THICK: usize = 24;

/// What happened and was not told yet. Empty when nobody listens.
#[derive(Default)]
pub(crate) struct Notes {
    /// By kind, then block.
    slots: Vec<Slot>,
    /// The slots with something in them.
    full: Vec<u32>,
}

impl World {
    /// Whether [`events`](Self::events) has anything to tell. Off at first,
    /// and off again it forgets what it had.
    pub fn listen(&mut self, on: bool) {
        if on == self.notes.slots.is_empty() {
            self.notes = Notes::default();
            if on {
                self.notes.slots = vec![Slot::default(); Happening::ALL.len() * self.bw * self.bh];
            }
        }
    }

    #[inline(always)]
    pub(crate) fn note(&mut self, kind: Happening, x: usize, y: usize) {
        if !self.notes.slots.is_empty() {
            self.write_note(kind, x, y);
        }
    }

    #[cold]
    fn write_note(&mut self, kind: Happening, x: usize, y: usize) {
        let blocks = self.bw * self.bh;
        let i = kind as usize * blocks + y / BLOCK * self.bw + x / BLOCK;
        let slot = &mut self.notes.slots[i];
        if slot.n == 0 {
            slot.first = self.tick;
            self.notes.full.push(i as u32);
        }
        slot.n += 1;
        slot.x += x as u64;
        slot.y += y as u64;
    }

    /// The wood at `x`, `y` just caught: told when it was the last wood of
    /// its column.
    pub(crate) fn burnt_through(&mut self, x: usize, y: usize) {
        if self.notes.slots.is_empty() {
            return;
        }
        let solid = |y: usize| matches!(self.mat(y * self.w + x), WOOD | CHAR | EMBER);
        let top = (y.saturating_sub(THICK)..y).rev().take_while(|&y| solid(y));
        let bottom = (y + 1..(y + THICK).min(self.h)).take_while(|&y| solid(y));
        let mut tall = 1;
        for y in top.chain(bottom) {
            if self.mat(y * self.w + x) == WOOD {
                return;
            }
            tall += 1;
        }
        if tall > 2 {
            self.note(Happening::Collapsed, x, y);
        }
    }

    /// Takes what happened since: at most one event for each kind and block
    /// of 64 pixels, four times a second (twice for what melts and freezes).
    pub fn events(&mut self, out: &mut Vec<Event>) {
        out.clear();
        if self.notes.full.is_empty() {
            return;
        }
        let blocks = self.bw * self.bh;
        let tick = self.tick;
        let slots = &mut self.notes.slots;
        self.notes.full.retain(|&i| {
            let slot = &mut slots[i as usize];
            // The tick may wrap: compared by how far apart they are.
            let early = |then: u32| (tick.wrapping_sub(then) as i32) < 0;
            if early(slot.first.wrapping_add(GATHER)) || slot.next != 0 && early(slot.next) {
                return true;
            }
            let kind = Happening::ALL[i as usize / blocks];
            let n = slot.n as f32;
            out.push(Event {
                kind,
                at: [slot.x as f32 / n + 0.5, slot.y as f32 / n + 0.5],
                amount: slot.n,
            });
            *slot = Slot {
                next: tick.wrapping_add(kind.pause()).max(1),
                ..Slot::default()
            };
            false
        });
    }
}
