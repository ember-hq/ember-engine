//! Gamepads (ADR-095): gilrs natively; on the web the page's Gamepad API,
//! which the host reads and gives with [`set_source`]. Every pad plugged
//! in drives the same buttons and sticks, as one player; a pad pulled out
//! lets go of what it held, so its buttons come up.
//!
//! A crate of its own since the wgpu host (ADR-139): a pad is read the
//! same way under every host, and this is the one crate that names
//! gilrs (`make gates`).

use ember_input::{GamepadButton, Input};
use glam::Vec2;
use std::sync::OnceLock;

/// One pad, as the platform reads it this frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pad {
    pub name: String,
    pub down: Vec<GamepadButton>,
    /// `y` down, like the screen.
    pub left: Vec2,
    pub right: Vec2,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

/// How a host reads the pads where this crate cannot: in a page.
#[derive(Debug, Clone, Copy)]
pub struct PadSource {
    /// The pads plugged in now.
    pub read: fn() -> Vec<Pad>,
    /// Rumble those that can: strength 0 to 1, milliseconds.
    pub rumble: fn(f32, u32),
}

static SOURCE: OnceLock<PadSource> = OnceLock::new();

/// Read the pads from `source` on the web, as the runner gives the page's
/// clock and console. The first call wins; later ones change nothing.
/// Until then no pad is plugged in. A desktop never asks it: gilrs does.
pub fn set_source(source: PadSource) {
    let _ = SOURCE.set(source);
}

/// The pads, frame after frame.
pub struct Gamepads {
    sys: sys::Pads,
    was_down: Vec<GamepadButton>,
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}

impl Gamepads {
    pub fn new() -> Self {
        Self {
            sys: sys::Pads::new(),
            was_down: Vec::new(),
        }
    }

    /// Rumble every pad that can, `strength` 0 to 1 for `ms`
    /// milliseconds (v0.5 E1, `input.rumble`). Nothing on a system or a
    /// pad without force feedback.
    pub fn rumble(&mut self, strength: f32, ms: u32) {
        let strength = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if strength <= 0.0 || ms == 0 {
            return;
        }
        self.sys.rumble(strength, ms.min(5000));
    }

    /// Fills `input`'s gamepad fields from the pads plugged in now.
    pub fn fill(&mut self, input: &mut Input) {
        let pads = self.sys.read();
        merge(&pads, &mut self.was_down, input);
    }
}

/// All `pads` into `input`, with the edges from what was down before.
pub fn merge(pads: &[Pad], was_down: &mut Vec<GamepadButton>, input: &mut Input) {
    let mut down: Vec<GamepadButton> = Vec::new();
    let furthest = |a: Vec2, b: Vec2| {
        if b.length_squared() > a.length_squared() {
            b
        } else {
            a
        }
    };
    let (mut left, mut right, mut lt, mut rt) = (Vec2::ZERO, Vec2::ZERO, 0.0f32, 0.0f32);
    for pad in pads {
        for b in &pad.down {
            if !down.contains(b) {
                down.push(*b);
            }
        }
        left = furthest(left, pad.left.clamp(Vec2::splat(-1.0), Vec2::ONE));
        right = furthest(right, pad.right.clamp(Vec2::splat(-1.0), Vec2::ONE));
        lt = lt.max(pad.left_trigger.clamp(0.0, 1.0));
        rt = rt.max(pad.right_trigger.clamp(0.0, 1.0));
    }
    for (pulled, button) in [
        (lt, GamepadButton::LeftTrigger),
        (rt, GamepadButton::RightTrigger),
    ] {
        if pulled > 0.5 && !down.contains(&button) {
            down.push(button);
        }
    }
    // In the editor's order, so a frame reads the same whatever the pad.
    down.sort_by_key(|b| GamepadButton::ALL.iter().position(|a| a == b));
    input.gamepad_pressed = down
        .iter()
        .filter(|b| !was_down.contains(b))
        .copied()
        .collect();
    input.gamepad_released = was_down
        .iter()
        .filter(|b| !down.contains(b))
        .copied()
        .collect();
    input.gamepad_down = down.clone();
    input.gamepad_left_stick = left;
    input.gamepad_right_stick = right;
    input.gamepad_left_trigger = lt;
    input.gamepad_right_trigger = rt;
    input.gamepads = pads.iter().map(|p| p.name.clone()).collect();
    *was_down = down;
}

/// The buttons a pad shows down this frame: those it holds, and those
/// that were pressed since the frame before and may be up again by now,
/// so a tap shorter than a frame is still a press.
#[cfg(any(not(target_arch = "wasm32"), test))]
fn with_taps(held: Vec<GamepadButton>, pressed: &[GamepadButton]) -> Vec<GamepadButton> {
    let mut down = held;
    for button in pressed {
        if !down.contains(button) {
            down.push(*button);
        }
    }
    down
}

/// The W3C "standard" layout's buttons, by index.
const STANDARD: [Option<GamepadButton>; 16] = {
    use GamepadButton as B;
    [
        Some(B::South),
        Some(B::East),
        Some(B::West),
        Some(B::North),
        Some(B::LeftBumper),
        Some(B::RightBumper),
        Some(B::LeftTrigger),
        Some(B::RightTrigger),
        Some(B::Select),
        Some(B::Start),
        Some(B::LeftThumb),
        Some(B::RightThumb),
        Some(B::DPadUp),
        Some(B::DPadDown),
        Some(B::DPadLeft),
        Some(B::DPadRight),
    ]
};

/// The buttons set in a standard-layout mask (bit `i` is button `i`): a
/// browser's pad, for a host's [`PadSource`].
pub fn standard_buttons(mask: u32) -> Vec<GamepadButton> {
    STANDARD
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .filter_map(|(_, b)| *b)
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
mod sys {
    use super::{Pad, with_taps};
    use ember_input::GamepadButton as B;
    use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder, Repeat, Replay, Ticks};
    use gilrs::{Axis, Button, EventType, Gilrs};
    use glam::Vec2;
    use std::time::{Duration, Instant};

    const BUTTONS: [(Button, B); 16] = [
        (Button::South, B::South),
        (Button::East, B::East),
        (Button::West, B::West),
        (Button::North, B::North),
        (Button::LeftTrigger, B::LeftBumper),
        (Button::RightTrigger, B::RightBumper),
        (Button::LeftTrigger2, B::LeftTrigger),
        (Button::RightTrigger2, B::RightTrigger),
        (Button::Select, B::Select),
        (Button::Start, B::Start),
        (Button::LeftThumb, B::LeftThumb),
        (Button::RightThumb, B::RightThumb),
        (Button::DPadUp, B::DPadUp),
        (Button::DPadDown, B::DPadDown),
        (Button::DPadLeft, B::DPadLeft),
        (Button::DPadRight, B::DPadRight),
    ];

    pub struct Pads {
        /// `None` when the system's gamepad service could not be opened:
        /// the game plays without pads.
        gilrs: Option<Gilrs>,
        /// Rumbles playing, kept until they end (dropping one stops it).
        effects: Vec<(Instant, gilrs::ff::Effect)>,
    }

    impl Pads {
        pub fn new() -> Self {
            let gilrs = match Gilrs::new() {
                Ok(g) => Some(g),
                Err(gilrs::Error::NotImplemented(g)) => Some(g),
                Err(e) => {
                    eprintln!("ember: no gamepads: {e}");
                    None
                }
            };
            Self {
                gilrs,
                effects: Vec::new(),
            }
        }

        /// Both motors of every pad with force feedback (Linux and
        /// Windows; gilrs has none on macOS).
        pub fn rumble(&mut self, strength: f32, ms: u32) {
            let Some(gilrs) = &mut self.gilrs else {
                return;
            };
            let ids: Vec<_> = gilrs
                .gamepads()
                .filter(|(_, pad)| pad.is_connected() && pad.is_ff_supported())
                .map(|(id, _)| id)
                .collect();
            if ids.is_empty() {
                return;
            }
            let magnitude = (strength * f32::from(u16::MAX)) as u16;
            let length = Ticks::from_ms(ms);
            let motor = |kind| BaseEffect {
                kind,
                scheduling: Replay {
                    play_for: length,
                    ..Default::default()
                },
                envelope: Default::default(),
            };
            let made = EffectBuilder::new()
                .add_effect(motor(BaseEffectType::Strong { magnitude }))
                .add_effect(motor(BaseEffectType::Weak { magnitude }))
                .gamepads(&ids)
                .repeat(Repeat::For(length))
                .finish(gilrs);
            if let Ok(effect) = made
                && effect.play().is_ok()
            {
                let until = Instant::now() + Duration::from_millis(u64::from(ms) + 100);
                self.effects.push((until, effect));
            }
        }

        pub fn read(&mut self) -> Vec<Pad> {
            let Some(gilrs) = &mut self.gilrs else {
                return Vec::new();
            };
            // The events keep gilrs's state of each pad current, and say
            // which buttons went down, those up again since too.
            let mut pressed = Vec::new();
            while let Some(event) = gilrs.next_event() {
                if let EventType::ButtonPressed(button, _) = event.event
                    && let Some((_, ours)) = BUTTONS.iter().find(|(b, _)| *b == button)
                {
                    pressed.push((event.id, *ours));
                }
            }
            let now = Instant::now();
            self.effects.retain(|(until, _)| *until > now);
            gilrs
                .gamepads()
                .filter(|(_, pad)| pad.is_connected())
                .map(|(id, pad)| {
                    let held = BUTTONS
                        .iter()
                        .filter(|(b, _)| pad.is_pressed(*b))
                        .map(|(_, e)| *e)
                        .collect();
                    let its = pressed.iter().filter(|(of, _)| *of == id);
                    let taps: Vec<B> = its.map(|(_, b)| *b).collect();
                    let trigger = |b| pad.button_data(b).map_or(0.0, |d| d.value());
                    Pad {
                        name: pad.name().to_string(),
                        down: with_taps(held, &taps),
                        // gilrs's `y` goes up; the screen's goes down.
                        left: Vec2::new(pad.value(Axis::LeftStickX), -pad.value(Axis::LeftStickY)),
                        right: Vec2::new(
                            pad.value(Axis::RightStickX),
                            -pad.value(Axis::RightStickY),
                        ),
                        left_trigger: trigger(Button::LeftTrigger2),
                        right_trigger: trigger(Button::RightTrigger2),
                    }
                })
                .collect()
        }
    }
}

/// Built for the tests too, which play a page on the desktop.
#[cfg(any(target_arch = "wasm32", test))]
mod hosted {
    use super::{Pad, SOURCE};

    pub struct Pads;

    impl Pads {
        pub fn new() -> Self {
            Self
        }

        pub fn rumble(&mut self, strength: f32, ms: u32) {
            if let Some(source) = SOURCE.get() {
                (source.rumble)(strength, ms);
            }
        }

        pub fn read(&mut self) -> Vec<Pad> {
            SOURCE.get().map_or_else(Vec::new, |s| (s.read)())
        }
    }
}

#[cfg(target_arch = "wasm32")]
use hosted as sys;

#[cfg(test)]
mod tests {
    use super::*;
    use GamepadButton as B;

    fn pad(down: &[B], left: Vec2) -> Pad {
        Pad {
            name: "Pad".into(),
            down: down.to_vec(),
            left,
            ..Default::default()
        }
    }

    #[test]
    fn two_pads_are_one_player_and_edges_come_from_the_last_frame() {
        let mut was = Vec::new();
        let mut input = Input::default();
        let pads = [
            pad(&[B::South], Vec2::new(0.2, 0.0)),
            pad(&[B::East, B::South], Vec2::new(-0.9, 0.1)),
        ];
        merge(&pads, &mut was, &mut input);
        assert_eq!(input.gamepad_pressed, [B::South, B::East]);
        assert_eq!(input.gamepad_left_stick, Vec2::new(-0.9, 0.1));
        assert_eq!(input.gamepads.len(), 2);
        merge(&pads[..1], &mut was, &mut input);
        assert!(input.gamepad_pressed.is_empty());
        assert_eq!(input.gamepad_down, [B::South]);
        assert_eq!(input.gamepad_released, [B::East]);
    }

    #[test]
    fn a_button_tapped_within_a_frame_is_pressed_then_released() {
        let mut was = Vec::new();
        let mut input = Input::default();
        // Down and up again before the frame read it: not held.
        let down = with_taps(vec![B::East], &[B::South, B::East, B::South]);
        assert_eq!(down, [B::East, B::South]);
        merge(&[pad(&down, Vec2::ZERO)], &mut was, &mut input);
        assert_eq!(input.gamepad_pressed, [B::South, B::East]);
        let down = with_taps(vec![B::East], &[]);
        merge(&[pad(&down, Vec2::ZERO)], &mut was, &mut input);
        assert!(input.gamepad_pressed.is_empty());
        assert_eq!(input.gamepad_released, [B::South]);
    }

    #[test]
    fn a_pad_pulled_out_lets_go_of_everything() {
        let mut was = Vec::new();
        let mut input = Input::default();
        merge(
            &[pad(&[B::Start, B::DPadLeft], Vec2::X)],
            &mut was,
            &mut input,
        );
        merge(&[], &mut was, &mut input);
        assert_eq!(input.gamepad_released, [B::DPadLeft, B::Start]);
        assert!(input.gamepad_down.is_empty() && input.gamepads.is_empty());
        assert_eq!(input.gamepad_left_stick, Vec2::ZERO);
    }

    #[test]
    fn a_trigger_pulled_past_half_is_also_its_button() {
        let mut was = Vec::new();
        let mut input = Input::default();
        let p = Pad {
            right_trigger: 0.7,
            left_trigger: 0.3,
            ..Default::default()
        };
        merge(&[p], &mut was, &mut input);
        assert_eq!(input.gamepad_down, [B::RightTrigger]);
        assert_eq!(input.gamepad_left_trigger, 0.3);
    }

    #[test]
    fn the_standard_web_layout_maps_by_index() {
        assert_eq!(standard_buttons(0b1), [B::South]);
        assert_eq!(standard_buttons(1 << 9 | 1 << 14), [B::Start, B::DPadLeft]);
        // Button 16 (the logo button) is not a game's.
        assert!(standard_buttons(1 << 16).is_empty());
    }

    // One test: the source is the program's, set once.
    #[test]
    fn a_page_has_no_pads_until_its_host_gives_them() {
        use std::sync::Mutex;
        static RUMBLED: Mutex<Vec<(f32, u32)>> = Mutex::new(Vec::new());

        let mut pads = hosted::Pads::new();
        assert!(pads.read().is_empty());
        pads.rumble(1.0, 100);

        set_source(PadSource {
            read: || vec![pad(&[B::South], Vec2::X)],
            rumble: |strength, ms| RUMBLED.lock().unwrap().push((strength, ms)),
        });
        assert_eq!(pads.read(), [pad(&[B::South], Vec2::X)]);
        pads.rumble(0.5, 120);
        assert_eq!(*RUMBLED.lock().unwrap(), [(0.5, 120)]);
    }
}
