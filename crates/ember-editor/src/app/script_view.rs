//! The script view (v0.3 E5, ADR-075): Luau files edited in the
//! editor, over the preview area, behind the toolbar's Script tab.
//!
//! Since v0.5 (ADR-130) it also holds a game's notes and pictures, each
//! in a tab of the same row: a `.md` note reads rendered (headings,
//! lists, tables, callouts, its pictures; a link opens the note or file
//! it names), Edit shows its text to change and save, Read renders it
//! again; a `.png` shows fitted, the wheel zooms in whole steps, a drag
//! pans, a double click toggles its true size.
//!
//! One tab per open file (an unsaved one reads `name •`, × closes it),
//! a Find field, Save, Reload and "Open outside" (the system's editor
//! for `.luau`), the code in a [`TextEdit`], and the first error the
//! script's compile reports under it, its line underlined. The files
//! themselves are held by `EditorApp` (`scripts`); this panel shows
//! them and turns clicks into `CommandRequested`.

use super::help_view::{LinkPressed, PageView};
use super::image_view::{PixelImage, zoom_text};
use super::style::{self, CONTROL_H, ROW_H, space};
use super::{
    CommandRequested, EditorCommand, EditorLayout, add, is_shown, node_mut, pin_panel, set_label,
    set_visible,
};
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;

/// A tab's text: the file name, `•` while unsaved.
pub fn tab_text(path: &str, dirty: bool) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if dirty {
        format!("{name} •")
    } else {
        name.to_string()
    }
}

/// The widest a note's column reads (about 90 letters).
pub const NOTE_MAX_W: f32 = 760.0;

/// How the shown file is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DocView {
    /// Its text in the code editor (a script, a shader).
    #[default]
    Code,
    /// A note, rendered.
    Note,
    /// A note's text, to change.
    NoteText,
    /// A picture.
    Picture,
}

impl DocView {
    /// How `path` opens: a note rendered, a picture, else as code.
    pub fn of(path: &str, text: bool) -> Self {
        match crate::files::FileKind::of_name(path) {
            Some(crate::files::FileKind::Note) if text => Self::NoteText,
            Some(crate::files::FileKind::Note) => Self::Note,
            Some(crate::files::FileKind::Image) => Self::Picture,
            _ => Self::Code,
        }
    }
}

/// What the tab row shows: `(path, unsaved)` per open file, and the
/// current one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tabs {
    pub files: Vec<(String, bool)>,
    pub current: usize,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorScriptPanel"]
pub struct ScriptPanel {
    pub name: String,
    pub panel: NodeId,
    /// The row of file tabs, rebuilt when the open files change.
    pub tab_row: NodeId,
    /// `(tab button, close button)` per open file.
    pub tabs: Vec<(NodeId, NodeId)>,
    /// What each tab entry was spawned as.
    pub entries: Vec<NodeId>,
    pub find: NodeId,
    pub find_next: NodeId,
    pub save: NodeId,
    pub reload: NodeId,
    pub external: NodeId,
    pub editor: NodeId,
    pub error: NodeId,
    /// Edit (a note's text) or Read (rendered again).
    pub mode: NodeId,
    /// A picture's zoom: out, the zoom in words, in, fitted.
    pub zoom_out: NodeId,
    pub zoom_label: NodeId,
    pub zoom_in: NodeId,
    pub zoom_fit: NodeId,
    /// A note rendered: its scroll, its column, its page.
    pub note_scroll: NodeId,
    pub note_column: NodeId,
    pub note: NodeId,
    /// A picture: its ground and the picture.
    pub picture_box: NodeId,
    pub picture: NodeId,
    /// The tabs as last shown.
    pub shown: Tabs,
    pub view: DocView,
}

impl ScriptPanel {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let theme = style::theme();
        let panel = add(
            tree,
            ui_root,
            Panel::new()
                .with_background(style::palette().chrome)
                .with_border(1.0, Some(style::palette().line))
                .with_padding(Margins::new(space::SM, space::XS, space::SM, space::SM)),
        );
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(space::ROW_GAP)
                .collapsing_hidden()
                .with_anchors(Anchors::FULL_RECT),
        );
        let bar = add(
            tree,
            column,
            HBox::new()
                .with_spacing(space::INLINE_GAP)
                .collapsing_hidden(),
        );
        let tab_row = add(tree, bar, HBox::new().with_spacing(space::XXS).expanding());
        let find = add(
            tree,
            bar,
            TextInput::new()
                .with_placeholder("Find")
                .with_min_size(Vec2::new(120.0, CONTROL_H)),
        );
        let small = |text: &str| {
            Button::new(text)
                .flat()
                .with_min_size(Vec2::new(0.0, CONTROL_H))
        };
        let find_next = add(tree, bar, small("Next"));
        let zoom_out = add(tree, bar, small("−").with_tooltip("Zoom out"));
        let zoom_label = add(
            tree,
            bar,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_font(FontRole::Mono)
                .with_color(style::palette().text_secondary)
                .with_align(Alignment::Center)
                .with_min_size(Vec2::new(44.0, CONTROL_H)),
        );
        let zoom_in = add(tree, bar, small("+").with_tooltip("Zoom in"));
        let zoom_fit = add(
            tree,
            bar,
            small("Fit").with_tooltip("Show it whole (double-click: its true size)"),
        );
        let mode = add(
            tree,
            bar,
            small("Edit").with_tooltip("Edit the note's text (Read shows it rendered)"),
        );
        let save = add(tree, bar, small("Save").with_hint(style::command_key("S")));
        let reload = add(tree, bar, small("Reload"));
        let external = add(tree, bar, small("Open outside"));
        let editor = add(
            tree,
            column,
            TextEdit::new()
                .with_min_size(Vec2::new(0.0, 60.0))
                .expanding(),
        );
        // A note, rendered, in a column of reading width.
        let note_scroll = add(
            tree,
            column,
            ScrollContainer::new()
                .overlay_bar()
                .with_min_size(Vec2::new(0.0, 60.0))
                .expanding(),
        );
        let note_column = add(
            tree,
            note_scroll,
            VBox::new().with_padding(Margins::new(space::XL, space::LG, space::XL, space::XXL)),
        );
        let note = add(tree, note_column, PageView::new());
        // A picture on the scene view's ground.
        let picture_box = add(
            tree,
            column,
            Panel::new()
                .with_background(style::palette().scene_view)
                .with_border(1.0, Some(style::palette().line))
                .with_corner_radius(6.0)
                .with_min_size(Vec2::new(0.0, 60.0))
                .expanding(),
        );
        let picture = add(
            tree,
            picture_box,
            PixelImage::new()
                .with_pad(space::LG)
                .interactive()
                .with_anchors(Anchors::FULL_RECT),
        );
        let error = add(
            tree,
            column,
            Label::new("")
                .with_size(theme.font_size_small + 1.0)
                .with_color(style::palette().error)
                .with_ellipsis()
                .with_min_size(Vec2::new(0.0, ROW_H)),
        );
        set_visible(tree, panel, false);
        let view = Self {
            name: "ScriptPanel".into(),
            panel,
            tab_row,
            tabs: Vec::new(),
            entries: Vec::new(),
            find,
            find_next,
            save,
            reload,
            external,
            editor,
            error,
            mode,
            zoom_out,
            zoom_label,
            zoom_in,
            zoom_fit,
            note_scroll,
            note_column,
            note,
            picture_box,
            picture,
            shown: Tabs::default(),
            view: DocView::Code,
        };
        view.show_parts(tree, DocView::Code);
        view.place(tree, layout);
        view
    }

    /// Cover the preview.
    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        pin_panel(tree, self.panel, layout.preview(), layout.window);
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        is_shown(tree, self.panel)
    }

    /// Show the parts `view` uses (the code editor, the rendered note
    /// or the picture) and the bar's buttons it has.
    pub fn show_parts(&self, tree: &mut NodeTree, view: DocView) {
        let text = matches!(view, DocView::Code | DocView::NoteText);
        let picture = view == DocView::Picture;
        let note = matches!(view, DocView::Note | DocView::NoteText);
        set_visible(tree, self.editor, text);
        set_visible(tree, self.note_scroll, view == DocView::Note);
        set_visible(tree, self.picture_box, picture);
        set_visible(tree, self.error, view == DocView::Code);
        for id in [self.find, self.find_next] {
            set_visible(tree, id, text);
        }
        for id in [self.zoom_out, self.zoom_label, self.zoom_in, self.zoom_fit] {
            set_visible(tree, id, picture);
        }
        set_visible(tree, self.save, !picture);
        set_visible(tree, self.mode, note);
        if let Some(b) = node_mut::<Button>(tree, self.mode) {
            let words = if view == DocView::NoteText {
                "Read"
            } else {
                "Edit"
            };
            if b.text != words {
                b.set_text(words);
            }
        }
    }

    /// Each frame while shown: the note's column at reading width in
    /// the middle, what of it shows, the link under `pointer`; the
    /// picture's zoom in words.
    pub fn frame(&self, tree: &mut NodeTree, pointer: Vec2) {
        match self.view {
            DocView::Note => {
                let viewport = tree
                    .get_as::<ScrollContainer>(self.note_scroll)
                    .map(|s| s.rect())
                    .unwrap_or_default();
                if viewport.w <= 0.0 {
                    return;
                }
                let room = viewport.w - 2.0 * space::XL;
                let width = room.clamp(1.0, NOTE_MAX_W).floor();
                let side = ((viewport.w - width) / 2.0).floor();
                if let Some(c) = node_mut::<VBox>(tree, self.note_column)
                    && (c.padding.left - side).abs() > 0.5
                {
                    c.padding = Margins::new(side, space::LG, side, space::XXL);
                }
                let over = viewport.contains(pointer);
                if let Some(v) = node_mut::<PageView>(tree, self.note) {
                    v.width = width;
                    v.clip = viewport;
                    v.hover = over.then(|| v.link_at(pointer)).flatten();
                }
            }
            DocView::Picture => {
                let words = node_mut::<PixelImage>(tree, self.picture).map(|v| {
                    v.pointer = pointer;
                    if v.picture().is_none() {
                        String::new()
                    } else {
                        zoom_text(v.scale())
                    }
                });
                if let Some(words) = words {
                    set_label(tree, self.zoom_label, words);
                }
            }
            _ => {}
        }
    }

    /// Show or hide the view; with `tabs`, rebuild the tab row when the
    /// files or their unsaved marks changed; `error` under the code;
    /// the shown file as `view` shows it.
    pub fn show(
        &mut self,
        ctx: &mut NodeContext,
        open: bool,
        tabs: &Tabs,
        error: &str,
        view: DocView,
    ) {
        set_visible(ctx.tree(), self.panel, open);
        set_label(ctx.tree(), self.error, error);
        if view != self.view {
            self.view = view;
            self.show_parts(ctx.tree(), view);
        }
        if *tabs == self.shown {
            return;
        }
        for &e in &self.entries {
            ctx.despawn(e);
        }
        self.entries.clear();
        self.tabs.clear();
        for (i, (path, dirty)) in tabs.files.iter().enumerate() {
            let entry = ctx.spawn_child(self.tab_row, HBox::new());
            let tab = ctx.spawn_child(
                entry,
                Button::new(tab_text(path, *dirty))
                    .with_style(ButtonStyle::Tab)
                    .with_selected(i == tabs.current)
                    .with_min_size(Vec2::new(0.0, CONTROL_H)),
            );
            let close = ctx.spawn_child(
                entry,
                Button::new("×")
                    .flat()
                    .with_min_size(Vec2::new(space::XL, CONTROL_H)),
            );
            self.entries.push(entry);
            self.tabs.push((tab, close));
        }
        self.shown = tabs.clone();
    }

    /// The command a click on `button` asks for, if it is ours.
    pub fn on_click(&self, tree: &NodeTree, button: NodeId) -> Option<EditorCommand> {
        use EditorCommand as C;
        if let Some(i) = self.tabs.iter().position(|(t, _)| *t == button) {
            return Some(C::ScriptTab(i));
        }
        if let Some(i) = self.tabs.iter().position(|(_, c)| *c == button) {
            return Some(C::CloseScript(i));
        }
        if button == self.find_next {
            let text = tree
                .get_as::<TextInput>(self.find)
                .map(|f| f.text().to_string())
                .unwrap_or_default();
            return Some(C::FindInScript(text));
        }
        [
            (self.save, C::SaveScript),
            (self.reload, C::ReloadScript),
            (self.external, C::ExternalScript),
            (self.mode, C::ToggleNoteText),
        ]
        .into_iter()
        .find(|(b, _)| *b == button)
        .map(|(_, c)| c)
    }
}

impl ember_scene::Node for ScriptPanel {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            // The picture's zoom buttons act on it here.
            if let Some(v) = ctx.tree().get_as::<ScriptPanel>(me).cloned() {
                let step = if ev.button == v.zoom_in {
                    Some(1)
                } else if ev.button == v.zoom_out {
                    Some(-1)
                } else if ev.button == v.zoom_fit {
                    Some(0)
                } else {
                    None
                };
                if let Some(step) = step {
                    if let Some(p) = node_mut::<PixelImage>(ctx.tree(), v.picture) {
                        if step == 0 {
                            p.fit();
                        } else {
                            p.step(step);
                        }
                    }
                    return;
                }
            }
            let command = ctx
                .tree()
                .get_as::<ScriptPanel>(me)
                .cloned()
                .and_then(|v| v.on_click(ctx.tree(), ev.button));
            if let Some(command) = command {
                ctx.emit(CommandRequested {
                    sender: me,
                    command,
                });
            }
        });
        ctx.connect::<LinkPressed>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = ctx
                .tree()
                .get_as::<ScriptPanel>(me)
                .is_some_and(|v| v.note == ev.view);
            if ours {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::FollowNoteLink(ev.target.clone()),
                });
            }
        });
        ctx.connect::<TextSubmitted>(me, |ctx, ev| {
            let me = ctx.current_id();
            let ours = node_mut::<ScriptPanel>(ctx.tree(), me).is_some_and(|v| v.find == ev.input);
            if ours {
                ctx.emit(CommandRequested {
                    sender: me,
                    command: EditorCommand::FindInScript(ev.text.clone()),
                });
            }
        });
    }
}
