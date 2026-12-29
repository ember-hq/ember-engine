//! The materials, as data.

pub const AIR: u8 = 0;
pub const SMOKE: u8 = 1;
pub const STEAM: u8 = 2;
pub const FIRE: u8 = 3;
pub const SOIL: u8 = 4;
pub const STONE: u8 = 5;
pub const WOOD: u8 = 6;
pub const EMBER: u8 = 7;
pub const ASH: u8 = 8;
pub const SNOW: u8 = 9;
pub const PACKED: u8 = 10;
pub const ICE: u8 = 11;
pub const WATER: u8 = 12;
pub const COUNT: usize = 13;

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
}

const fn mat(name: &'static str, moves: Move, k: f32, heat_capacity: f32, h2o: bool) -> Mat {
    Mat { name, moves, k, heat_capacity, h2o }
}

/// Air and the gases conduct more (0.6) than still air (0.025): it stands for
/// the 15 W/m2K a surface trades with moving air. They hold ten times real
/// air's heat, or the step would not be stable.
pub const MATS: [Mat; COUNT] = [
    mat("air", Move::Still, 0.6, 12.0, false),
    mat("smoke", Move::Gas, 0.6, 12.0, false),
    mat("steam", Move::Gas, 0.6, 12.0, false),
    mat("fire", Move::Gas, 0.6, 12.0, false),
    mat("soil", Move::Still, 0.8, 2000.0, false),
    mat("stone", Move::Still, 2.0, 2000.0, false),
    mat("wood", Move::Still, 0.15, 850.0, false),
    mat("ember", Move::Still, 0.15, 400.0, false),
    mat("ash", Move::Powder, 0.1, 500.0, false),
    mat("snow", Move::Powder, 0.0, 0.0, true),
    mat("packed snow", Move::Still, 0.0, 0.0, true),
    mat("ice", Move::Still, 2.22, 0.0, true),
    mat("water", Move::Liquid, 0.6, 0.0, true),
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
