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
pub const ASH: u8 = 9;
// From here on, made of water: its heat is kept as enthalpy.
pub const SNOW: u8 = 10;
pub const PACKED: u8 = 11;
pub const ICE: u8 = 12;
pub const WATER: u8 = 13;
pub const COUNT: usize = 14;

/// The materials as saves write them: a material's code is its place in this
/// list. The numbers above may change, these never do, or old saves would
/// come back as something else: put a new material at the end, and leave a
/// retired one's place to what it should come back as. Up to 32.
///
/// What is not in the list is saved as air.
pub const SAVED: [u8; 14] = [
    AIR, SMOKE, STEAM, FIRE, SOIL, STONE, WOOD, CHAR, EMBER, ASH, SNOW, PACKED, ICE, WATER,
];

const CODES: [u8; COUNT] = {
    let mut codes = [0; COUNT];
    let mut code = SAVED.len();
    while code > 0 {
        code -= 1;
        codes[SAVED[code] as usize] = code as u8;
    }
    codes
};

/// A material's place in [`SAVED`]; 0, air's, for what is never saved.
#[inline(always)]
pub(crate) const fn code_of(mat: u8) -> u8 {
    CODES[mat as usize]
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

/// Snow's conductivity from its density (Yen 1981).
pub fn snow_k(density: f32) -> f32 {
    let r = density / 917.0;
    // r^1.88, near enough with r^2 * (1.12 - 0.12 r): no powf, whose last
    // bits differ between machines.
    (2.22 * r * r * (1.12 - 0.12 * r)).max(0.03)
}
