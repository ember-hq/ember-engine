//! The materials, as data.

pub const AIR: u8 = 0;
pub const SMOKE: u8 = 1;
pub const STEAM: u8 = 2;
pub const FIRE: u8 = 3;
pub const SOIL: u8 = 4;
pub const STONE: u8 = 5;
pub const WOOD: u8 = 6;
/// Burnt black, out: it lights again sooner than wood.
pub const CHAR: u8 = 7;
pub const EMBER: u8 = 8;
/// Where a body is: no matter of its own, and matter does not get in
/// (`bodies.rs`). `life` is 1 when the body stands still for good.
pub const BODY: u8 = 9;
pub const ASH: u8 = 10;
// From here on, made of water: its heat is kept as enthalpy.
pub const SNOW: u8 = 11;
pub const PACKED: u8 = 12;
pub const ICE: u8 = 13;
pub const WATER: u8 = 14;
pub const COUNT: usize = 15;

/// What each material is in a saved world, by its number here. These never
/// change: a new material takes the next free one, and the numbers above may
/// be put in another order. 14 is free. A body is no matter: a world is
/// saved with air where one is.
const SAVED: [u8; COUNT] = {
    let mut to = [0; COUNT];
    let mut n = 0;
    while n < COUNT {
        to[n] = match n as u8 {
            AIR | BODY => 0,
            SMOKE => 1,
            STEAM => 2,
            FIRE => 3,
            SOIL => 4,
            STONE => 5,
            WOOD => 6,
            CHAR => 7,
            EMBER => 8,
            ASH => 9,
            SNOW => 10,
            PACKED => 11,
            ICE => 12,
            WATER => 13,
            _ => panic!("a material without a saved code"),
        };
        n += 1;
    }
    to
};

/// The code of the material `m` in a saved world: it stays the same when
/// materials are added.
pub const fn saved_code(m: u8) -> u8 {
    SAVED[m as usize]
}

/// The material a saved world calls `code`; `None`: a newer engine's.
pub fn from_saved_code(code: u8) -> Option<u8> {
    (0..COUNT as u8).find(|&m| SAVED[m as usize] == code)
}

/// How a material moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Still,
    Powder,
    Liquid,
    Gas,
}

pub struct Mat {
    pub name: &'static str,
    pub moves: Move,
    /// W/mK. For snow the number is worked out from its density instead.
    pub k: f32,
    /// kJ/m3K without the water in it.
    pub heat_capacity: f32,
    /// Made of water: its heat is kept as enthalpy (see `world.rs`).
    pub h2o: bool,
    /// The share of the sun it takes in. Snow throws most of it back.
    pub sun: f32,
}

const fn mat(
    name: &'static str,
    moves: Move,
    k: f32,
    heat_capacity: f32,
    h2o: bool,
    sun: f32,
) -> Mat {
    Mat {
        name,
        moves,
        k,
        heat_capacity,
        h2o,
        sun,
    }
}

/// Air and the gases conduct more (0.6) than still air (0.025): it stands for
/// the 15 W/m2K a surface trades with moving air. They hold ten times real
/// air's heat, or the step would not be stable.
pub const MATS: [Mat; COUNT] = [
    mat("air", Move::Still, 0.6, 12.0, false, 0.0),
    mat("smoke", Move::Gas, 0.6, 12.0, false, 0.0),
    mat("steam", Move::Gas, 0.6, 12.0, false, 0.0),
    mat("fire", Move::Gas, 0.6, 12.0, false, 0.0),
    mat("soil", Move::Still, 0.8, 2000.0, false, 0.85),
    mat("stone", Move::Still, 2.0, 2000.0, false, 0.7),
    mat("wood", Move::Still, 0.15, 850.0, false, 0.7),
    mat("char", Move::Still, 0.15, 400.0, false, 0.95),
    mat("ember", Move::Still, 0.15, 400.0, false, 0.9),
    mat("body", Move::Still, 0.15, 850.0, false, 0.7),
    mat("ash", Move::Powder, 0.1, 500.0, false, 0.7),
    mat("snow", Move::Powder, 0.0, 0.0, true, 0.25),
    mat("packed snow", Move::Still, 0.0, 0.0, true, 0.3),
    mat("ice", Move::Still, 2.22, 0.0, true, 0.5),
    mat("water", Move::Liquid, 0.6, 0.0, true, 0.9),
];

/// Air or a gas: solids and liquids pass through it.
#[inline(always)]
pub fn open(m: u8) -> bool {
    m <= FIRE
}

/// Matter that carries weight: no gas, no water, no ash.
#[inline(always)]
pub const fn holds(m: u8) -> bool {
    m > FIRE && m != WATER && m != ASH && m != BODY
}

/// Snow's conductivity from its density (Yen 1981).
pub fn snow_k(density: f32) -> f32 {
    let r = density / 917.0;
    // r^1.88, near enough with r^2 * (1.12 - 0.12 r): no powf, whose last
    // bits differ between machines.
    (2.22 * r * r * (1.12 - 0.12 * r)).max(0.03)
}
