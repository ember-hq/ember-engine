//! The Add Node dialog (v0.4 D7.8): a search over the classes the game
//! can add, opened by the toolbar's ⊕, Node > Add Node…, Ctrl+A (⌘A)
//! and a scene row's Add Child Node….
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────────┐
//! │ 🔍 [ spr                                                  ]  │  search
//! ├────────────────────────────────────┬─────────────────────────┤
//! │ ▣ Sprite      Draws a picture, …   │  ▣                      │
//! │ ▣ AnimatedSprite  Plays frames …   │  Sprite                 │
//! │   …                                │  Based on CanvasItem    │
//! │                                    │  Draws an image from …  │
//! │                                    │  Adds under ▣ Player    │
//! ├────────────────────────────────────┴─────────────────────────┤
//! │ ↑ ↓ Move   Return Add   Esc Close                  24 nodes  │
//! └──────────────────────────────────────────────────────────────┘
//! ```
//!
//! With the search empty the list shows the classes by their Add Node
//! group (ADR-069), under **Recent** (the classes added this session,
//! newest first). Typing ranks them by a fuzzy match on the name (the
//! letters in order, best at word starts and in runs; matched letters
//! lit), then by the words of their description. ↑ ↓ move the
//! highlight (wrapping), Return or a double click adds the class under
//! the selection (one undoable `AddNode`, as every add), Esc or a click
//! beside the card closes. The panel at the right tells what the
//! highlighted class does and where it goes.

use super::dialog::size;
use super::{
    CommandRequested, EditorCommand, Panels, add, is_shown, node_mut, place, set_label, set_visible,
};
use crate::icons::{IconSheet, class_icon};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::{Input, Key, MouseButton};
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// The card's size, as drawn, and the least it shrinks to.
pub const SIZE: Vec2 = Vec2::new(780.0, 500.0);
pub const MIN_SIZE: Vec2 = Vec2::new(560.0, 340.0);
/// The search strip, the key strip and the description panel.
pub const HEADER_H: f32 = 60.0;
pub const FOOTER_H: f32 = 42.0;
pub const DETAIL_W: f32 = 290.0;
/// The card's corners.
const RADIUS: f32 = 14.0;
/// A class row, a group's title row, and the room around the rows.
pub const ITEM_H: f32 = 36.0;
pub const GROUP_H: f32 = 30.0;
pub const LIST_PAD: f32 = 6.0;
/// The classes kept under Recent.
pub const RECENT_MAX: usize = 5;
/// The rows Page Up / Page Down move by.
const PAGE: usize = 8;

/// What the editor knows of a class: a one-line summary, a few lines
/// of doc, and the shared behaviour it is built on (a trait in Rust,
/// what a Godot user calls its base class), if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassInfo {
    pub summary: &'static str,
    pub doc: &'static str,
    pub based_on: Option<&'static str>,
}

/// The engine's and the UI's classes, described. A game's own class
/// gets [`GAME_CLASS`].
pub fn class_info(class: &str) -> ClassInfo {
    const CANVAS: Option<&str> = Some("CanvasItem");
    const BODY: Option<&str> = Some("CollisionObject2D");
    const CONTROL: Option<&str> = Some("Control");
    let (summary, doc, based_on) = match class {
        "Node" => (
            "Groups children and carries a script",
            "A node with nothing of its own: no place and no picture. Use it to group other nodes, or to hold a script that runs the scene.",
            None,
        ),
        "Timer" => (
            "Counts down, then emits timeout",
            "Counts down its wait time in seconds, then emits timeout. Once, or again and again; it can start by itself with the scene.",
            None,
        ),
        "Tween" => (
            "Animates one property of a node",
            "Moves one property of a node from one value to another over time, along an easing curve, then emits tween_finished.",
            None,
        ),
        "AudioPlayer" => (
            "Plays one sound clip",
            "Plays a sound from the project: a jump, a coin, a door. Set its volume, and whether it loops.",
            None,
        ),
        "MusicPlayer" => (
            "Loops a music track, with fades",
            "Plays a music track on a loop, fading in and out when the track changes.",
            None,
        ),
        "Node2D" => (
            "A place in the world: position, rotation, scale",
            "A point in the world with nothing drawn. Its children move, turn and scale with it: a pivot, a spawn point, a group that moves together.",
            None,
        ),
        "Camera2D" => (
            "Moves the view: follows, keeps to limits, shakes",
            "Chooses which part of the world the screen shows. It can follow a node smoothly, stay inside limits and shake.",
            None,
        ),
        "Path2D" => (
            "A line of points",
            "A line through points placed in the scene view. A PathFollow2D under it rides along it.",
            None,
        ),
        "PathFollow2D" => (
            "Rides along its parent Path2D",
            "Moves along the Path2D it is under, at a speed, once or looping, and emits path_ended at the end. Put what should ride under it.",
            None,
        ),
        "Sprite" => (
            "Draws a picture, or a part of one",
            "Draws an image from the project, whole or a region of it, at its place. It can be flipped, tinted and centred.",
            CANVAS,
        ),
        "AnimatedSprite" => (
            "Plays frames from a sprite sheet",
            "Draws the frames of a sprite sheet's animations one after another, and emits animation_finished when one that does not loop ends.",
            CANVAS,
        ),
        "TileMap" => (
            "Paints a level from a tile set",
            "A grid of tiles from a tile set, painted with the brush in the scene view. Its tiles can collide and cast shadows.",
            CANVAS,
        ),
        "Shape2D" => (
            "A rectangle, circle or polygon, no image needed",
            "Draws a rectangle, a circle or a regular polygon, filled or outlined. Good for prototypes and simple art.",
            CANVAS,
        ),
        "Label2D" => (
            "Text in the world",
            "Draws text at a place in the world, with a font, a size, a colour and an alignment. For text on the screen, use a Label under a UiRoot.",
            CANVAS,
        ),
        "Particles2D" => (
            "Sparks, smoke and dust from one emitter",
            "Emits many small particles that move, fade and change colour: sparks, smoke, dust. A one-shot burst emits particles_finished when it ends.",
            CANVAS,
        ),
        "Darkness2D" => (
            "Makes what is below it dark",
            "Darkens everything drawn below its z, so Light2D nodes can light the room.",
            None,
        ),
        "Light2D" => (
            "A lamp or a beam in the dark",
            "Lights the dark a Darkness2D makes: round or a beam, with a colour, a radius and soft edges. It can cast shadows.",
            None,
        ),
        "Occluder2D" => (
            "A shape that only stops light",
            "A polygon that casts Light2D shadows without colliding or being drawn.",
            None,
        ),
        "ScreenEffect" => (
            "A shader over what is drawn before it",
            "Runs a shader over everything drawn before it: a CRT look, a colour grade, a wobble.",
            None,
        ),
        "CollisionShape2D" => (
            "Gives its body or area a shape",
            "A rectangle or a circle that gives the body or area it is under its shape for collisions.",
            None,
        ),
        "Area2D" => (
            "Notices bodies coming in and going out",
            "A zone that reports the bodies entering and leaving it: pickups, triggers, damage zones. Give it a CollisionShape2D.",
            BODY,
        ),
        "StaticBody2D" => (
            "A wall or floor that stays put",
            "Something others bump into and that does not move: walls, floors, platforms. Give it a CollisionShape2D.",
            BODY,
        ),
        "KinematicBody2D" => (
            "A body moved by code: players, enemies",
            "A body a script moves with move_and_slide: it slides along walls and knows when it is on the floor. Give it a CollisionShape2D.",
            BODY,
        ),
        "CanvasLayer" => (
            "A screen layer for HUDs and menus",
            "Draws its children on a layer of their own, fixed to the screen and not moved by the camera. Put a UiRoot under it for a HUD or a menu.",
            None,
        ),
        "UiRoot" => (
            "Lays out UI controls and gives them input",
            "The top of a UI: the controls under it are laid out to the screen and get the mouse, the keys and the gamepad. Put it under a CanvasLayer.",
            None,
        ),
        "Panel" => (
            "A box with a background and a border",
            "A rectangle with a background, a border and rounded corners, that holds other controls: a window, a card, a frame.",
            CONTROL,
        ),
        "VBox" => (
            "Stacks controls top to bottom",
            "Puts its children one under the other, with spacing and padding: a menu, a list of buttons.",
            CONTROL,
        ),
        "HBox" => (
            "Stacks controls left to right",
            "Puts its children side by side, with spacing and padding: a toolbar, a row of hearts.",
            CONTROL,
        ),
        "Stretch" => (
            "Fits or fills its children into its space",
            "Scales what it holds to fit or fill its own rectangle, keeping its shape if asked.",
            CONTROL,
        ),
        "ScrollContainer" => (
            "Scrolls what is too tall to fit",
            "Shows a part of its child and scrolls it with the wheel, a trackpad or its scrollbar.",
            CONTROL,
        ),
        "Label" => (
            "Text on the screen",
            "A line of text in a UI, with a size, a colour and an alignment: a score, a title, a hint.",
            CONTROL,
        ),
        "Button" => (
            "A button to click or press",
            "A button with text or an icon. It emits a signal when clicked, or pressed with the keys or a gamepad.",
            CONTROL,
        ),
        "Image" => (
            "A picture on the screen",
            "Draws an image from the project in a UI: a portrait, an icon, a logo.",
            CONTROL,
        ),
        "ProgressBar" => (
            "A bar for health, loading or cooldowns",
            "Shows a value between a least and a most as a filled bar: health, loading, a cooldown.",
            CONTROL,
        ),
        "TextInput" => (
            "A one-line text field",
            "A field the player types a line in: a name, a code, a search.",
            CONTROL,
        ),
        "TextEdit" => (
            "A text area of many lines",
            "A field for many lines of text, with a caret, scrolling and undo.",
            CONTROL,
        ),
        _ => return GAME_CLASS,
    };
    ClassInfo {
        summary,
        doc,
        based_on,
    }
}

/// What a game's own class says of itself.
pub const GAME_CLASS: ClassInfo = ClassInfo {
    summary: "One of your game's own classes",
    doc: "A class your game's code registers. What it does is up to the game.",
    based_on: None,
};

/// A class the dialog offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub class: &'static str,
    /// Its Add Node group's title (ADR-069).
    pub group: &'static str,
    pub info: ClassInfo,
}

/// The entries of `groups` (`Document::addable_groups`), in their order.
pub fn entries(groups: &[(&'static str, Vec<&'static str>)]) -> Vec<Entry> {
    groups
        .iter()
        .flat_map(|(group, classes)| {
            classes.iter().map(move |&class| Entry {
                class,
                group,
                info: class_info(class),
            })
        })
        .collect()
}

// --- Matching ----------------------------------------------------------

/// How well `query` matches `text`, ignoring case: its letters in order,
/// scored higher at word starts (`KinematicBody2D`: K, B, 2), in runs,
/// for a prefix and for the whole text, lower for gaps and for a longer
/// text. `None` when the letters are not all there in order, or start
/// more than one run in the middle of a word (`cs` does not match
/// `Particles2D`). Spaces in the query are ignored. The second value
/// is the char indices of `text` that matched.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let t: Vec<char> = text.chars().collect();
    let low: Vec<char> = t
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let (n, m) = (t.len(), q.len());
    if m > n {
        return None;
    }
    let bonus: Vec<i32> = (0..n)
        .map(|j| {
            if j == 0 {
                return 10;
            }
            let (p, c) = (t[j - 1], t[j]);
            if !p.is_alphanumeric() {
                9
            } else if p.is_lowercase() && c.is_uppercase() {
                8
            } else if !p.is_ascii_digit() && c.is_ascii_digit() {
                6
            } else if p.is_ascii_digit() && c.is_alphabetic() {
                4
            } else {
                0
            }
        })
        .collect();
    const NONE: i32 = i32::MIN / 4;
    // best[i][j]: the best score of q[..=i] with q[i] on t[j].
    let mut best = vec![vec![NONE; n]; m];
    let mut from = vec![vec![usize::MAX; n]; m];
    for j in 0..n {
        if low[j] == q[0] {
            best[0][j] = 16 + 2 * bonus[j] - (j as i32).min(10);
        }
    }
    for i in 1..m {
        for j in i..n {
            if low[j] != q[i] {
                continue;
            }
            for k in (i - 1)..j {
                let before = best[i - 1][k];
                if before == NONE {
                    continue;
                }
                let s = if k + 1 == j {
                    before + 28 + bonus[j]
                } else {
                    before + 16 + 2 * bonus[j] - 2 * ((j - k - 1) as i32).min(8)
                };
                if s > best[i][j] {
                    best[i][j] = s;
                    from[i][j] = k;
                }
            }
        }
    }
    let (mut j, mut score) = (usize::MAX, NONE);
    for (at, &s) in best[m - 1].iter().enumerate() {
        if s > score {
            score = s;
            j = at;
        }
    }
    if score == NONE {
        return None;
    }
    let mut hits = vec![0; m];
    for i in (0..m).rev() {
        hits[i] = j;
        if i > 0 {
            j = from[i][j];
        }
    }
    // Runs that start in the middle of a word: one at most.
    let loose = hits
        .iter()
        .enumerate()
        .filter(|&(i, &h)| (i == 0 || hits[i - 1] + 1 != h) && bonus[h] == 0)
        .count();
    if loose > 1 {
        return None;
    }
    if low == q {
        score += 1000;
    } else if low.starts_with(&q) {
        score += 200;
    }
    Some((score - (n - m) as i32, hits))
}

/// How well `query`'s words match a description: every word in the
/// summary or the doc. Lower than any name match.
fn described(query: &str, info: &ClassInfo) -> Option<i32> {
    let summary = info.summary.to_lowercase();
    let doc = info.doc.to_lowercase();
    let mut score = -2000;
    let mut any = false;
    for word in query.split_whitespace() {
        let word = word.to_lowercase();
        any = true;
        if summary.contains(&word) {
            score += 40;
        } else if !doc.contains(&word) {
            return None;
        }
    }
    any.then_some(score)
}

/// The entries matching `query`, best first (ties keep their order),
/// each with the char indices of its name that matched.
pub fn rank(query: &str, entries: &[Entry]) -> Vec<(usize, Vec<usize>)> {
    let mut found: Vec<(i32, usize, Vec<usize>)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match fuzzy(query, e.class) {
            Some((score, hits)) => Some((score, i, hits)),
            None => described(query, &e.info).map(|s| (s, i, Vec::new())),
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, i, hits)| (i, hits)).collect()
}

// --- The list ----------------------------------------------------------

/// A row of the list.
#[derive(Debug, Clone, PartialEq)]
pub enum ListRow {
    /// A group's title.
    Group(String),
    /// A class, with the char indices of its name the search matched.
    Class {
        entry: usize,
        class: &'static str,
        summary: &'static str,
        hits: Vec<usize>,
    },
}

impl ListRow {
    pub fn is_class(&self) -> bool {
        matches!(self, Self::Class { .. })
    }

    fn height(&self) -> f32 {
        match self {
            Self::Group(_) => GROUP_H,
            Self::Class { .. } => ITEM_H,
        }
    }
}

/// The rows for `query`: by group under Recent while it is empty, else
/// ranked.
pub fn rows(query: &str, entries: &[Entry], recent: &[&'static str]) -> Vec<ListRow> {
    let class_row = |i: usize, hits: Vec<usize>| {
        let e = &entries[i];
        ListRow::Class {
            entry: i,
            class: e.class,
            summary: e.info.summary,
            hits,
        }
    };
    if !query.trim().is_empty() {
        return rank(query, entries)
            .into_iter()
            .map(|(i, hits)| class_row(i, hits))
            .collect();
    }
    let mut out = Vec::new();
    let recent: Vec<usize> = recent
        .iter()
        .filter_map(|c| entries.iter().position(|e| e.class == *c))
        .collect();
    if !recent.is_empty() {
        out.push(ListRow::Group("Recent".into()));
        out.extend(recent.into_iter().map(|i| class_row(i, Vec::new())));
    }
    let mut group = "";
    for (i, e) in entries.iter().enumerate() {
        if e.group != group {
            group = e.group;
            out.push(ListRow::Group(group.into()));
        }
        out.push(class_row(i, Vec::new()));
    }
    out
}

/// A class row was pressed (`double`: twice, which adds it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassRowPressed {
    pub list: NodeId,
    pub row: usize,
    pub double: bool,
}

/// The class list: group titles and class rows, drawn in one control
/// inside a `ScrollContainer`. A press on a class row emits
/// [`ClassRowPressed`].
pub struct ClassList {
    name: String,
    base: ControlBase,
    pub rows: Vec<ListRow>,
    /// The highlighted row and the row under the pointer.
    pub highlight: Option<usize>,
    pub hover: Option<usize>,
    /// Said when there are no rows.
    pub empty: String,
    pub icons: Option<IconSheet>,
}

impl ClassList {
    pub fn new() -> Self {
        Self {
            name: "ClassList".into(),
            base: ControlBase::new(),
            rows: Vec::new(),
            highlight: None,
            hover: None,
            empty: String::new(),
            icons: None,
        }
    }

    /// Each row's top, from the top of the list.
    pub fn tops(&self) -> Vec<f32> {
        let mut y = LIST_PAD;
        self.rows
            .iter()
            .map(|r| {
                let top = y;
                y += r.height();
                top
            })
            .collect()
    }

    /// The list's height.
    pub fn height(&self) -> f32 {
        2.0 * LIST_PAD + self.rows.iter().map(ListRow::height).sum::<f32>()
    }

    /// Row `i`'s rect on screen.
    pub fn row_rect(&self, i: usize) -> Option<Rect> {
        let r = self.rect();
        let top = *self.tops().get(i)?;
        Some(Rect::new(
            r.x + LIST_PAD,
            r.y + top,
            (r.w - 2.0 * LIST_PAD).max(0.0),
            self.rows[i].height(),
        ))
    }

    /// The class row under `pos` (screen pixels), if any.
    pub fn row_at(&self, pos: Vec2) -> Option<usize> {
        (0..self.rows.len())
            .find(|&i| self.rows[i].is_class() && self.row_rect(i).is_some_and(|r| r.contains(pos)))
    }
}

impl Default for ClassList {
    fn default() -> Self {
        Self::new()
    }
}

super::atlas::editor_control!(ClassList, "EditorClassList");

/// Draw `text` from `x` (baseline `y`), the chars at `hits` in `lit`.
#[allow(clippy::too_many_arguments)]
fn draw_lit(
    ui: &mut UiDrawContext,
    font: Option<ember_servers::FontId>,
    text: &str,
    hits: &[usize],
    x: f32,
    y: f32,
    font_size: f32,
    color: Color,
    lit: Color,
) -> f32 {
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    while start < chars.len() {
        let on = hits.contains(&start);
        let mut end = start + 1;
        while end < chars.len() && hits.contains(&end) == on {
            end += 1;
        }
        let before: String = chars[..start].iter().collect();
        let run: String = chars[start..end].iter().collect();
        let at = x + ui.render().measure_line(font, &before, font_size).width;
        ui.draw_text_in(
            font,
            &run,
            Vec2::new(at, y),
            font_size,
            if on { lit } else { color },
        );
        start = end;
    }
    ui.render().measure_line(font, text, font_size).width
}

impl Control for ClassList {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn measure(&self, _available: Vec2, _m: &Measure) -> Vec2 {
        Vec2::new(0.0, self.height())
    }

    fn on_mouse_down(&mut self, button: MouseButton, pos: Vec2) {
        if button != MouseButton::Left {
            return;
        }
        if let Some(row) = self.row_at(pos) {
            self.highlight = Some(row);
            self.base.emit(move |list| ClassRowPressed {
                list,
                row,
                double: false,
            });
        }
    }

    fn on_double_click(&mut self, pos: Vec2) {
        if let Some(row) = self.row_at(pos) {
            self.base.emit(move |list| ClassRowPressed {
                list,
                row,
                double: true,
            });
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = super::style::palette();
        let rect = self.rect();
        if self.rows.is_empty() {
            let m = ui.render().measure_line(None, &self.empty, size::BODY);
            let at = Vec2::new(
                (rect.x + (rect.w - m.width) / 2.0).round(),
                rect.y + 64.0 + m.offset_y,
            );
            ui.draw_text(&self.empty, at, size::BODY, p.text_muted);
            return;
        }
        let strong = ui.theme().font(FontRole::Strong);
        for (i, row) in self.rows.iter().enumerate() {
            let Some(r) = self.row_rect(i) else { continue };
            match row {
                ListRow::Group(title) => {
                    let m = ui.render().measure_line(strong, title, size::SMALL);
                    let at = Vec2::new(r.x + 10.0, r.y + r.h - 8.0 - m.height + m.offset_y);
                    ui.draw_text_in(strong, title, at, size::SMALL, p.text_muted);
                }
                ListRow::Class {
                    class,
                    summary,
                    hits,
                    ..
                } => {
                    let on = self.highlight == Some(i);
                    if on {
                        ui.draw_background_rounded(r, 8.0, p.selection);
                    } else if self.hover == Some(i) {
                        ui.draw_background_rounded(r, 8.0, p.button_hover);
                    }
                    let mid = r.y + r.h / 2.0;
                    if let Some(sheet) = self.icons {
                        let icon = class_icon(class, false);
                        let tint = icon.kind().map_or(p.text_secondary, |k| k.color());
                        sheet
                            .image(icon)
                            .draw(ui, Vec2::new(r.x + 20.0, mid), 20.0, tint);
                    }
                    let x = r.x + 40.0;
                    // The name stays strong on the lit row, so the
                    // matched letters show in the accent there too.
                    let name_color = p.text_strong;
                    let m = ui.render().measure_line(None, class, size::ROW);
                    let base = (mid - m.height / 2.0 + m.offset_y).round();
                    let w = draw_lit(
                        ui,
                        None,
                        class,
                        hits,
                        x,
                        base,
                        size::ROW,
                        name_color,
                        p.accent_fg,
                    );
                    let left = x + w + 10.0;
                    let room = r.x + r.w - 12.0 - left;
                    if room > 24.0 {
                        let r = ui.render();
                        let shown = Label::fitted(summary, room, |t| {
                            r.measure_line(None, t, size::HINT).width
                        });
                        let m = ui.render().measure_line(None, &shown, size::HINT);
                        let base = (mid - m.height / 2.0 + m.offset_y).round();
                        let color = if on { p.text_secondary } else { p.text_muted };
                        ui.draw_text(&shown, Vec2::new(left, base), size::HINT, color);
                    }
                }
            }
        }
    }
}

ember_ui::control_node!(ClassList);

// --- The description ----------------------------------------------------

/// The panel at the right: the highlighted class, what it does, and
/// where it will be added.
pub struct ClassCard {
    name: String,
    base: ControlBase,
    pub entry: Option<Entry>,
    /// The node it adds under, and its class.
    pub target: String,
    pub target_class: String,
    pub icons: Option<IconSheet>,
}

impl ClassCard {
    pub fn new() -> Self {
        Self {
            name: "ClassCard".into(),
            base: ControlBase::new(),
            entry: None,
            target: String::new(),
            target_class: String::new(),
            icons: None,
        }
    }
}

impl Default for ClassCard {
    fn default() -> Self {
        Self::new()
    }
}

super::atlas::editor_control!(ClassCard, "EditorClassCard");

/// `text` cut into lines no wider than `width`, at spaces.
fn wrap_to(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let tried = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && measure(&tried) > width {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = tried;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

impl Control for ClassCard {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let p = super::style::palette();
        let rect = self.rect();
        ui.draw_background(rect, p.dialog_nav);
        let pad = 22.0;
        let x = rect.x + pad;
        let w = (rect.w - 2.0 * pad).max(0.0);
        let strong = ui.theme().font(FontRole::Strong);
        // Where it goes, at the foot.
        let foot_h = 64.0;
        let foot = Rect::new(x, rect.y + rect.h - pad - foot_h + 8.0, w, foot_h - 8.0);
        let Some(e) = self.entry else {
            let r = ui.render();
            let lines = wrap_to(
                "Try fewer letters, or a word from what the node does.",
                w,
                |t| r.measure_line(None, t, size::BODY).width,
            );
            let mut y = rect.y + pad + 40.0;
            for line in lines {
                let m = ui.render().measure_line(None, &line, size::BODY);
                ui.draw_text(
                    &line,
                    Vec2::new(x, y + m.offset_y),
                    size::BODY,
                    p.text_muted,
                );
                y += 20.0;
            }
            return;
        };
        let icon = class_icon(e.class, false);
        let tint = icon.kind().map_or(p.text_secondary, |k| k.color());
        // The class's tile: its colour, faint, under its icon.
        let tile = Rect::new(x, rect.y + pad, 48.0, 48.0);
        ui.draw_background_rounded(tile, 12.0, Color::new(tint.r, tint.g, tint.b, 0.16));
        if let Some(sheet) = self.icons {
            sheet.image(icon).draw(
                ui,
                Vec2::new(tile.x + tile.w / 2.0, tile.y + tile.h / 2.0),
                26.0,
                tint,
            );
        }
        let mut y = tile.y + tile.h + 14.0;
        let m = ui.render().measure_line(strong, e.class, size::TITLE);
        ui.draw_text_in(
            strong,
            e.class,
            Vec2::new(x, y + m.offset_y),
            size::TITLE,
            p.text_strong,
        );
        y += m.height + 6.0;
        let lineage = match e.info.based_on {
            Some(b) => format!("Based on {b}"),
            None if e.info == GAME_CLASS => "From your game".to_string(),
            None if e.class == "Node" => "What every node is built on".to_string(),
            None => "Based on Node".to_string(),
        };
        let m = ui.render().measure_line(None, &lineage, size::HINT);
        ui.draw_text(
            &lineage,
            Vec2::new(x, y + m.offset_y),
            size::HINT,
            p.text_muted,
        );
        y += m.height + 16.0;
        let r = ui.render();
        let lines = wrap_to(e.info.doc, w, |t| r.measure_line(None, t, size::BODY).width);
        let line_h = 20.0;
        for line in lines {
            if y + line_h > foot.y - 8.0 {
                break;
            }
            let m = ui.render().measure_line(None, &line, size::BODY);
            ui.draw_text(
                &line,
                Vec2::new(x, y + m.offset_y),
                size::BODY,
                p.text_secondary,
            );
            y += line_h;
        }
        // Its group, and the signals it emits.
        let signals = super::BUILTIN_SIGNALS
            .iter()
            .find(|(c, _)| *c == e.class)
            .map(|(_, s)| s.join(", "));
        let mut facts = vec![("Group", e.group.to_string())];
        if let Some(s) = signals {
            facts.push(("Emits", s));
        }
        y += 12.0;
        let fact_h = 22.0;
        for (key, value) in facts {
            if y + fact_h > foot.y - 8.0 {
                break;
            }
            let m = ui.render().measure_line(None, key, size::HINT);
            let base = y + m.offset_y;
            ui.draw_text(key, Vec2::new(x, base), size::HINT, p.text_muted);
            let left = x + 64.0;
            let r = ui.render();
            let shown = Label::fitted(&value, x + w - left, |t| {
                r.measure_line(None, t, size::HINT).width
            });
            ui.draw_text(&shown, Vec2::new(left, base), size::HINT, p.text);
            y += fact_h;
        }
        // "Adds under", and the node in a pill.
        let m = ui.render().measure_line(None, "Adds under", size::SMALL);
        ui.draw_text(
            "Adds under",
            Vec2::new(foot.x, foot.y + m.offset_y),
            size::SMALL,
            p.text_muted,
        );
        let pill = Rect::new(foot.x, foot.y + m.height + 6.0, w, 32.0);
        ui.draw_background_rounded(pill, 8.0, p.card);
        ui.draw_border_rounded(pill, 8.0, 1.0, p.line);
        let mid = pill.y + pill.h / 2.0;
        let mut tx = pill.x + 10.0;
        if let Some(sheet) = self.icons {
            let icon = class_icon(&self.target_class, true);
            let tint = icon.kind().map_or(p.text_secondary, |k| k.color());
            sheet
                .image(icon)
                .draw(ui, Vec2::new(tx + 8.0, mid), 16.0, tint);
            tx += 24.0;
        }
        let r = ui.render();
        let shown = Label::fitted(&self.target, pill.x + pill.w - 10.0 - tx, |t| {
            r.measure_line(strong, t, size::BODY).width
        });
        let m = ui.render().measure_line(strong, &shown, size::BODY);
        ui.draw_text_in(
            strong,
            &shown,
            Vec2::new(tx, (mid - m.height / 2.0 + m.offset_y).round()),
            size::BODY,
            p.text_strong,
        );
    }
}

ember_ui::control_node!(ClassCard);

// --- The dialog ----------------------------------------------------------

#[derive(Node, Clone, Debug)]
#[class_name = "EditorAddNode"]
pub struct AddNodeDialog {
    pub name: String,
    pub scrim: NodeId,
    pub card: NodeId,
    pub search_icon: NodeId,
    pub search: NodeId,
    pub scroll: NodeId,
    pub list: NodeId,
    pub details: NodeId,
    pub count: NodeId,
    /// The classes offered, read from the document when it opens.
    pub entries: Vec<Entry>,
    pub rows: Vec<ListRow>,
    pub query: String,
    /// The highlighted row (a class row), if any.
    pub highlight: Option<usize>,
    /// Classes added this session, newest first.
    pub recent: Vec<&'static str>,
    pub ui_root: NodeId,
    pub icons: Option<IconSheet>,
}

/// A key and what it does, for the strip at the foot.
fn key_hint(tree: &mut NodeTree, row: NodeId, keys: &[&str], what: &str) {
    let p = super::style::palette();
    let pair = add(tree, row, HBox::new().with_spacing(4.0));
    for key in keys {
        let col = add(tree, pair, VBox::new());
        super::style::spacer(tree, col);
        add(
            tree,
            col,
            Keycap::new(*key)
                .with_size(size::SMALL - 0.5)
                .with_min_size(Vec2::new(0.0, 20.0)),
        );
        super::style::spacer(tree, col);
    }
    let col = add(tree, pair, VBox::new());
    super::style::spacer(tree, col);
    add(
        tree,
        col,
        Label::new(what)
            .with_size(size::SMALL)
            .with_color(p.text_muted)
            .with_min_size(Vec2::new(0.0, 0.0)),
    );
    super::style::spacer(tree, col);
}

fn line(tree: &mut NodeTree, parent: NodeId, vertical: bool) -> NodeId {
    let s = if vertical {
        Vec2::new(1.0, 0.0)
    } else {
        Vec2::new(0.0, 1.0)
    };
    add(
        tree,
        parent,
        Panel::new()
            .with_background(super::style::palette().line)
            .with_border(0.0, None)
            .with_min_size(s),
    )
}

impl AddNodeDialog {
    /// A hidden dialog under `ui_root`.
    pub fn build(tree: &mut NodeTree, ui_root: NodeId) -> Self {
        let p = super::style::palette();
        let scrim = add(tree, ui_root, Panel::scrim(p.overlay));
        let card = add(
            tree,
            scrim,
            Panel::new()
                .with_background(p.dialog)
                .with_border(1.0, Some(p.dialog_border))
                .with_corner_radius(RADIUS)
                .floating(),
        );
        let column = add(
            tree,
            card,
            VBox::new()
                .with_spacing(0.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let header = add(
            tree,
            column,
            HBox::new()
                .with_spacing(8.0)
                .with_padding(Margins::new(14.0, 12.0, 14.0, 12.0))
                .with_min_size(Vec2::new(0.0, HEADER_H)),
        );
        let search_icon = add(
            tree,
            header,
            Button::new("")
                .flat()
                .with_padding(Vec2::ZERO)
                .with_min_size(Vec2::new(28.0, 0.0)),
        );
        let search = add(
            tree,
            header,
            TextInput::new()
                .with_placeholder("Search nodes by name or by what they do")
                .with_min_size(Vec2::new(0.0, 36.0))
                .expanding(),
        );
        if let Some(f) = node_mut::<TextInput>(tree, search) {
            f.size = Some(size::ROW + 1.5);
        }
        line(tree, column, false);
        let body = add(tree, column, HBox::new().with_spacing(0.0).expanding());
        let scroll = add(tree, body, ScrollContainer::new().expanding());
        let list = add(tree, scroll, ClassList::new());
        line(tree, body, true);
        let details = add(
            tree,
            body,
            ClassCard::new().with_min_size(Vec2::new(DETAIL_W, 0.0)),
        );
        line(tree, column, false);
        let footer = add(
            tree,
            column,
            HBox::new()
                .with_spacing(18.0)
                .with_padding(Margins::new(16.0, 0.0, 16.0, 0.0))
                .with_min_size(Vec2::new(0.0, FOOTER_H)),
        );
        // The editor's font has no ↵: the keys' names.
        key_hint(tree, footer, &["↑", "↓"], "Move");
        key_hint(tree, footer, &["Return"], "Add");
        key_hint(tree, footer, &["Esc"], "Close");
        super::style::spacer(tree, footer);
        let count_col = add(tree, footer, VBox::new());
        super::style::spacer(tree, count_col);
        let count = add(
            tree,
            count_col,
            Label::new("")
                .with_size(size::SMALL)
                .with_color(p.text_muted),
        );
        super::style::spacer(tree, count_col);
        Self {
            name: "AddNode".into(),
            scrim,
            card,
            search_icon,
            search,
            scroll,
            list,
            details,
            count,
            entries: Vec::new(),
            rows: Vec::new(),
            query: String::new(),
            highlight: None,
            recent: Vec::new(),
            ui_root,
            icons: None,
        }
    }

    /// The card's rect in a window of `window`'s size: centred, in the
    /// upper part (where the eye is, as a command palette).
    pub fn rect_for(window: Vec2) -> Rect {
        let w = SIZE.x.min(window.x - 48.0).max(MIN_SIZE.x);
        let y = (window.y * 0.12).round().max(16.0);
        let h = SIZE.y.min(window.y - y - 24.0).max(MIN_SIZE.y);
        let x = ((window.x - w) / 2.0).max(0.0).round();
        Rect::new(x, y, w, h)
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &super::EditorLayout) {
        let r = Self::rect_for(layout.window);
        place::<Panel>(tree, self.card, Vec2::new(r.x, r.y), Vec2::new(r.w, r.h));
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.scrim)
    }

    pub fn set_icons(&mut self, tree: &mut NodeTree, sheet: IconSheet) {
        self.icons = Some(sheet);
        if let Some(b) = node_mut::<Button>(tree, self.search_icon) {
            b.set_icon(Some(ButtonIcon {
                size: 18.0,
                only: true,
                tint: Some(super::style::palette().text_muted),
                ..ButtonIcon::new(sheet.image(crate::icons::Icon::Search))
            }));
        }
        if let Some(l) = node_mut::<ClassList>(tree, self.list) {
            l.icons = Some(sheet);
        }
        if let Some(c) = node_mut::<ClassCard>(tree, self.details) {
            c.icons = Some(sheet);
        }
    }

    /// Show it over the editor with `entries`, adding under `target` (a
    /// node of class `target_class`), the search set to `query` and
    /// focused.
    pub fn open(
        &mut self,
        tree: &mut NodeTree,
        entries: Vec<Entry>,
        target: (&str, &str),
        query: &str,
    ) {
        self.entries = entries;
        set_visible(tree, self.scrim, true);
        if let Some(f) = node_mut::<TextInput>(tree, self.search) {
            f.set_text(query);
        }
        if let Some(c) = node_mut::<ClassCard>(tree, self.details) {
            c.target = target.0.to_string();
            c.target_class = target.1.to_string();
        }
        self.set_query(tree, query);
        if let Some(r) = node_mut::<UiRoot>(tree, self.ui_root) {
            r.request_focus(Some(self.search));
        }
    }

    pub fn close(&self, tree: &mut NodeTree) {
        set_visible(tree, self.scrim, false);
        if let Some(r) = node_mut::<UiRoot>(tree, self.ui_root) {
            r.request_focus(None);
        }
    }

    /// Search for `query`: the rows again, the first class lit, the list
    /// at its top.
    pub fn set_query(&mut self, tree: &mut NodeTree, query: &str) {
        self.query = query.to_string();
        self.rows = rows(query, &self.entries, &self.recent);
        self.highlight = self.rows.iter().position(ListRow::is_class);
        let found = self.rows.iter().filter(|r| r.is_class()).count();
        let words = match (query.trim().is_empty(), found) {
            (true, n) => format!("{n} nodes"),
            (false, 1) => "1 match".to_string(),
            (false, n) => format!("{n} matches"),
        };
        set_label(tree, self.count, words);
        if let Some(l) = node_mut::<ClassList>(tree, self.list) {
            l.rows = self.rows.clone();
            l.hover = None;
            l.empty = format!("No node matches \u{201c}{}\u{201d}", query.trim());
        }
        if let Some(s) = node_mut::<ScrollContainer>(tree, self.scroll) {
            s.set_scroll(0.0);
        }
        self.show_highlight(tree);
    }

    /// The highlighted class, if any.
    pub fn highlighted(&self) -> Option<&'static str> {
        match self.rows.get(self.highlight?)? {
            ListRow::Class { class, .. } => Some(class),
            ListRow::Group(_) => None,
        }
    }

    /// Light row `row` (a class row).
    pub fn set_highlight(&mut self, tree: &mut NodeTree, row: usize) {
        if self.rows.get(row).is_some_and(ListRow::is_class) {
            self.highlight = Some(row);
            self.show_highlight(tree);
        }
    }

    /// Move the highlight `by` class rows, wrapping at the ends; `jump`
    /// stops at the ends instead (Page Up / Page Down).
    pub fn move_highlight(&mut self, tree: &mut NodeTree, by: isize, jump: bool) {
        let classes: Vec<usize> = (0..self.rows.len())
            .filter(|&i| self.rows[i].is_class())
            .collect();
        if classes.is_empty() {
            return;
        }
        let n = classes.len() as isize;
        let at = self
            .highlight
            .and_then(|h| classes.iter().position(|&i| i == h))
            .map_or(if by > 0 { -1 } else { n }, |i| i as isize);
        let next = if jump {
            (at + by).clamp(0, n - 1)
        } else {
            (at + by).rem_euclid(n)
        };
        self.highlight = Some(classes[next as usize]);
        self.show_highlight(tree);
        self.reveal(tree);
    }

    /// Push the highlight to the list and the card.
    fn show_highlight(&self, tree: &mut NodeTree) {
        let entry = match self.highlight.and_then(|h| self.rows.get(h)) {
            Some(ListRow::Class { entry, .. }) => self.entries.get(*entry).copied(),
            _ => None,
        };
        if let Some(l) = node_mut::<ClassList>(tree, self.list) {
            l.highlight = self.highlight;
        }
        if let Some(c) = node_mut::<ClassCard>(tree, self.details) {
            c.entry = entry;
        }
    }

    /// Scroll the list so the highlighted row shows (and the group title
    /// above a first row).
    pub fn reveal(&self, tree: &mut NodeTree) {
        let Some(h) = self.highlight else { return };
        let Some(l) = tree.get_as::<ClassList>(self.list) else {
            return;
        };
        let tops = l.tops();
        let Some(&top) = tops.get(h) else { return };
        let bottom = top + ITEM_H + LIST_PAD;
        let top = if h > 0 && !self.rows[h - 1].is_class() {
            tops[h - 1]
        } else {
            top
        } - LIST_PAD;
        if let Some(s) = node_mut::<ScrollContainer>(tree, self.scroll) {
            let view = s.rect().h;
            let at = s.scroll();
            if top < at {
                s.set_scroll(top);
            } else if bottom > at + view {
                s.set_scroll(bottom - view);
            }
        }
    }

    /// Put `class` first under Recent.
    pub fn remember(&mut self, class: &'static str) {
        self.recent.retain(|c| *c != class);
        self.recent.insert(0, class);
        self.recent.truncate(RECENT_MAX);
    }

    /// `pos` is outside the card.
    pub fn outside(&self, tree: &NodeTree, pos: Vec2) -> bool {
        tree.get_as::<Panel>(self.card)
            .is_some_and(|c| !c.rect().contains(pos))
    }
}

fn store(ctx: &mut NodeContext, me: NodeId, dialog: AddNodeDialog) {
    if let Some(slot) = node_mut::<AddNodeDialog>(ctx.tree(), me) {
        *slot = dialog;
    }
}

impl ember_scene::Node for AddNodeDialog {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<TextChanged>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut d) = ctx.tree().get_as::<AddNodeDialog>(me).cloned() else {
                return;
            };
            if ev.input != d.search || !d.is_open(ctx.tree()) {
                return;
            }
            d.set_query(ctx.tree(), &ev.text);
            store(ctx, me, d);
        });
        ctx.connect::<ClassRowPressed>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut d) = ctx.tree().get_as::<AddNodeDialog>(me).cloned() else {
                return;
            };
            if ev.list != d.list {
                return;
            }
            d.set_highlight(ctx.tree(), ev.row);
            // The keys stay in the search.
            if let Some(r) = node_mut::<UiRoot>(ctx.tree(), d.ui_root) {
                r.request_focus(Some(d.search));
            }
            let add = ev.double.then(|| d.highlighted()).flatten();
            store(ctx, me, d);
            if let Some(class) = add {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::Add(class),
                });
            }
        });
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(d) = ctx.tree().get_as::<AddNodeDialog>(me).cloned() else {
                return;
            };
            if ev.button == d.search_icon
                && let Some(r) = node_mut::<UiRoot>(ctx.tree(), d.ui_root)
            {
                r.request_focus(Some(d.search));
            }
        });
    }
}

// --- The editor's side --------------------------------------------------

impl super::EditorApp {
    fn add_dialog(tree: &mut NodeTree, panels: Panels) -> Option<AddNodeDialog> {
        node_mut::<AddNodeDialog>(tree, panels.add_node).cloned()
    }

    fn store_add_dialog(tree: &mut NodeTree, panels: Panels, d: AddNodeDialog) {
        if let Some(slot) = node_mut::<AddNodeDialog>(tree, panels.add_node) {
            *slot = d;
        }
    }

    /// The Add Node dialog shows.
    pub(super) fn add_node_open(&self, tree: &mut NodeTree, panels: Panels) -> bool {
        Self::add_dialog(tree, panels).is_some_and(|d| d.is_open(tree))
    }

    /// Open the Add Node dialog, adding under the selection (or the
    /// root). The dev aid's search (`EMBER_EDITOR_ADD_FILTER`) is typed
    /// the first time.
    pub(super) fn open_add_node(&mut self, tree: &mut NodeTree, panels: Panels) {
        // Editing is off while a game plays.
        if self.running() {
            return;
        }
        let Some(mut d) = Self::add_dialog(tree, panels) else {
            return;
        };
        let parent = self
            .selected
            .filter(|&id| self.doc.is_live(id))
            .unwrap_or_else(|| self.doc.root());
        let name = self
            .doc
            .tree()
            .get(parent)
            .map(|n| n.name().to_string())
            .unwrap_or_default();
        let class = self.doc.class_of(parent).unwrap_or("Node");
        let query = self.dev_add_filter.take().unwrap_or_default();
        d.place(tree, &self.layout);
        d.open(
            tree,
            entries(&self.doc.addable_groups()),
            (&name, class),
            &query,
        );
        Self::store_add_dialog(tree, panels, d);
        self.status = format!("Pick a node to add under {name}");
    }

    /// Close the Add Node dialog; `added` goes first under Recent.
    pub(super) fn close_add_node(
        &mut self,
        tree: &mut NodeTree,
        panels: Panels,
        added: Option<&'static str>,
    ) {
        let Some(mut d) = Self::add_dialog(tree, panels) else {
            return;
        };
        if let Some(class) = added {
            d.remember(class);
        }
        d.close(tree);
        Self::store_add_dialog(tree, panels, d);
    }

    /// The keys and the pointer while the Add Node dialog is open: ↑ ↓
    /// (and Page Up / Down) move the highlight, Return adds it, Esc or a
    /// click beside the card closes. The pointer lights the row under it.
    pub(super) fn add_node_keys(
        &mut self,
        input: &Input,
        escape: bool,
        tree: &mut NodeTree,
        panels: Panels,
    ) {
        let Some(mut d) = Self::add_dialog(tree, panels) else {
            return;
        };
        d.place(tree, &self.layout);
        let pressed = |k| input.is_key_pressed(k);
        // The UI must not move the focus with these, nor submit.
        let held = [
            Key::Up,
            Key::Down,
            Key::Tab,
            Key::Enter,
            Key::PageUp,
            Key::PageDown,
        ];
        if let Some(r) = node_mut::<UiRoot>(tree, panels.ui_root) {
            r.hold_keys(&held);
        }
        for (key, by, jump) in [
            (Key::Down, 1, false),
            (Key::Up, -1, false),
            (Key::PageDown, PAGE as isize, true),
            (Key::PageUp, -(PAGE as isize), true),
        ] {
            if pressed(key) {
                d.move_highlight(tree, by, jump);
            }
        }
        let over_list = tree
            .get_as::<ScrollContainer>(d.scroll)
            .is_some_and(|s| s.rect().contains(input.mouse_pos));
        let hover = over_list
            .then(|| tree.get_as::<ClassList>(d.list)?.row_at(input.mouse_pos))
            .flatten();
        if let Some(l) = node_mut::<ClassList>(tree, d.list) {
            l.hover = hover;
        }
        let add = pressed(Key::Enter).then(|| d.highlighted()).flatten();
        let outside = input.mouse_left_pressed && d.outside(tree, input.mouse_pos);
        Self::store_add_dialog(tree, panels, d);
        if let Some(class) = add {
            self.request(EditorCommand::Add(class));
        } else if escape || outside {
            // Closed with the other requests, after the scene view has
            // seen the click (and left it, the dialog being open).
            self.request(EditorCommand::CloseAddNode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Entry> {
        let groups: Vec<(&'static str, Vec<&'static str>)> = vec![
            ("Node", vec!["Node", "Timer", "Tween"]),
            ("Node2D", vec!["Node2D", "Camera2D"]),
            (
                "CanvasItem",
                vec!["Sprite", "AnimatedSprite", "Shape2D", "Particles2D"],
            ),
            (
                "Physics",
                vec![
                    "CollisionShape2D",
                    "Area2D",
                    "StaticBody2D",
                    "KinematicBody2D",
                ],
            ),
            ("UI", vec!["CanvasLayer", "UiRoot", "Label", "TextInput"]),
            ("Game", vec!["Coin"]),
        ];
        entries(&groups)
    }

    fn first(query: &str) -> &'static str {
        let e = all();
        e[rank(query, &e)[0].0].class
    }

    #[test]
    fn the_best_match_comes_first() {
        assert_eq!(first("sprite"), "Sprite");
        assert_eq!(first("spr"), "Sprite");
        assert_eq!(first("anim"), "AnimatedSprite");
        assert_eq!(first("kin"), "KinematicBody2D");
        assert_eq!(first("KINEMATIC"), "KinematicBody2D");
        assert_eq!(first("cs"), "CollisionShape2D");
        assert_eq!(first("area"), "Area2D");
        assert_eq!(first("cam"), "Camera2D");
        assert_eq!(first("ui"), "UiRoot");
        assert_eq!(first("timer"), "Timer");
        assert_eq!(first("body"), "StaticBody2D");
    }

    #[test]
    fn letters_out_of_order_or_scattered_do_not_match() {
        assert!(fuzzy("rtimes", "Timer").is_none());
        assert!(fuzzy("cs", "Particles2D").is_none());
        assert!(fuzzy("zz", "Node").is_none());
        assert!(fuzzy("node2dx", "Node2D").is_none());
    }

    #[test]
    fn the_matched_letters_are_returned() {
        assert_eq!(fuzzy("kb", "KinematicBody2D").unwrap().1, [0, 9]);
        assert_eq!(fuzzy("spr", "AnimatedSprite").unwrap().1, [8, 9, 10]);
        assert_eq!(fuzzy("2d", "Node2D").unwrap().1, [4, 5]);
        assert_eq!(fuzzy("", "Node"), Some((0, vec![])));
    }

    #[test]
    fn a_description_matches_after_every_name() {
        let e = all();
        let found = rank("counts down", &e);
        assert_eq!(e[found[0].0].class, "Timer");
        assert!(found[0].1.is_empty(), "no letters lit in the name");
        // "wall" is only in descriptions.
        let walls: Vec<&str> = rank("wall", &e).iter().map(|(i, _)| e[*i].class).collect();
        assert_eq!(walls.first(), Some(&"StaticBody2D"));
        // A name match outranks a description one.
        let shape = rank("shape", &e);
        assert_eq!(e[shape[0].0].class, "Shape2D");
    }

    #[test]
    fn rows_group_by_family_under_recent_then_rank_when_searching() {
        let e = all();
        let r = rows("", &e, &["Area2D", "Sprite"]);
        assert_eq!(r[0], ListRow::Group("Recent".into()));
        assert!(matches!(
            r[1],
            ListRow::Class {
                class: "Area2D",
                ..
            }
        ));
        assert!(matches!(
            r[2],
            ListRow::Class {
                class: "Sprite",
                ..
            }
        ));
        assert_eq!(r[3], ListRow::Group("Node".into()));
        let groups = r.iter().filter(|r| !r.is_class()).count();
        assert_eq!(groups, 7, "Recent and six families");
        let searched = rows("2d", &e, &["Area2D"]);
        assert!(
            searched.iter().all(ListRow::is_class),
            "flat when searching"
        );
        assert!(rows("qqq", &e, &[]).is_empty());
    }

    #[test]
    fn every_built_in_class_is_described() {
        for class in ember_scene::BUILTIN_CLASSES
            .iter()
            .chain(ember_ui::UI_CLASSES)
        {
            let info = class_info(class);
            assert_ne!(info, GAME_CLASS, "{class}");
            assert!(info.summary.len() <= 50, "{class}: {}", info.summary);
            assert!(!info.summary.ends_with('.'), "{class}");
            assert!(info.doc.ends_with('.'), "{class}");
        }
        assert_eq!(class_info("Coin"), GAME_CLASS);
    }

    #[test]
    fn descriptions_wrap_to_the_width() {
        let w = |t: &str| t.chars().count() as f32;
        assert_eq!(wrap_to("a bb ccc dddd", 6.0, w), ["a bb", "ccc", "dddd"]);
        assert!(wrap_to("", 6.0, w).is_empty());
    }

    #[test]
    fn the_card_sits_high_and_shrinks_with_the_window() {
        let r = AddNodeDialog::rect_for(Vec2::new(1440.0, 900.0));
        assert_eq!(r.size(), SIZE);
        assert_eq!(r.x, 330.0);
        assert!(r.y < 900.0 * 0.2);
        let small = AddNodeDialog::rect_for(Vec2::new(500.0, 300.0));
        assert_eq!(small.size(), MIN_SIZE);
    }
}
