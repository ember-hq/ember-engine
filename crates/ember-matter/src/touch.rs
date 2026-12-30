//! What a game does to matter: put it, dig it, press it, ask what is there.

use crate::ground;
use crate::mats::*;
use crate::world::{Cell, MELT, World};

/// A kind of matter by the name a game knows it under: "dry wood" and
/// "fresh wood" are one material with more or less water in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stuff {
    pub mat: u8,
    /// Water, kg/m3 (embers: fuel).
    pub mass: u16,
    /// Its own degrees; `None`: as the air, on the side it can be.
    pub degrees: Option<f32>,
    pub life: u8,
}

/// Every name [`stuff`] knows.
pub const NAMES: [&str; 21] = [
    "air",
    "smoke",
    "steam",
    "flame",
    "soil",
    "loose soil",
    "turf",
    "clay",
    "gravel",
    "mud",
    "stone",
    "dry wood",
    "fresh wood",
    "char",
    "ember",
    "ash",
    "fresh snow",
    "snow",
    "packed snow",
    "ice",
    "water",
];

/// The matter called `name`.
pub fn stuff(name: &str) -> Option<Stuff> {
    let of = |mat, mass, degrees, life| {
        Some(Stuff {
            mat,
            mass,
            degrees,
            life,
        })
    };
    match name {
        "air" => of(AIR, 0, None, 0),
        "smoke" => of(SMOKE, 0, Some(60.0), 220),
        "steam" => of(STEAM, 20, Some(100.0), 200),
        "flame" => of(FIRE, 0, Some(800.0), 180),
        "soil" => of(SOIL, ground::DAMP, None, 0),
        "loose soil" => of(SOIL, ground::DAMP, None, ground::LOOSE),
        "turf" => of(SOIL, ground::DAMP, None, ground::layer_bits(1)),
        "clay" => of(SOIL, ground::DAMP, None, ground::layer_bits(2)),
        "gravel" => of(SOIL, ground::DAMP, None, ground::layer_bits(3)),
        "mud" => of(SOIL, 400, Some(1.0), 0),
        "stone" => of(STONE, 0, None, 0),
        "wood" | "dry wood" => of(WOOD, 0, None, 0),
        "fresh wood" => of(WOOD, 400, None, 0),
        "char" => of(CHAR, 500, None, 0),
        "ember" => of(EMBER, 1000, Some(650.0), 0),
        "ash" => of(ASH, 0, None, 0),
        "fresh snow" => of(SNOW, 100, None, 0),
        "snow" => of(SNOW, 250, None, 0),
        "packed snow" => of(PACKED, 500, None, 0),
        "ice" => of(ICE, 917, None, 0),
        "water" => of(WATER, 1000, None, 0),
        _ => None,
    }
}

/// What a pixel is, in words and numbers a game can use.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub name: &'static str,
    /// Water in it, 0 to 1 (0 for an ember's or char's fuel).
    pub water: f32,
    /// Degrees Celsius.
    pub degrees: f32,
    /// How much of it has melted, 0 to 1: over 0.15 snow is slush.
    pub melted: f32,
    /// Of soil, which of the ground's layers it came from.
    pub layer: Option<&'static str>,
}

impl World {
    /// The cell of `stuff` as it would be here, now.
    pub fn cell_of(&self, stuff: Stuff) -> Cell {
        let air = stuff.degrees.unwrap_or(self.began().air);
        let h = match stuff.mat {
            WATER => MELT + air.clamp(1.0, 99.0) * 2.039,
            SNOW | PACKED | ICE => air.min(-0.5),
            SOIL => ground::soil_heat(air, stuff.mass),
            _ => air,
        };
        Cell {
            mat: stuff.mat,
            life: stuff.life,
            mass: stuff.mass,
            h,
        }
    }

    /// The frame of a box with walls: nothing is put or read there.
    #[inline(always)]
    pub(crate) fn rim(&self) -> i32 {
        self.window.is_none() as i32
    }

    #[inline(always)]
    pub(crate) fn inside(&self, x: i32, y: i32) -> bool {
        let rim = self.rim();
        x >= rim && y >= rim && x < self.w as i32 - rim && y < self.h as i32 - rim
    }

    /// Fills the rectangle; what was there is gone. The pixels written.
    /// Soil and stone put with no degrees of their own are as warm as their
    /// depth makes them ([`set_ground`](World::set_ground)).
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, stuff: Stuff) -> u32 {
        let cell = self.cell_of(stuff);
        let (mut n, rim) = (0, self.rim());
        self.note_laid([x, y, w, h], stuff.mat);
        for py in y.max(rim)..(y.saturating_add(h)).min(self.h as i32 - rim) {
            for px in x.max(rim)..(x.saturating_add(w)).min(self.w as i32 - rim) {
                n += self.write_cell(px as usize, py as usize, cell) as u32;
            }
        }
        let loose = stuff.mat == SOIL && stuff.life & ground::LOOSE != 0;
        if matches!(stuff.mat, SOIL | STONE) && stuff.degrees.is_none() && !loose {
            let (top, end) = (y, y.saturating_add(h).min(self.h as i32 - rim));
            let [x0, _, x1, _] = self.may_change();
            for px in x.max(x0)..(x.saturating_add(w)).min(x1) {
                if top.max(rim) < end {
                    self.temper(px as usize, top.max(rim) as usize, end as usize);
                }
            }
        }
        n
    }

    /// Fills the disc where it is open, so nothing solid is lost: a bucket,
    /// a shovel emptied. Soil comes out loose, and thawed: it was just dug.
    /// The pixels written.
    pub fn pour_circle(&mut self, x: f32, y: f32, r: f32, mut stuff: Stuff) -> u32 {
        if stuff.mat == SOIL {
            stuff.life |= ground::LOOSE;
            stuff.degrees = stuff.degrees.or(Some(self.ambient.max(2.0)));
        }
        let cell = self.cell_of(stuff);
        self.disc(x, y, r, |g, px, py| {
            open(g.mat(py * g.w + px)) && g.write_cell(px, py, cell)
        })
    }

    /// Whether a twig pressed into this pixel breaks: hard ground, ice and
    /// packed snow; loose snow and water let it in.
    pub fn snaps(&self, x: i32, y: i32) -> bool {
        self.inside(x, y)
            && matches!(
                self.mat(y as usize * self.w + x as usize),
                SOIL | STONE | ICE | PACKED
            )
    }

    /// Lays a pixel of `stuff` on what lies at this place: in the first open
    /// pixel above. Litter never piles up, or a fallen tree would lie on
    /// posts of its own needles. `false` when it lay no pixel.
    pub fn litter(&mut self, x: i32, y: i32, stuff: Stuff) -> bool {
        let cell = self.cell_of(stuff);
        for py in (y - 64..=y).rev() {
            if !self.inside(x, py) {
                return false;
            }
            let at = py as usize * self.w + x as usize;
            if self.mat(at) == BODY {
                return false;
            }
            if open(self.mat(at)) {
                let bare = self.mat(at + self.w) != stuff.mat;
                if bare {
                    self.put(x as usize, py as usize, cell);
                }
                return bare;
            }
        }
        false
    }

    /// Digs what is loose out of the disc: snow, slush, water, ash, thawed
    /// soil. What is hard (ice, stone, wood, frozen soil) only with `hard`.
    /// How many pixels of each material came out, by its number.
    pub fn dig_circle(&mut self, x: f32, y: f32, r: f32, hard: bool) -> [u32; COUNT] {
        let mut out = [0; COUNT];
        self.disc(x, y, r, |g, px, py| {
            let c = g.cells[py * g.w + px];
            let soft =
                matches!(c.mat, SNOW | PACKED | WATER | ASH) || c.mat == SOIL && ground::thawed(&c);
            let take = !open(c.mat) && c.mat != BODY && (soft || hard);
            if take {
                out[c.mat as usize] += 1;
                g.put(
                    px,
                    py,
                    Cell {
                        mat: AIR,
                        life: 0,
                        mass: 0,
                        h: g.ambient,
                    },
                );
            }
            take
        });
        if out.iter().any(|&n| n > 0) {
            self.cut_rim(x, y, r);
        }
        out
    }

    pub(crate) fn disc(
        &mut self,
        x: f32,
        y: f32,
        r: f32,
        mut f: impl FnMut(&mut World, usize, usize) -> bool,
    ) -> u32 {
        let mut n = 0;
        let r = r.clamp(0.0, 512.0);
        for py in (y - r).floor() as i32..=(y + r).ceil() as i32 {
            for px in (x - r).floor() as i32..=(x + r).ceil() as i32 {
                let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                if self.inside(px, py) && dx * dx + dy * dy <= r * r {
                    n += f(self, px as usize, py as usize) as u32;
                }
            }
        }
        n
    }

    /// A boot or a runner from `x` on, `wide` pixels: the snow under it
    /// packs, as deep as a body sinks into it. The pixels packed.
    pub fn press_down(&mut self, x: i32, wide: i32) -> u32 {
        self.press_down_from(x, wide, 0)
    }

    /// [`World::press_down`] for a boot under something: only what is at
    /// row `from` or below it.
    pub fn press_down_from(&mut self, x: i32, wide: i32, from: i32) -> u32 {
        let mut n = 0;
        for px in x.max(1)..(x.saturating_add(wide)).min(self.w as i32 - 1) {
            if let Some(y) = self.surface_from(px, from) {
                n += self.print(px as usize, y) as u32;
            }
        }
        n
    }

    /// The row of the first thing in column `x` that rests on something. A
    /// body is not matter: what lies on it counts, it does not.
    pub fn surface(&self, x: i32) -> Option<usize> {
        self.surface_from(x, 0)
    }

    /// [`World::surface`] from row `from` down: what is under a tree, or
    /// under the snow that lies on one.
    pub fn surface_from(&self, x: i32, from: i32) -> Option<usize> {
        if x < 1 || x > self.w as i32 - 2 {
            return None;
        }
        let at = |y: usize| self.mat(y * self.w + x as usize);
        (from.max(1) as usize..self.h - 1)
            .find(|&y| !open(at(y)) && at(y) != BODY && !open(at(y + 1)))
    }

    /// How many pixels of a box [`look`](Self::look) calls `name`.
    pub fn count_in(&self, x: i32, y: i32, w: i32, h: i32, name: &str) -> u32 {
        let rows = y.max(0)..y.saturating_add(h).min(self.h as i32);
        let all = rows
            .flat_map(|y| (x.max(0)..x.saturating_add(w).min(self.w as i32)).map(move |x| (x, y)));
        all.filter(|&(x, y)| self.look(x, y).is_some_and(|l| l.name == name))
            .count() as u32
    }

    /// What is at a pixel; `None` outside the world.
    pub fn look(&self, x: i32, y: i32) -> Option<Look> {
        if !self.inside(x, y) {
            return None;
        }
        let c = self.cells[y as usize * self.w + x as usize];
        let frozen = if c.mat == SOIL {
            !ground::thawed(&c)
        } else {
            c.h < 0.0
        };
        let melted = if c.mat >= SNOW {
            (c.h / MELT).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let name = match c.mat {
            SNOW | PACKED if melted > crate::world::SLUSH => "slush",
            SNOW if c.mass < crate::footing::FRESH => "fresh snow",
            SOIL if frozen => "frozen soil",
            SOIL if c.mass > crate::world::MUD => "mud",
            WOOD if frozen && c.amount() > 150 => "frozen wood",
            WOOD if c.amount() > 150 => "fresh wood",
            WOOD if c.amount() == 0 && self.tinder(&c) => "tinder",
            WOOD => "dry wood",
            FIRE => "flame",
            BODY => "air",
            m => MATS[m as usize].name,
        };
        let water = if matches!(c.mat, EMBER | CHAR | STONE) {
            0.0
        } else {
            let wood = c.mat == WOOD;
            (if wood { c.amount() } else { c.mass }) as f32 / 1000.0
        };
        Some(Look {
            name,
            water,
            degrees: World::degrees(&c),
            melted,
            layer: (c.mat == SOIL).then(|| ground::LAYERS[ground::layer(c.life)]),
        })
    }
}
