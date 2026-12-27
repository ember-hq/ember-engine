//! `Transform2D`: a node's place relative to its parent (ADR-064).

use glam::{Affine2, Vec2};

/// Position, rotation (radians) and per-axis scale. Applied as scale,
/// then rotate, then translate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform2D {
    pub position: Vec2,
    pub rotation: f32,
    pub scale: Vec2,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform2D {
    /// Position `(0, 0)`, rotation `0`, scale `(1, 1)`.
    pub const IDENTITY: Self = Self {
        position: Vec2::ZERO,
        rotation: 0.0,
        scale: Vec2::ONE,
    };

    /// A transform that only moves.
    pub const fn at(position: Vec2) -> Self {
        Self {
            position,
            rotation: 0.0,
            scale: Vec2::ONE,
        }
    }

    pub const fn with_rotation(self, rotation: f32) -> Self {
        Self { rotation, ..self }
    }

    pub const fn with_scale(self, scale: Vec2) -> Self {
        Self { scale, ..self }
    }

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// The affine map from this node's space to its parent's.
    pub fn to_affine(&self) -> Affine2 {
        if self.rotation == 0.0 {
            // Most nodes are not turned: no sine or cosine for them.
            // The same bits as the general case gives with a sine of 0
            // and a cosine of 1 (the signs of its zeros included).
            return Affine2::from_cols(
                Vec2::new(self.scale.x, 0.0 * self.scale.x),
                Vec2::new(-0.0 * self.scale.y, self.scale.y),
                self.position,
            );
        }
        Affine2::from_scale_angle_translation(self.scale, self.rotation, self.position)
    }

    /// A local point in the parent's space.
    pub fn apply(&self, local: Vec2) -> Vec2 {
        self.to_affine().transform_point2(local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-4
    }

    /// An unturned transform skips the sine and cosine and gives the
    /// very bits the general formula does, zeros' signs included (a
    /// mirrored body's angle is read from them).
    #[test]
    fn test_no_rotation_gives_the_same_bits_as_the_general_formula() {
        for scale in [
            Vec2::ONE,
            Vec2::new(2.0, 0.5),
            Vec2::new(-1.0, 1.0),
            Vec2::new(1.0, -3.0),
            Vec2::new(-0.25, -4.0),
        ] {
            let t = Transform2D::at(Vec2::new(12.5, -7.0)).with_scale(scale);
            let general = Affine2::from_scale_angle_translation(t.scale, 0.0, t.position);
            let bits = |m: Affine2| m.to_cols_array().map(f32::to_bits);
            assert_eq!(bits(t.to_affine()), bits(general), "scale {scale}");
        }
    }

    /// The same turn on every system: glam is built with `libm`, so a
    /// rotation's sine and cosine do not come from the system's C
    /// library (macOS and Linux differ in the last bit of some). The
    /// bits below are checked on each system CI runs on.
    #[test]
    fn test_a_turn_is_the_same_bits_on_every_system() {
        let got: Vec<[u32; 4]> = TURNS
            .iter()
            .map(|&(angle, _)| {
                let m = Transform2D::IDENTITY.with_rotation(angle).to_affine();
                m.matrix2.to_cols_array().map(f32::to_bits)
            })
            .collect();
        let want: Vec<[u32; 4]> = TURNS.iter().map(|&(_, bits)| bits).collect();
        assert_eq!(got, want, "got {got:#x?}");
    }

    /// An angle, and its matrix's bits: cosine, sine, minus sine, cosine.
    const TURNS: &[(f32, [u32; 4])] = &[
        (0.05236, [0x3f7fa62f, 0x3d565e5b, 0xbd565e5b, 0x3f7fa62f]),
        (-0.182, [0x3f7bc596, 0xbe395740, 0x3e395740, 0x3f7bc596]),
        (2.5, [0xbf4d17bf, 0x3f193578, 0xbf193578, 0xbf4d17bf]),
        (-3.0, [0xbf7d7026, 0xbe1081c3, 0x3e1081c3, 0xbf7d7026]),
        (0.001, [0x3f7ffff8, 0x3a83126e, 0xba83126e, 0x3f7ffff8]),
        (100.25, [0x3f75f639, 0xbe8df805, 0x3e8df805, 0x3f75f639]),
    ];

    /// And the way back: the angle of a direction. The system's own
    /// arctangent gives `0x3d56775c` for this one on macOS.
    #[test]
    fn test_an_angle_is_the_same_bits_on_every_system() {
        let v = Vec2::new(0.9986295, 0.052336);
        assert_eq!(v.to_angle().to_bits(), 0x3d56775b);
    }

    #[test]
    fn test_identity_maps_points_to_themselves() {
        let p = Vec2::new(3.0, -7.0);
        assert!(Transform2D::IDENTITY.is_identity());
        assert_eq!(Transform2D::default().apply(p), p);
    }

    #[test]
    fn test_scale_then_rotate_then_translate() {
        let t = Transform2D::at(Vec2::new(10.0, 20.0))
            .with_rotation(std::f32::consts::FRAC_PI_2)
            .with_scale(Vec2::new(2.0, 1.0));
        // (1, 0) → scale (2, 0) → rotate 90° (0, 2) → translate (10, 22).
        assert!(close(t.apply(Vec2::X), Vec2::new(10.0, 22.0)));
        assert!(!t.is_identity());
    }

    #[test]
    fn test_parent_times_child_composes() {
        let parent = Transform2D::at(Vec2::new(100.0, 0.0)).with_scale(Vec2::splat(2.0));
        let child = Transform2D::at(Vec2::new(5.0, 5.0));
        let global = parent.to_affine() * child.to_affine();
        assert!(close(
            global.transform_point2(Vec2::ZERO),
            Vec2::new(110.0, 10.0)
        ));
    }
}
