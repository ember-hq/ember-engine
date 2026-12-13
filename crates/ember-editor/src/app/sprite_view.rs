//! The sprite sheet editor (v0.3 F1, ADR-078): an `.esprites` file
//! edited over the preview, behind the toolbar's Sprites tab.
//!
//! ```text
//! sprites/door.esprites •                      Undo  Redo  Save  ×
//! SHEET            ┌──────────────────────┐   CLIP
//! Texture  [art/…] │  0   1   2   3   4   │   Name    [open]
//! Frame    [32][44]│ [1] [2] [3] [4]      │   FPS     [6]
//! Columns  [5]     │  the texture, its    │   Loop ✓
//! Spacing  [2]     │  frames outlined and │   Frames  [1-4]
//! Margin   [1]     │  numbered; the clip's│   Clear frames
//! Pixel art ✓      │  marked in order     │   ┌──────────┐
//! CLIPS            │                      │   │ preview  │
//! shut / open …    └──────────────────────┘   └──────────┘
//! ```
//!
//! A click on a frame of the sheet adds it to the clip. Fields apply on
//! Enter. `EditorApp` holds the file (`SpriteDraft`); this panel shows
//! it and turns clicks into `CommandRequested`.

use super::style::{self, BRAND, CHROME_BG, ROW_H, SEPARATOR};
use super::{
    CommandRequested, EditorCommand, EditorLayout, add, is_shown, node_mut, pin_panel, set_label,
    set_visible,
};
use ember_core::Color;
use ember_core::math::Rect;
use ember_input::MouseButton;
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree, SpriteFrames};
use ember_servers::TextureId;
use ember_ui::prelude::*;
use glam::Vec2;
use std::sync::Mutex;

/// `Object` + `NodeName` for the editor's own controls (as
/// `ember-ui`'s built-in ones write them).
macro_rules! editor_control {
    ($t:ty, $class:literal) => {
        impl ember_core::Object for $t {
            fn class_name() -> &'static str {
                $class
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }
        }

        impl ember_scene::NodeName for $t {
            fn name(&self) -> &str {
                &self.name
            }
            fn set_name(&mut self, name: String) {
                self.name = name;
            }
        }
    };
}

/// A field of the editor, applied on Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteField {
    Texture,
    FrameW,
    FrameH,
    Columns,
    Spacing,
    Margin,
    ClipName,
    ClipFps,
    ClipFrames,
    NewClip,
}

/// A frame of the sheet was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramePicked {
    pub view: NodeId,
    pub frame: u32,
}

/// Where the sheet sits on screen: its top-left and pixels per texel.
#[derive(Debug, Clone, Copy, Default)]
struct Fit {
    origin: Vec2,
    scale: f32,
}

/// Fit `size` into `rect`, centred: whole-number zoom when it fits.
fn fit(rect: Rect, size: Vec2, pad: f32) -> Fit {
    if size.x <= 0.0 || size.y <= 0.0 {
        return Fit::default();
    }
    let room = Vec2::new((rect.w - 2.0 * pad).max(1.0), (rect.h - 2.0 * pad).max(1.0));
    let s = (room.x / size.x).min(room.y / size.y);
    let scale = if s >= 1.0 { s.floor() } else { s };
    let drawn = size * scale;
    Fit {
        origin: Vec2::new(
            (rect.x + (rect.w - drawn.x) / 2.0).round(),
            (rect.y + (rect.h - drawn.y) / 2.0).round(),
        ),
        scale,
    }
}

/// The sprite sheet, its frames outlined and numbered; the selected
/// clip's frames marked with their place in it.
pub struct SheetView {
    name: String,
    base: ControlBase,
    pub texture: Option<(TextureId, Vec2)>,
    pub frames: SpriteFrames,
    /// Frames the sheet holds.
    pub count: u32,
    /// The selected clip's frames, in play order.
    pub marked: Vec<u32>,
    fit: Mutex<Fit>,
}

impl SheetView {
    pub fn new() -> Self {
        Self {
            name: "SheetView".into(),
            base: ControlBase::new(),
            texture: None,
            frames: SpriteFrames::new(),
            count: 0,
            marked: Vec::new(),
            fit: Mutex::new(Fit::default()),
        }
    }

    /// The frame under `pos` (screen pixels), if any.
    pub fn frame_at(&self, pos: Vec2) -> Option<u32> {
        let f = *self.fit.lock().unwrap_or_else(|e| e.into_inner());
        if f.scale <= 0.0 {
            return None;
        }
        let p = (pos - f.origin) / f.scale;
        (0..self.count).find(|&n| self.frames.region(n).contains(p))
    }

    /// Frame `n`'s rectangle on screen (tests click it).
    pub fn frame_rect(&self, n: u32) -> Rect {
        let f = *self.fit.lock().unwrap_or_else(|e| e.into_inner());
        let r = self.frames.region(n);
        Rect::new(
            f.origin.x + r.x * f.scale,
            f.origin.y + r.y * f.scale,
            r.w * f.scale,
            r.h * f.scale,
        )
    }
}

impl Default for SheetView {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(SheetView, "EditorSheetView");

impl Control for SheetView {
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
        if let Some(frame) = self.frame_at(pos) {
            self.base.emit(move |view| FramePicked { view, frame });
        }
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let rect = self.rect();
        let theme = ui.theme().clone();
        ui.draw_background(rect, style::VIEWPORT_BG);
        ui.draw_border(rect, 1.0, SEPARATOR);
        let Some((texture, size)) = self.texture else {
            ui.draw_text(
                "No texture: type its path in Texture",
                Vec2::new(rect.x + 12.0, rect.y + 24.0),
                theme.font_size,
                theme.text_dim,
            );
            return;
        };
        let f = fit(rect, size, 16.0);
        *self.fit.lock().unwrap_or_else(|e| e.into_inner()) = f;
        ui.push_clip(rect);
        let dst = Rect::new(f.origin.x, f.origin.y, size.x * f.scale, size.y * f.scale);
        ui.draw_background(dst, Color::new(0.2, 0.2, 0.22, 1.0));
        ui.render().draw_sprite(texture, dst, None, Color::WHITE);
        let small = theme.font_size_small;
        for n in 0..self.count {
            let r = self.frame_rect(n);
            let places: Vec<usize> = self
                .marked
                .iter()
                .enumerate()
                .filter(|(_, m)| **m == n)
                .map(|(i, _)| i)
                .collect();
            if places.is_empty() {
                ui.draw_border(r, 1.0, Color::new(1.0, 1.0, 1.0, 0.18));
            } else {
                ui.draw_background(r, Color::new(BRAND.r, BRAND.g, BRAND.b, 0.22));
                ui.draw_border(r, 2.0, BRAND);
                let order: Vec<String> = places.iter().map(|i| format!("#{}", i + 1)).collect();
                ui.draw_text(
                    &order.join(" "),
                    Vec2::new(r.x + 3.0, r.y + r.h - 4.0),
                    small,
                    BRAND,
                );
            }
            if r.w >= 18.0 {
                ui.draw_text(
                    &n.to_string(),
                    Vec2::new(r.x + 3.0, r.y + small + 1.0),
                    small,
                    theme.text_dim,
                );
            }
        }
    }
}

ember_ui::control_node!(SheetView);

/// The selected clip playing.
pub struct FramePreview {
    name: String,
    base: ControlBase,
    pub texture: Option<TextureId>,
    pub frames: SpriteFrames,
    /// The sheet frame shown now.
    pub frame: Option<u32>,
}

impl FramePreview {
    pub fn new() -> Self {
        Self {
            name: "FramePreview".into(),
            base: ControlBase::new(),
            texture: None,
            frames: SpriteFrames::new(),
            frame: None,
        }
    }
}

impl Default for FramePreview {
    fn default() -> Self {
        Self::new()
    }
}

editor_control!(FramePreview, "EditorFramePreview");

impl Control for FramePreview {
    fn base(&self) -> &ControlBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ControlBase {
        &mut self.base
    }

    fn wants_mouse(&self) -> bool {
        false
    }

    fn draw_control(&self, ui: &mut UiDrawContext) {
        let rect = self.rect();
        ui.draw_background(rect, style::VIEWPORT_BG);
        ui.draw_border(rect, 1.0, SEPARATOR);
        let (Some(texture), Some(frame)) = (self.texture, self.frame) else {
            return;
        };
        let f = fit(rect, self.frames.frame_size, 8.0);
        let dst = Rect::new(
            f.origin.x,
            f.origin.y,
            self.frames.frame_size.x * f.scale,
            self.frames.frame_size.y * f.scale,
        );
        ui.render()
            .draw_sprite(texture, dst, Some(self.frames.region(frame)), Color::WHITE);
    }
}

ember_ui::control_node!(FramePreview);

/// What the panel shows, from `EditorApp`'s draft.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteShow {
    pub title: String,
    pub note: String,
    pub frames: SpriteFrames,
    pub clip: Option<usize>,
    pub texture: Option<(TextureId, Vec2)>,
    pub count: u32,
    pub preview_frame: Option<u32>,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorSpritePanel"]
pub struct SpritePanel {
    pub name: String,
    pub panel: NodeId,
    pub title: NodeId,
    pub undo: NodeId,
    pub redo: NodeId,
    pub save: NodeId,
    pub close: NodeId,
    /// `(field, what it sets)`.
    pub fields: Vec<(NodeId, SpriteField)>,
    pub filter: NodeId,
    pub clip_list: NodeId,
    /// `(button, clip index)`.
    pub clips: Vec<(NodeId, usize)>,
    pub add_clip: NodeId,
    pub remove_clip: NodeId,
    pub looping: NodeId,
    pub clear_frames: NodeId,
    pub sheet: NodeId,
    pub preview: NodeId,
    pub note: NodeId,
    /// What was last shown (fields are rewritten only when their value
    /// changed, so a field being typed in keeps its text).
    pub shown: Option<SpriteShow>,
}

impl SpritePanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_background(CHROME_BG)
                .with_border(1.0, Some(SEPARATOR))
                .with_padding(Margins::new(8.0, 6.0, 8.0, 6.0)),
        );
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(6.0)
                .with_anchors(Anchors::FULL_RECT),
        );
        let head = add(tree, column, HBox::new().with_spacing(4.0));
        let title = add(
            tree,
            head,
            Label::new("")
                .with_min_size(Vec2::new(0.0, ROW_H + 2.0))
                .expanding(),
        );
        let small = |t: &str| {
            Button::new(t)
                .flat()
                .with_min_size(Vec2::new(0.0, ROW_H + 2.0))
        };
        let undo = add(tree, head, small("Undo"));
        let redo = add(tree, head, small("Redo"));
        let save = add(tree, head, small("Save").with_hint("Ctrl+S"));
        let close = add(tree, head, small("×"));
        let body = add(tree, column, HBox::new().with_spacing(8.0).expanding());

        let mut fields = Vec::new();
        let field_row = |tree: &mut NodeTree, parent: NodeId, caption: &str| {
            let row = add(tree, parent, HBox::new().with_spacing(4.0));
            add(
                tree,
                row,
                Label::new(caption)
                    .with_color(theme.text_dim)
                    .with_min_size(Vec2::new(64.0, ROW_H + 2.0)),
            );
            row
        };
        let input = |tree: &mut NodeTree, row: NodeId, w: f32| {
            add(
                tree,
                row,
                TextInput::new().with_min_size(Vec2::new(w, ROW_H + 2.0)),
            )
        };

        // Left: the sheet and the clip list.
        let left = add(
            tree,
            body,
            VBox::new()
                .with_spacing(4.0)
                .with_min_size(Vec2::new(220.0, 0.0)),
        );
        add(tree, left, style::caption("Sheet"));
        let r = field_row(tree, left, "Texture");
        fields.push((input(tree, r, 148.0), SpriteField::Texture));
        let r = field_row(tree, left, "Frame");
        fields.push((input(tree, r, 54.0), SpriteField::FrameW));
        add(
            tree,
            r,
            Label::new("×").with_min_size(Vec2::new(0.0, ROW_H + 2.0)),
        );
        fields.push((input(tree, r, 54.0), SpriteField::FrameH));
        for (caption, what) in [
            ("Columns", SpriteField::Columns),
            ("Spacing", SpriteField::Spacing),
            ("Margin", SpriteField::Margin),
        ] {
            let r = field_row(tree, left, caption);
            fields.push((input(tree, r, 54.0), what));
        }
        let filter = add(tree, left, small("Pixel art (sharp)"));
        add(tree, left, style::caption("Clips"));
        let clip_list = add(tree, left, VBox::new().with_spacing(1.0));
        let r = add(tree, left, HBox::new().with_spacing(4.0));
        fields.push((
            add(
                tree,
                r,
                TextInput::new()
                    .with_placeholder("new clip")
                    .with_min_size(Vec2::new(120.0, ROW_H + 2.0)),
            ),
            SpriteField::NewClip,
        ));
        let add_clip = add(tree, r, small("Add"));
        let remove_clip = add(tree, left, small("Remove clip"));

        // Middle: the sheet.
        let sheet = add(
            tree,
            body,
            SheetView::new()
                .with_min_size(Vec2::new(160.0, 160.0))
                .expanding(),
        );

        // Right: the clip.
        let right = add(
            tree,
            body,
            VBox::new()
                .with_spacing(4.0)
                .with_min_size(Vec2::new(210.0, 0.0)),
        );
        add(tree, right, style::caption("Clip"));
        let r = field_row(tree, right, "Name");
        fields.push((input(tree, r, 136.0), SpriteField::ClipName));
        let r = field_row(tree, right, "FPS");
        fields.push((input(tree, r, 54.0), SpriteField::ClipFps));
        let looping = add(tree, right, small("Loop"));
        let r = field_row(tree, right, "Frames");
        fields.push((input(tree, r, 136.0), SpriteField::ClipFrames));
        let clear_frames = add(tree, right, small("Clear frames"));
        add(
            tree,
            right,
            Label::new("Click frames on the sheet to add them")
                .with_size(theme.font_size_small + 1.0)
                .with_color(theme.text_dim),
        );
        let preview = add(
            tree,
            right,
            FramePreview::new().with_min_size(Vec2::new(200.0, 160.0)),
        );
        let note = add(
            tree,
            column,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_color(theme.text_dim)
                .with_min_size(Vec2::new(0.0, ROW_H - 4.0)),
        );
        set_visible(tree, panel, false);
        let p = Self {
            name: "SpritePanel".into(),
            panel,
            title,
            undo,
            redo,
            save,
            close,
            fields,
            filter,
            clip_list,
            clips: Vec::new(),
            add_clip,
            remove_clip,
            looping,
            clear_frames,
            sheet,
            preview,
            note,
            shown: None,
        };
        p.place(tree, layout);
        p
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, layout.preview(), layout.window);
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.panel)
    }

    /// The field that sets `what`.
    pub fn field(&self, what: SpriteField) -> NodeId {
        self.fields
            .iter()
            .find(|(_, w)| *w == what)
            .map(|(f, _)| *f)
            .unwrap_or(self.panel)
    }

    fn field_texts(show: &SpriteShow) -> Vec<(SpriteField, String)> {
        let f = &show.frames;
        let clip = show.clip.and_then(|i| f.clips.get(i));
        vec![
            (SpriteField::Texture, f.texture.clone()),
            (SpriteField::FrameW, num(f.frame_size.x)),
            (SpriteField::FrameH, num(f.frame_size.y)),
            (SpriteField::Columns, f.columns.to_string()),
            (SpriteField::Spacing, num(f.spacing)),
            (SpriteField::Margin, num(f.margin)),
            (
                SpriteField::ClipName,
                clip.map(|c| c.name.clone()).unwrap_or_default(),
            ),
            (
                SpriteField::ClipFps,
                clip.map(|c| num(c.fps)).unwrap_or_default(),
            ),
            (
                SpriteField::ClipFrames,
                clip.map(|c| crate::sprites::frames_text(&c.frames))
                    .unwrap_or_default(),
            ),
        ]
    }

    pub fn sync(&mut self, ctx: &mut NodeContext, open: bool, show: Option<&SpriteShow>) {
        set_visible(ctx.tree(), self.panel, open);
        let Some(show) = show else { return };
        if self.shown.as_ref() == Some(show) {
            return;
        }
        let tree = ctx.tree();
        set_label(tree, self.title, show.title.as_str());
        set_label(tree, self.note, show.note.as_str());
        let before = self.shown.as_ref().map(Self::field_texts);
        for (i, (what, text)) in Self::field_texts(show).into_iter().enumerate() {
            if before.as_ref().is_some_and(|b| b[i].1 == text) {
                continue;
            }
            let id = self.field(what);
            if let Some(f) = node_mut::<TextInput>(tree, id) {
                f.set_text(text);
            }
        }
        let clip = show.clip.and_then(|i| show.frames.clips.get(i));
        for (id, on, enabled) in [
            (
                self.filter,
                show.frames.filter == ember_servers::TextureFilter::Nearest,
                true,
            ),
            (
                self.looping,
                clip.is_some_and(|c| c.looping),
                clip.is_some(),
            ),
            (self.undo, false, show.can_undo),
            (self.redo, false, show.can_redo),
            (self.remove_clip, false, clip.is_some()),
            (self.clear_frames, false, clip.is_some()),
        ] {
            if let Some(b) = node_mut::<Button>(tree, id) {
                b.set_selected(on);
                if b.is_disabled() == enabled {
                    b.set_disabled(!enabled);
                }
            }
        }
        if let Some(s) = node_mut::<SheetView>(tree, self.sheet) {
            s.texture = show.texture;
            s.frames = show.frames.clone();
            s.count = show.count;
            s.marked = clip.map(|c| c.frames.clone()).unwrap_or_default();
        }
        if let Some(p) = node_mut::<FramePreview>(tree, self.preview) {
            p.texture = show.texture.map(|(t, _)| t);
            p.frames = show.frames.clone();
            p.frame = show.preview_frame;
        }
        // The clip list, rebuilt when names or the selection changed.
        let names = |s: &SpriteShow| -> (Vec<String>, Option<usize>) {
            (
                s.frames.clips.iter().map(|c| c.name.clone()).collect(),
                s.clip,
            )
        };
        if self.shown.as_ref().map(names) != Some(names(show)) {
            for &(b, _) in &self.clips {
                ctx.despawn(b);
            }
            self.clips.clear();
            for (i, c) in show.frames.clips.iter().enumerate() {
                let b = ctx.spawn_child(
                    self.clip_list,
                    Button::new(format!("{}  ({} frames)", c.name, c.frames.len()))
                        .flat()
                        .with_selected(show.clip == Some(i))
                        .with_min_size(Vec2::new(0.0, ROW_H)),
                );
                self.clips.push((b, i));
            }
        }
        self.shown = Some(show.clone());
    }

    /// The command a click on `button` asks for, if it is ours.
    pub fn on_click(&self, button: NodeId, tree: &NodeTree) -> Option<EditorCommand> {
        use EditorCommand as C;
        if let Some(&(_, i)) = self.clips.iter().find(|(b, _)| *b == button) {
            return Some(C::SelectClip(i));
        }
        if button == self.add_clip {
            let name = tree
                .get_as::<TextInput>(self.field(SpriteField::NewClip))
                .map(|f| f.text().to_string())
                .unwrap_or_default();
            return Some(C::SpriteEdit(SpriteField::NewClip, name));
        }
        [
            (self.undo, C::UndoSprites),
            (self.redo, C::RedoSprites),
            (self.save, C::SaveSprites),
            (self.close, C::CloseSprites),
            (self.filter, C::ToggleSpriteFilter),
            (self.looping, C::ToggleClipLoop),
            (self.remove_clip, C::RemoveClip),
            (self.clear_frames, C::ClearClipFrames),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| c)
    }
}

/// A number as a field shows it: `32` for whole ones.
fn num(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

impl ember_scene::Node for SpritePanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let tree = ctx.tree();
            let command = tree
                .get_as::<SpritePanel>(me)
                .and_then(|p| p.on_click(ev.button, tree));
            if let Some(command) = command {
                ctx.emit(CommandRequested {
                    sender: me,
                    command,
                });
            }
        });
        ctx.connect::<TextSubmitted>(me, |ctx, ev| {
            let me = ctx.current_id();
            let what = ctx.tree().get_as::<SpritePanel>(me).and_then(|p| {
                p.fields
                    .iter()
                    .find(|(f, _)| *f == ev.input)
                    .map(|(_, w)| *w)
            });
            if let Some(what) = what {
                if what == SpriteField::NewClip
                    && let Some(f) = node_mut::<TextInput>(ctx.tree(), ev.input)
                {
                    f.set_text("");
                }
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::SpriteEdit(what, ev.text.clone()),
                });
            }
        });
        ctx.connect::<FramePicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = ctx
                .tree()
                .get_as::<SpritePanel>(me)
                .is_some_and(|p| p.sheet == ev.view);
            if ours {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::PickFrame(ev.frame),
                });
            }
        });
    }
}
