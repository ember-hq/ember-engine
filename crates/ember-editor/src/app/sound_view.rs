//! The Sound tab of the bottom dock (ADR-157): a mixer. A strip a group
//! on the left, what the selected one does to its sound on the right.
//!
//! ```text
//!  [Output] … [Sound]                     Mute the editor  Undo  Redo │ ×
//!  music   effects  voice   +     │ music  hearth           ▶ Hear it
//!   │ ▯     ■ ▯     │ ▯   Group  │ Low-pass      (●) │ Ducking   ( )
//!   ■ ▮     │ ▮     ■ ▯          │ Cut  ───●── 2.4 k │
//!   │ ▮     │ ▮     │ ▯          │ Echo          (●) │ High-pass ( )
//!  −3.2 dB 0.0 dB  −1.5 dB       │ Time ─●─── 0.24 s │ Cut  ●─── off
//!   M S     M S     M S
//! ```
//!
//! In a dock too short for upright faders the strips lie down: a volume
//! over its level, M and S under them.

use super::atlas::editor_control;
use super::atoms::{
    self, SWITCH, paint_letter, paint_meter, paint_slider, paint_switch, text_sized,
};
use super::molecules::{cut, fader_along, fader_y, paint_fader};
use super::shell_view::{StripTabs, dock_frame, head_button, head_icons};
use super::style::{Tone, space};
use super::{BottomTab, EditorCommand, EditorLayout, node_mut, pin_panel, set_visible, style};
use crate::icons::{Icon, IconSheet};
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Mutex;

/// A number of a group that a bar sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Knob {
    Volume,
    EchoTime,
    EchoFeedback,
    EchoMix,
    LowPass,
    HighPass,
    DuckTo,
    DuckRelease,
}

impl Knob {
    /// Its ends, and whether the bar goes by ratios (pitches).
    fn range(self) -> (f32, f32, bool) {
        match self {
            Self::Volume | Self::EchoMix | Self::DuckTo => (0.0, 1.0, false),
            Self::EchoTime => (0.02, 1.0, false),
            Self::EchoFeedback => (0.0, 0.9, false),
            Self::LowPass => (100.0, 20_000.0, true),
            Self::HighPass => (20.0, 5_000.0, true),
            Self::DuckRelease => (0.05, 3.0, false),
        }
    }

    /// The value `along` (0 to 1) of the bar.
    pub fn at(self, along: f32) -> f32 {
        let (low, high, ratio) = self.range();
        let a = along.clamp(0.0, 1.0);
        if ratio {
            (low * (high / low).powf(a)).round()
        } else {
            ((low + (high - low) * a) * 100.0).round() / 100.0
        }
    }

    /// Where `value` is along the bar.
    pub fn along(self, value: f32) -> f32 {
        let (low, high, ratio) = self.range();
        let a = if ratio {
            (value.max(low) / low).ln() / (high / low).ln()
        } else {
            (value - low) / (high - low)
        };
        a.clamp(0.0, 1.0)
    }

    fn text(self, value: f32) -> String {
        match self {
            Self::Volume | Self::DuckTo => decibels(value),
            Self::LowPass | Self::HighPass if value >= 1_000.0 => {
                format!("{} k", (value / 100.0).round() / 10.0)
            }
            Self::LowPass | Self::HighPass => format!("{value} Hz"),
            Self::EchoTime | Self::DuckRelease => format!("{value:.2} s"),
            Self::EchoFeedback | Self::EchoMix => format!("{} %", (value * 100.0).round()),
        }
    }
}

/// A volume (1 as recorded) in decibels, as a mixer says it.
pub fn decibels(volume: f32) -> String {
    if volume <= 0.0 {
        return "−∞ dB".into();
    }
    let db = (200.0 * volume.log10()).round() / 10.0;
    let sign = if db < 0.0 { "−" } else { "" };
    format!("{sign}{:.1} dB", db.abs())
}

/// An effect a group has or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectKind {
    Echo,
    LowPass,
    HighPass,
}

/// What the Sound tab is asked to do.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SoundCommand {
    Select(String),
    Mute(String),
    Solo(String),
    Set(String, Knob, f32),
    /// Put an effect on the group, or take it off.
    Toggle(String, EffectKind),
    /// The group it ducks under: the one before (-1) or after (1).
    DuckUnder(String, i32),
    /// It ducks under nothing.
    StopDucking(String),
    /// Play one of the group's sounds, here.
    Audition(String),
    /// With no name, the tab asks for one.
    NewGroup(String),
    /// Silence the whole of Play, or let it be heard.
    Quiet,
    Undo,
    Redo,
}

/// One group's strip.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strip {
    pub name: String,
    /// How deep in other groups it is.
    pub depth: usize,
    pub volume: f32,
    pub muted: bool,
    pub solo: bool,
    /// The loudest of what sounds in it now, and their names.
    pub level: f32,
    pub sounding: String,
    /// It has a sound to try.
    pub tries: bool,
}

/// Everything about the selected group.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Detail {
    pub name: String,
    pub volume: f32,
    /// Time, feedback and mix.
    pub echo: Option<[f32; 3]>,
    pub low_pass: Option<f32>,
    pub high_pass: Option<f32>,
    /// The group it ducks under, how far and how long back.
    pub duck: Option<(String, f32, f32)>,
}

/// What the panel shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SoundShow {
    pub strips: Vec<Strip>,
    pub detail: Detail,
    /// Play is quiet.
    pub quiet: bool,
    pub note: String,
}

/// The strips asked for something.
#[derive(Debug, Clone, PartialEq)]
pub struct StripsAsked {
    pub view: NodeId,
    pub command: SoundCommand,
}

/// An upright strip, and one lying down in a short dock.
const STRIP_W: f32 = 72.0;
const LYING_W: f32 = 112.0;
const STRIP_GAP: f32 = 6.0;
/// The dashed strip that adds a group.
const ADD_W: f32 = 44.0;
/// Under this height a fader has no run left.
const UPRIGHT_H: f32 = 136.0;
const LETTER: Vec2 = Vec2::new(22.0, 20.0);
/// The detail keeps this much beside many strips.
const DETAIL_W: f32 = 300.0;
/// Under this width one strip shows at a time.
const NARROW: f32 = 340.0;
const HEAD_H: f32 = 26.0;
const HEAR_W: f32 = 78.0;
/// A card: its padding, its rows, the room for a row's name and number.
const CARD_X: f32 = 10.0;
const CARD_Y: f32 = 8.0;
const CARD_ROW: f32 = 24.0;
const LABEL_W: f32 = 62.0;
const VALUE_W: f32 = 58.0;
/// Narrower cards show no numbers.
const NUMBERS: f32 = 176.0;
/// From these widths the cards are two, then four, side by side.
const TWO_CARDS: f32 = 350.0;
const FOUR_CARDS: f32 = 800.0;

/// What is at a point of the control.
#[derive(Debug, Clone, PartialEq)]
enum Spot {
    Name(usize),
    Mute(usize),
    Solo(usize),
    Volume(usize),
    Hear,
    Add,
    Knob(Knob),
    Toggle(EffectKind),
    Ducking,
    Under(i32),
}

#[derive(Debug, Default)]
struct Held {
    /// The bar being dragged, its group, and where it is.
    drag: Option<(Spot, String, f32)>,
    /// From the pointer to the handle it took, along the bar, and where
    /// the handle was: a press alone moves nothing.
    grab: Option<(f32, f32)>,
    /// How far the strips went left, and the detail up.
    scroll: f32,
    down: f32,
}

/// One effect of the detail.
#[derive(Debug, Clone, PartialEq)]
struct Card {
    title: &'static str,
    on: bool,
    /// What its switch does.
    switch: Spot,
    rows: Vec<(&'static str, Row)>,
}

#[derive(Debug)]
pub struct Strips {
    name: String,
    base: ControlBase,
    pub show: SoundShow,
    held: Mutex<Held>,
}

impl Clone for Strips {
    fn clone(&self) -> Self {
        let held = self.held();
        Self {
            name: self.name.clone(),
            base: self.base.clone(),
            show: self.show.clone(),
            held: Mutex::new(Held {
                drag: held.drag.clone(),
                grab: held.grab,
                scroll: held.scroll,
                down: held.down,
            }),
        }
    }
}

impl Strips {
    fn new() -> Self {
        Self {
            name: "Strips".into(),
            base: ControlBase::new(),
            show: SoundShow::default(),
            held: Mutex::new(Held::default()),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn upright(&self) -> bool {
        self.rect().h >= UPRIGHT_H
    }

    fn strip_w(&self) -> f32 {
        if self.upright() { STRIP_W } else { LYING_W }
    }

    /// The width of every strip and the one that adds a group.
    fn strips_w(&self) -> f32 {
        self.show.strips.len() as f32 * (self.strip_w() + STRIP_GAP) + ADD_W
    }

    /// The strips' share: all they ask for, if the detail keeps its own.
    fn left_w(&self) -> f32 {
        let w = self.rect().w;
        // In a very narrow dock, one strip.
        let least = if w < NARROW {
            self.strip_w() + STRIP_GAP
        } else {
            w * 0.45
        };
        (self.strips_w() + STRIP_GAP).min((w - DETAIL_W).max(least))
    }

    /// How far the strips can go left.
    fn across(&self) -> f32 {
        (self.strips_w() + STRIP_GAP - self.left_w()).max(0.0)
    }

    /// Strip `i`, or the one that adds a group after the last.
    fn strip_box(&self, i: usize) -> Rect {
        let r = self.rect();
        let scroll = self.held().scroll.min(self.across());
        let x = r.x + i as f32 * (self.strip_w() + STRIP_GAP) - scroll;
        let w = if i < self.show.strips.len() {
            self.strip_w()
        } else {
            ADD_W
        };
        Rect::new(x, r.y, w, r.h)
    }

    /// The parts of strip `i`: name, M, S, volume.
    fn strip_parts(&self, i: usize) -> [Rect; 4] {
        let b = self.strip_box(i);
        if !self.upright() {
            let (x, w) = (b.x + 8.0, b.w - 16.0);
            let letter = |n: f32| Rect::new(x + n * 24.0, b.y + 41.0, 20.0, 18.0);
            return [
                Rect::new(x, b.y + 2.0, w, 16.0),
                letter(0.0),
                letter(1.0),
                Rect::new(x, b.y + 19.0, w, 16.0),
            ];
        }
        let middle = b.x + b.w / 2.0;
        let foot = b.y + b.h - 8.0 - LETTER.y;
        let letter = |x: f32| Rect::new(x, foot, LETTER.x, LETTER.y);
        let top = b.y + 34.0;
        [
            Rect::new(b.x + 4.0, b.y + 8.0, b.w - 8.0, 18.0),
            letter(middle - LETTER.x - 2.0),
            letter(middle + 2.0),
            Rect::new(middle - 17.0, top, 20.0, foot - 24.0 - top),
        ]
    }

    /// Where strip `i`'s level is, and the middle left of its decibels
    /// (upright: their centre).
    fn strip_level(&self, i: usize) -> (Rect, Vec2) {
        let b = self.strip_box(i);
        let [_, _, solo, bar] = self.strip_parts(i);
        if self.upright() {
            let level = Rect::new(bar.x + 29.0, bar.y, atoms::METER_W, bar.h);
            (level, Vec2::new(b.x + b.w / 2.0, solo.y - 13.0))
        } else {
            let level = Rect::new(bar.x, bar.y + bar.h + 1.0, bar.w, 3.0);
            (level, Vec2::new(solo.x + solo.w, solo.y + solo.h / 2.0))
        }
    }

    /// The detail's room, before it scrolls.
    fn detail_box(&self) -> Rect {
        let r = self.rect();
        let x = r.x + self.left_w() + space::MD;
        Rect::new(x, r.y, (r.x + r.w - x).max(0.0), r.h)
    }

    /// The selected strip.
    fn selected(&self) -> Option<usize> {
        let name = &self.show.detail.name;
        self.show.strips.iter().position(|s| s.name == *name)
    }

    /// The button that plays one of the group's sounds, if it has any.
    fn hear_box(&self) -> Option<Rect> {
        let tries = self.selected().is_some_and(|i| self.show.strips[i].tries);
        let d = self.detail_box();
        let y = d.y - self.held().down.min(self.overflow());
        tries.then(|| Rect::new(d.x + d.w - HEAR_W, y, HEAR_W, HEAD_H - 2.0))
    }

    fn cards(&self) -> Vec<Card> {
        let d = &self.show.detail;
        if d.name.is_empty() {
            return Vec::new();
        }
        let filter = |title, kind, knob, held: Option<f32>| Card {
            title,
            on: held.is_some(),
            switch: Spot::Toggle(kind),
            rows: vec![("Cut", held.map_or(Row::Off, |v| Row::Knob(knob, v)))],
        };
        let duck = d.duck.as_ref().map(|(under, to, release)| {
            vec![
                ("Under", Row::Under(under.clone())),
                ("Down to", Row::Knob(Knob::DuckTo, *to)),
                ("Back in", Row::Knob(Knob::DuckRelease, *release)),
            ]
        });
        let echo = d.echo.map(|[time, feedback, mix]| {
            vec![
                ("Time", Row::Knob(Knob::EchoTime, time)),
                ("Feedback", Row::Knob(Knob::EchoFeedback, feedback)),
                ("Mix", Row::Knob(Knob::EchoMix, mix)),
            ]
        });
        vec![
            filter("Low-pass", EffectKind::LowPass, Knob::LowPass, d.low_pass),
            Card {
                title: "Ducking",
                on: duck.is_some(),
                switch: Spot::Ducking,
                rows: duck.unwrap_or_default(),
            },
            Card {
                title: "Echo",
                on: echo.is_some(),
                switch: Spot::Toggle(EffectKind::Echo),
                rows: echo.unwrap_or_default(),
            },
            filter(
                "High-pass",
                EffectKind::HighPass,
                Knob::HighPass,
                d.high_pass,
            ),
        ]
    }

    /// The cards where they are, `up` from their place, and the height
    /// of the whole detail.
    fn laid(&self, up: f32) -> (Vec<(Card, Rect)>, f32) {
        let d = self.detail_box();
        let columns = match d.w {
            w if w >= FOUR_CARDS => 4,
            w if w >= TWO_CARDS => 2,
            _ => 1,
        };
        let w = (d.w - space::SM * (columns - 1) as f32) / columns as f32;
        let mut y = HEAD_H + space::SM;
        let mut laid = Vec::new();
        for line in self.cards().chunks(columns) {
            let rows = line.iter().map(|c| c.rows.len()).max().unwrap_or(0);
            let h = 2.0 * CARD_Y + 20.0 + CARD_ROW * rows as f32;
            for (i, card) in line.iter().enumerate() {
                let x = d.x + i as f32 * (w + space::SM);
                laid.push((card.clone(), Rect::new(x, d.y + y - up, w, h)));
            }
            y += h + space::SM;
        }
        (laid, y - space::SM)
    }

    /// How far down the detail goes past the panel.
    fn overflow(&self) -> f32 {
        (self.laid(0.0).1 - self.rect().h).max(0.0)
    }

    fn placed(&self) -> Vec<(Card, Rect)> {
        let down = self.held().down;
        self.laid(down.min(self.overflow())).0
    }

    fn switch_box(card: Rect) -> Rect {
        let x = card.x + card.w - CARD_X - SWITCH.x;
        Rect::new(x, card.y + CARD_Y + 1.0, SWITCH.x, SWITCH.y)
    }

    /// What row `i` of a card in `card` holds: its bar.
    fn value_box(card: Rect, i: usize) -> Rect {
        let y = card.y + CARD_Y + 22.0 + CARD_ROW * i as f32;
        let number = if card.w < NUMBERS { 0.0 } else { VALUE_W };
        let w = card.w - 2.0 * CARD_X - LABEL_W - number;
        Rect::new(card.x + CARD_X + LABEL_W, y, w.max(30.0), CARD_ROW - 2.0)
    }

    /// The screen point of the middle of strip `i`'s name, M, S or
    /// volume, or (4) of the button that plays a sound of it, which the
    /// selected strip alone has: the name, for another (tests click it).
    pub fn strip_point(&self, i: usize, part: usize) -> Vec2 {
        let parts = self.strip_parts(i);
        let hear = self.hear_box().filter(|_| self.selected() == Some(i));
        let r = match parts.get(part) {
            Some(r) => *r,
            None => hear.unwrap_or(parts[0]),
        };
        Vec2::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    /// The screen point `along` what the detail calls `label`: a bar, or
    /// the switch of an effect that is off. "Volume" is the fader of the
    /// selected strip.
    pub fn detail_point(&self, label: &str, along: f32) -> Option<Vec2> {
        let along = along.clamp(0.01, 0.99);
        if label == "Volume" {
            let bar = self.strip_parts(self.selected()?)[3];
            return Some(if self.upright() {
                Vec2::new(bar.x + bar.w / 2.0, fader_y(bar, along))
            } else {
                Vec2::new(atoms::slider_x(bar, along), bar.y + bar.h / 2.0)
            });
        }
        // By its card, or by its row's own name.
        let (title, row) = match label {
            "Ducks under" => ("Ducking", Some("Under")),
            "Low-pass" | "High-pass" => (label, Some("Cut")),
            "Echo" => (label, None),
            _ => ("", Some(label)),
        };
        self.placed().into_iter().find_map(|(card, r)| {
            let named = card.title == title;
            if !title.is_empty() && !named {
                return None;
            }
            let at = row.filter(|_| card.on).and_then(|row| {
                let same = |name: &str| name.eq_ignore_ascii_case(row);
                card.rows.iter().position(|(name, _)| same(name))
            });
            let b = match at {
                Some(i) => Self::value_box(r, i),
                None if named => {
                    let s = Self::switch_box(r);
                    return Some(Vec2::new(s.x + s.w / 2.0, s.y + s.h / 2.0));
                }
                None => return None,
            };
            Some(Vec2::new(atoms::slider_x(b, along), b.y + b.h / 2.0))
        })
    }

    fn spot(&self, pos: Vec2) -> Option<Spot> {
        if pos.x < self.rect().x + self.left_w() {
            let count = self.show.strips.len();
            if self.strip_box(count).contains(pos) {
                return Some(Spot::Add);
            }
            return (0..count)
                .find(|&i| self.strip_box(i).contains(pos))
                .map(|i| {
                    let part = self.strip_parts(i).iter().position(|r| r.contains(pos));
                    match part {
                        Some(1) => Spot::Mute(i),
                        Some(2) => Spot::Solo(i),
                        Some(3) => Spot::Volume(i),
                        _ => Spot::Name(i),
                    }
                });
        }
        if self.hear_box().is_some_and(|r| r.contains(pos)) {
            return Some(Spot::Hear);
        }
        let (card, r) = self.placed().into_iter().find(|(_, r)| r.contains(pos))?;
        // Its title too: easier to hit than the switch alone.
        let switch = Self::switch_box(r);
        if pos.y <= switch.y + switch.h {
            return Some(card.switch);
        }
        card.rows.into_iter().enumerate().find_map(|(i, (_, row))| {
            let value = Self::value_box(r, i);
            value.contains(pos).then_some(())?;
            match row {
                Row::Knob(k, _) => Some(Spot::Knob(k)),
                Row::Under(_) if pos.x < value.x + value.w / 2.0 => Some(Spot::Under(-1)),
                Row::Under(_) => Some(Spot::Under(1)),
                Row::Off => None,
            }
        })
    }

    /// Where `pos` is along the bar of `spot`, and where its handle is.
    fn along(&self, spot: &Spot, pos: Vec2) -> Option<(f32, f32)> {
        match spot {
            Spot::Volume(i) => {
                let bar = self.strip_parts(*i)[3];
                let at = if self.upright() {
                    fader_along(bar, pos.y)
                } else {
                    atoms::slider_along(bar, pos.x)
                };
                Some((at, self.show.strips.get(*i)?.volume))
            }
            Spot::Knob(k) => self.placed().into_iter().find_map(|(card, r)| {
                card.rows.iter().enumerate().find_map(|(i, (_, row))| {
                    let Row::Knob(knob, held) = row else {
                        return None;
                    };
                    (knob == k).then(|| {
                        let bar = Self::value_box(r, i);
                        (atoms::slider_along(bar, pos.x), k.along(*held))
                    })
                })
            }),
            _ => None,
        }
    }

    /// How much of its bar half a handle covers.
    fn reach(&self, spot: &Spot) -> f32 {
        let run = match spot {
            Spot::Volume(i) if self.upright() => self.strip_parts(*i)[3].h,
            Spot::Volume(i) => self.strip_parts(*i)[3].w,
            _ => 100.0,
        };
        7.0 / (run - 12.0).max(1.0)
    }

    fn ask(&mut self, command: SoundCommand) {
        self.base.emit(move |view| StripsAsked { view, command });
    }

    fn paint_strip(&self, ui: &mut UiDrawContext, i: usize, drag: Option<f32>) {
        let p = style::palette();
        let small = ui.theme().font_size_small;
        let size = ui.theme().font_size - 1.0;
        let strip = &self.show.strips[i];
        let on = strip.name == self.show.detail.name;
        let b = self.strip_box(i);
        ui.draw_background_rounded(b, 8.0, if on { p.selection } else { p.scene_view });
        let [name, mute, solo, bar] = self.strip_parts(i);
        // A group in another has a mark before its name, one a level.
        let text = format!("{}{}", "› ".repeat(strip.depth), strip.name);
        let text = cut(ui, FontRole::Strong, &text, size, name.w);
        let font = ui.theme().font(FontRole::Strong);
        let w = ui.render().measure_line(font, &text, size).width;
        let inset = if self.upright() {
            (name.w - w) / 2.0
        } else {
            0.0
        };
        let at = Vec2::new(name.x + inset, name.y + name.h / 2.0);
        text_sized(ui, FontRole::Strong, &text, at, size, p.text_strong);
        paint_letter(ui, mute, "M", strip.muted, Tone::Plain);
        paint_letter(ui, solo, "S", strip.solo, Tone::Accent);
        let volume = drag.unwrap_or(strip.volume);
        let (level, said) = self.strip_level(i);
        if self.upright() {
            paint_fader(ui, bar, volume, strip.muted);
        } else {
            paint_slider(ui, bar, volume, strip.muted);
        }
        paint_meter(ui, level, strip.level);
        let text = decibels(volume);
        let font = ui.theme().font(FontRole::Mono);
        let w = ui.render().measure_line(font, &text, small).width;
        let x = if self.upright() {
            said.x - w / 2.0
        } else {
            b.x + b.w - 8.0 - w
        };
        // Lying down, the unit goes first when both do not fit.
        let text = if x < said.x && !self.upright() {
            text.trim_end_matches(" dB").to_string()
        } else {
            text
        };
        let x = x.max(if self.upright() { b.x } else { said.x + 4.0 });
        text_sized(
            ui,
            FontRole::Mono,
            &text,
            Vec2::new(x, said.y),
            small,
            p.text_strong,
        );
    }

    /// The dashed box that adds a group.
    fn paint_add(&self, ui: &mut UiDrawContext) {
        let p = style::palette();
        let b = self.strip_box(self.show.strips.len());
        let (x, y, x1, y1) = (b.x + 0.5, b.y + 0.5, b.x + b.w - 0.5, b.y + b.h - 0.5);
        for (from, to) in [
            (Vec2::new(x, y), Vec2::new(x1, y)),
            (Vec2::new(x1, y), Vec2::new(x1, y1)),
            (Vec2::new(x1, y1), Vec2::new(x, y1)),
            (Vec2::new(x, y1), Vec2::new(x, y)),
        ] {
            let long = (to - from).length();
            let way = (to - from) / long.max(1.0);
            let mut at = 3.0;
            while at < long - 3.0 {
                let end = (at + 4.0).min(long - 3.0);
                ui.draw_stroke(&[from + way * at, from + way * end], 1.0, p.raised_border);
                at += 7.0;
            }
        }
        let c = Vec2::new(b.x + b.w / 2.0, b.y + b.h / 2.0 - 8.0);
        for d in [Vec2::new(5.0, 0.0), Vec2::new(0.0, 5.0)] {
            ui.draw_stroke(&[c - d, c + d], 1.5, p.text_muted);
        }
        let small = ui.theme().font_size_small;
        let font = ui.theme().font(FontRole::Body);
        let w = ui.render().measure_line(font, "Group", small).width;
        let at = Vec2::new(c.x - w / 2.0, c.y + 17.0);
        text_sized(ui, FontRole::Body, "Group", at, small, p.text_muted);
    }

    fn paint_head(&self, ui: &mut UiDrawContext) {
        let Some(i) = self.selected() else { return };
        let p = style::palette();
        let strip = &self.show.strips[i];
        let d = self.detail_box();
        let mid = d.y - self.held().down.min(self.overflow()) + HEAD_H / 2.0 - 1.0;
        let size = ui.theme().font_size;
        let hear = self.hear_box();
        let end = hear.map_or(d.x + d.w, |h| h.x - space::SM);
        let title = ui.theme().font_size_large;
        let name = cut(ui, FontRole::Strong, &strip.name, title, end - d.x);
        let font = ui.theme().font(FontRole::Strong);
        let w = ui.render().measure_line(font, &name, title).width;
        let at = Vec2::new(d.x, mid);
        text_sized(ui, FontRole::Strong, &name, at, title, p.text_strong);
        // What sounds in it now.
        let x = d.x + w + space::SM;
        if end - x > 24.0 {
            let text = cut(ui, FontRole::Body, &strip.sounding, size, end - x);
            let at = Vec2::new(x, mid);
            text_sized(ui, FontRole::Body, &text, at, size, p.playing_text);
        }
        if let Some(h) = hear {
            ui.draw_background_rounded(h, p.radius_tab, p.button);
            let x = h.x + space::SM;
            ui.render().draw_triangle(
                Vec2::new(x, mid - 5.0),
                Vec2::new(x + 8.0, mid),
                Vec2::new(x, mid + 5.0),
                p.text,
            );
            let at = Vec2::new(x + 15.0, mid);
            text_sized(ui, FontRole::Body, "Hear it", at, size, p.text);
        }
    }

    fn paint_card(&self, ui: &mut UiDrawContext, card: &Card, r: Rect, drag: Option<(Knob, f32)>) {
        let p = style::palette();
        let size = ui.theme().font_size;
        let small = size - 1.0;
        ui.draw_background_rounded(r, 8.0, p.scene_view);
        let at = Vec2::new(r.x + CARD_X, r.y + CARD_Y + 10.0);
        let room = Self::switch_box(r).x - at.x - space::XS;
        let title = cut(ui, FontRole::Body, card.title, size, room);
        text_sized(ui, FontRole::Body, &title, at, size, p.text_strong);
        paint_switch(ui, Self::switch_box(r), card.on);
        for (i, (label, row)) in card.rows.iter().enumerate() {
            let value = Self::value_box(r, i);
            let mid = value.y + value.h / 2.0;
            let at = Vec2::new(r.x + CARD_X, mid);
            text_sized(ui, FontRole::Body, label, at, small, p.text_muted);
            let said = match row {
                Row::Knob(knob, held) => {
                    let (along, shown) = match drag {
                        Some((k, along)) if k == *knob => (along, knob.at(along)),
                        _ => (knob.along(*held), *held),
                    };
                    paint_slider(ui, value, along, false);
                    knob.text(shown)
                }
                Row::Off => {
                    paint_slider(ui, value, 0.0, true);
                    "off".into()
                }
                Row::Under(group) => {
                    let text = format!("‹  {group}  ›");
                    let room = r.x + r.w - CARD_X - value.x;
                    let text = cut(ui, FontRole::Body, &text, size, room);
                    let at = Vec2::new(value.x, mid);
                    text_sized(ui, FontRole::Body, &text, at, size, p.text_strong);
                    continue;
                }
            };
            if r.w < NUMBERS {
                continue;
            }
            let font = ui.theme().font(FontRole::Mono);
            let w = ui.render().measure_line(font, &said, small).width;
            let at = Vec2::new(r.x + r.w - CARD_X - w, mid);
            text_sized(ui, FontRole::Mono, &said, at, small, p.text_strong);
        }
    }
}

/// One row of a card.
#[derive(Debug, Clone, PartialEq)]
enum Row {
    Knob(Knob, f32),
    /// A filter's, while it is off.
    Off,
    Under(String),
}

editor_control!(Strips, "EditorSoundStrips");

impl Control for Strips {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        let Some(spot) = self.spot(pos) else { return };
        let detail = self.show.detail.name.clone();
        let strip = |i: usize| self.show.strips[i].name.clone();
        let command = match spot {
            Spot::Name(i) => SoundCommand::Select(strip(i)),
            Spot::Mute(i) => SoundCommand::Mute(strip(i)),
            Spot::Solo(i) => SoundCommand::Solo(strip(i)),
            Spot::Add => SoundCommand::NewGroup(String::new()),
            Spot::Hear => SoundCommand::Audition(detail),
            Spot::Toggle(kind) => SoundCommand::Toggle(detail, kind),
            Spot::Ducking if self.show.detail.duck.is_some() => SoundCommand::StopDucking(detail),
            Spot::Ducking => SoundCommand::DuckUnder(detail, 1),
            Spot::Under(step) => SoundCommand::DuckUnder(detail, step),
            Spot::Volume(_) | Spot::Knob(_) => {
                let name = match spot {
                    Spot::Volume(i) => strip(i),
                    _ => detail,
                };
                let (along, handle) = self.along(&spot, pos).unwrap_or_default();
                // The handle stays where it was taken; the bar elsewhere
                // brings it there.
                let held = (along - handle).abs() <= self.reach(&spot);
                let start = if held { handle } else { along };
                let mut state = self.held();
                state.grab = held.then_some((handle - along, handle));
                state.drag = Some((spot, name, start));
                return;
            }
        };
        self.ask(command);
    }

    fn on_mouse_drag(&mut self, pos: Vec2) {
        let spot = self.held().drag.as_ref().map(|d| d.0.clone());
        if let Some((along, _)) = spot.and_then(|s| self.along(&s, pos)) {
            let mut held = self.held();
            let from = held.grab.map_or(0.0, |g| g.0);
            if let Some(drag) = &mut held.drag {
                drag.2 = (along + from).clamp(0.0, 1.0);
            }
        }
    }

    fn on_mouse_up(&mut self, button: MouseButton, _pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        // Written once, when the bar is let go.
        let (drag, grab) = {
            let mut held = self.held();
            (held.drag.take(), held.grab.take())
        };
        let Some((spot, name, along)) = drag else {
            return;
        };
        if grab.is_some_and(|(_, was)| (along - was).abs() < 1e-4) {
            return;
        }
        let knob = match spot {
            Spot::Volume(_) => Knob::Volume,
            Spot::Knob(k) => k,
            _ => return,
        };
        self.ask(SoundCommand::Set(name, knob, knob.at(along)));
    }

    /// A fader goes back to 0 dB.
    fn on_double_click(&mut self, pos: Vec2) {
        if let Some(Spot::Volume(i)) = self.spot(pos) {
            self.held().drag = None;
            let name = self.show.strips[i].name.clone();
            self.ask(SoundCommand::Set(name, Knob::Volume, 1.0));
        }
    }

    /// Up and down moves the detail, sideways (or with Shift) the
    /// strips; either moves the one that alone does not fit.
    fn on_mouse_wheel_2d(&mut self, delta: Vec2, mods: KeyMods) {
        let (across, down) = (self.across(), self.overflow());
        let sideways = if mods.shift || down == 0.0 {
            delta.x + delta.y
        } else {
            delta.x
        };
        let mut held = self.held();
        held.scroll = (held.scroll.min(across) - sideways).clamp(0.0, across);
        if !mods.shift {
            held.down = (held.down.min(down) - delta.y).clamp(0.0, down);
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let r = self.rect();
        let p = style::palette();
        let left = self.left_w();
        let drag = self.held().drag.clone();
        ui.draw_background(r, p.dock);
        ui.push_clip(Rect::new(r.x, r.y, left, r.h));
        for i in 0..self.show.strips.len() {
            let moved = match &drag {
                Some((Spot::Volume(at), _, along)) if *at == i => Some(*along),
                _ => None,
            };
            self.paint_strip(ui, i, moved);
        }
        self.paint_add(ui);
        ui.pop_clip();
        ui.draw_background(Rect::new(r.x + left + 2.0, r.y, 1.0, r.h), p.line);
        ui.push_clip(r);
        self.paint_head(ui);
        let moved = match drag {
            Some((Spot::Knob(k), _, along)) => Some((k, along)),
            _ => None,
        };
        for (card, at) in self.placed() {
            self.paint_card(ui, &card, at, moved);
        }
        ui.pop_clip();
    }
}

ember_ui::control_node!(Strips);

/// The Sound tab's controls.
#[derive(Clone, Debug)]
pub struct SoundPanel {
    name: String,
    pub panel: NodeId,
    pub tabs: StripTabs,
    note: NodeId,
    pub hide: NodeId,
    pub quiet: NodeId,
    pub undo: NodeId,
    pub redo: NodeId,
    pub new_name: NodeId,
    pub strips: NodeId,
    ui_root: NodeId,
    /// Around the new group's name, shown while it is asked for.
    naming: NodeId,
    /// Frames until the name's field has the keys.
    settling: u8,
    shown: Option<SoundShow>,
}

impl ember_core::Object for SoundPanel {
    fn class_name() -> &'static str {
        "EditorSoundPanel"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl ember_scene::NodeName for SoundPanel {
    fn name(&self) -> &str {
        &self.name
    }
    fn set_name(&mut self, name: String) {
        self.name = name;
    }
}

impl SoundPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let frame = dock_frame(tree, ui_root, BottomTab::Sound);
        let quiet = head_button(
            tree,
            frame.actions,
            "Mute the editor",
            "Mute the editor: play without its sound",
        );
        let undo = head_button(tree, frame.actions, "Undo", "Take the last change back");
        let redo = head_button(tree, frame.actions, "Redo", "Do it again");
        let naming = super::add(
            tree,
            frame.column,
            HBox::new().with_min_size(Vec2::new(0.0, style::CONTROL_H)),
        );
        let new_name = super::add(
            tree,
            naming,
            TextInput::new()
                .with_placeholder("The group's name, then Return")
                .with_min_size(Vec2::new(240.0, style::CONTROL_H)),
        );
        set_visible(tree, naming, false);
        let strips = super::add(tree, frame.column, Strips::new().expanding());
        let built = Self {
            name: "SoundPanel".into(),
            panel: frame.panel,
            tabs: frame.tabs,
            note: frame.note,
            hide: frame.hide,
            quiet,
            undo,
            redo,
            new_name,
            strips,
            ui_root,
            naming,
            settling: 0,
            shown: None,
        };
        built.place(tree, layout);
        built
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, layout.bottom_dock(), layout.window);
    }

    /// The head buttons' icons.
    pub fn set_icons(&self, tree: &mut NodeTree, sheet: IconSheet) {
        let buttons = [
            (self.quiet, Icon::AudioPlayer),
            (self.undo, Icon::Undo),
            (self.redo, Icon::Redo),
            (self.hide, Icon::Close),
        ];
        head_icons(tree, sheet, &buttons);
    }

    /// Show `show`, while the tab is up (`None` hides it).
    pub fn sync(&mut self, ctx: &mut NodeContext, show: Option<&SoundShow>) {
        let tree = ctx.tree();
        set_visible(tree, self.panel, show.is_some());
        let Some(show) = show else {
            self.shown = None;
            return;
        };
        self.follow_name(tree);
        if self.shown.as_ref() == Some(show) {
            return;
        }
        super::set_label(tree, self.note, show.note.as_str());
        if let Some(b) = node_mut::<Button>(tree, self.quiet) {
            b.set_selected(show.quiet);
        }
        if let Some(s) = node_mut::<Strips>(tree, self.strips) {
            s.show = show.clone();
        }
        self.shown = Some(show.clone());
    }

    /// Ask for a new group's name, or stop asking.
    fn ask_name(&mut self, tree: &mut NodeTree, on: bool) {
        set_visible(tree, self.naming, on);
        self.settling = if on { 3 } else { 0 };
        let input = on.then_some(self.new_name);
        if let Some(root) = node_mut::<UiRoot>(tree, self.ui_root) {
            root.request_focus(input);
        }
    }

    /// The name's field goes when the keys go elsewhere.
    fn follow_name(&mut self, tree: &mut NodeTree) {
        if !super::is_shown(tree, self.naming) {
            return;
        }
        let Some(root) = node_mut::<UiRoot>(tree, self.ui_root) else {
            return;
        };
        if root.focused() == Some(self.new_name) {
            self.settling = 0;
        } else if self.settling > 0 {
            // It takes the keys once it has been laid out.
            self.settling -= 1;
            root.request_focus(Some(self.new_name));
        } else {
            set_visible(tree, self.naming, false);
        }
    }

    fn on_click(&self, button: NodeId) -> Option<EditorCommand> {
        use SoundCommand as S;
        if button == self.hide {
            return Some(EditorCommand::ToggleDock(super::DockSide::Bottom));
        }
        if let Some(tab) = self.tabs.command(button) {
            return Some(tab);
        }
        [
            (self.quiet, S::Quiet),
            (self.undo, S::Undo),
            (self.redo, S::Redo),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| EditorCommand::Sound(c))
    }
}

impl ember_scene::Node for SoundPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        let send = |ctx: &mut NodeContext, command| {
            let sender = ctx.current_id();
            ctx.emit(super::CommandRequested { sender, command });
        };
        ctx.connect::<ButtonClicked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let command =
                node_mut::<SoundPanel>(ctx.tree(), me).and_then(|p| p.on_click(ev.button));
            if let Some(command) = command {
                send(ctx, command);
            }
        });
        ctx.connect::<TextSubmitted>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine =
                node_mut::<SoundPanel>(ctx.tree(), me).is_some_and(|p| p.new_name == ev.input);
            if !mine {
                return;
            }
            if let Some(f) = node_mut::<TextInput>(ctx.tree(), ev.input) {
                f.set_text("");
            }
            ask_name(ctx, me, false);
            send(
                ctx,
                EditorCommand::Sound(SoundCommand::NewGroup(ev.text.clone())),
            );
        });
        ctx.connect::<StripsAsked>(me, move |ctx, ev| {
            let me = ctx.current_id();
            let mine = node_mut::<SoundPanel>(ctx.tree(), me).is_some_and(|p| p.strips == ev.view);
            if ev.command == SoundCommand::NewGroup(String::new()) {
                if mine {
                    ask_name(ctx, me, true);
                }
            } else if mine {
                send(ctx, EditorCommand::Sound(ev.command.clone()));
            }
        });
    }
}

/// [`SoundPanel::ask_name`] on the panel `me`.
fn ask_name(ctx: &mut NodeContext, me: NodeId, on: bool) {
    let Some(mut panel) = node_mut::<SoundPanel>(ctx.tree(), me).cloned() else {
        return;
    };
    panel.ask_name(ctx.tree(), on);
    if let Some(slot) = node_mut::<SoundPanel>(ctx.tree(), me) {
        *slot = panel;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strips(w: f32, h: f32) -> Strips {
        let mut s = Strips::new();
        let strip = |name: &str| Strip {
            name: name.into(),
            volume: 0.5,
            tries: true,
            ..Strip::default()
        };
        s.show.strips = ["music", "effects", "voice"].map(strip).into();
        s.show.detail = Detail {
            name: "effects".into(),
            volume: 0.5,
            echo: Some([0.25, 0.4, 0.35]),
            duck: Some(("music".into(), 0.35, 0.5)),
            ..Detail::default()
        };
        s.set_rect(Rect::new(10.0, 20.0, w, h));
        s
    }

    #[test]
    fn a_volume_reads_in_decibels() {
        assert_eq!(decibels(1.0), "0.0 dB");
        assert_eq!(decibels(0.69), "−3.2 dB");
        assert_eq!(decibels(0.0), "−∞ dB");
        assert_eq!(Knob::LowPass.text(2_400.0), "2.4 k");
        assert_eq!(Knob::EchoMix.text(0.18), "18 %");
    }

    #[test]
    fn every_part_answers_where_it_is_drawn_upright_or_lying() {
        for (w, h) in [(900.0, 260.0), (900.0, 62.0), (420.0, 170.0)] {
            let s = strips(w, h);
            for (part, spot) in [
                Spot::Name(1),
                Spot::Mute(1),
                Spot::Solo(1),
                Spot::Volume(1),
                Spot::Hear,
            ]
            .into_iter()
            .enumerate()
            {
                let at = s.strip_point(1, part);
                assert_eq!(s.spot(at), Some(spot), "{w}×{h}, {at}");
                assert!(s.rect().contains(at));
            }
        }
    }

    #[test]
    fn a_double_click_puts_a_fader_back_and_a_press_alone_moves_nothing() {
        let mut s = strips(900.0, 260.0);
        let cap = s.detail_point("Volume", 0.5).unwrap();
        s.on_mouse_down(MouseButton::Left, cap);
        s.on_mouse_drag(cap);
        s.on_mouse_up(MouseButton::Left, cap);
        assert_eq!(s.base().queued_signals(), 0);
        s.on_mouse_down(MouseButton::Left, cap);
        s.on_double_click(cap);
        s.on_mouse_drag(cap);
        s.on_mouse_up(MouseButton::Left, cap);
        assert_eq!(s.base().queued_signals(), 1, "back to 0 dB, once");
    }

    #[test]
    fn what_does_not_fit_scrolls() {
        let mut s = strips(420.0, 62.0);
        let hidden = s.detail_point("High-pass", 0.5).unwrap();
        assert!(!s.rect().contains(hidden));
        s.on_mouse_wheel_2d(Vec2::new(0.0, -900.0), KeyMods::default());
        assert!(s.rect().contains(s.detail_point("High-pass", 0.5).unwrap()));
        let first = s.strip_point(0, 0).x;
        s.on_mouse_wheel_2d(Vec2::new(-900.0, 0.0), KeyMods::default());
        assert!(s.strip_point(0, 0).x < first);
    }
}
