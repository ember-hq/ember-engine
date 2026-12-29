//! A volume that moves to another one on a straight line.

/// From `from` at time `start` to `to` at time `end`, in the seconds of
/// the page's sound clock. Before, it is `from`; after, `to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    pub from: f32,
    pub to: f32,
    pub start: f64,
    pub end: f64,
}

impl Ramp {
    /// A volume that does not move.
    pub fn held(volume: f32) -> Self {
        Self {
            from: volume,
            to: volume,
            start: 0.0,
            end: 0.0,
        }
    }

    /// The volume at `time`.
    pub fn at(&self, time: f64) -> f32 {
        if time >= self.end {
            self.to
        } else if time <= self.start {
            self.from
        } else {
            let part = (time - self.start) / (self.end - self.start);
            self.from + (self.to - self.from) * part as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_is_a_line_with_a_flat_end_on_both_sides() {
        let ramp = Ramp {
            from: 1.0,
            to: 0.5,
            start: 2.0,
            end: 4.0,
        };
        let at: Vec<f32> = [0.0, 2.0, 3.0, 4.0, 9.0].map(|t| ramp.at(t)).into();
        assert_eq!(at, [1.0, 1.0, 0.75, 0.5, 0.5]);
    }

    #[test]
    fn a_held_volume_is_the_same_at_any_time() {
        for time in [0.0, 1.0, 1e9] {
            assert_eq!(Ramp::held(0.3).at(time), 0.3);
        }
    }
}
