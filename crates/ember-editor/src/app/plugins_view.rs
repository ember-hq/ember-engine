//! The Plugins dialog (ADR-144), opened by File › Plugins…: the game's
//! plugins, and the ones a library folder has for it.
//!
//! ```text
//! ┌───────────┬──────────────────────────────────────────────────┐
//! │ ▣ Plugins │ In this game                                   × │
//! │ My Game   ├──────────────────────────────────────────────────┤
//! │           │ ┌──────────────────────────────────────────────┐ │
//! │ In this…  │ │ Dev Tool  1.0.0            [Remove]    (on)  │ │
//! │ Library   │ │ A menu of numbers and switches on F1.        │ │
//! │           │ ├──────────────────────────────────────────────┤ │
//! │           │ │ key                              [ f1      ] │ │
//! │           │ │ The key that opens the menu.                 │ │
//! │           │ └──────────────────────────────────────────────┘ │
//! │           ├──────────────────────────────────────────────────┤
//! │           │ ● Changes apply at once                 [Done]   │
//! └───────────┴──────────────────────────────────────────────────┘
//! ```
//!
//! **In this game** lists the folders under the game's `plugins/`: a
//! switch turns one on or off (`plugins.ron`), its settings show while
//! it is on, Update takes the library's newer version and Remove takes
//! it out of the game. **Library** lists what the library folders hold
//! (Add copies one into the game and turns it on) and the folders
//! themselves, which are the editor's settings, not the game's.
//!
//! **From a git address** (ADR-148): the Plugin library page takes an address,
//! and adds the plugin it holds, or lists them when there is a choice.
//! The first page asks the addresses for newer versions, and shows what
//! changed before one is taken. Git runs on a thread ([`Job`]) and the
//! footer says so; closing the dialog drops what it was asked.
//!
//! Every change is made at once and written whole
//! ([`crate::plugins`]); a copy that is replaced or removed goes to
//! the trash. The rows are made again from the [`Listing`] when it
//! changes shape (a plugin added, turned on, a folder added), not when
//! a setting's value does, so a field keeps the keyboard while typed in.

use super::dialog::{self, FIELD_H, FIELD_W, MIN_FIELD_W, PageSpec, SearchRow, Shell, ShellSpec};
use super::setting_row::SettingRow;
use super::style::{self, space};
use super::{CommandRequested, EditorCommand, EditorLayout, add, node_mut, set_visible};
use crate::icons::{Icon, IconSheet};
use crate::plugin_git::{self, Address, Checked, Offer, Update};
use crate::plugins::{Listing, Row, blocked};
use ember_assets::plugins::{PluginSetting, SettingValue};
use ember_macros::Node;
use ember_scene::{NodeContext, NodeId, NodeTree};
use ember_ui::prelude::*;
use glam::Vec2;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The dialog's pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginsPage {
    #[default]
    Game,
    Library,
}

impl PluginsPage {
    fn index(self) -> usize {
        match self {
            Self::Game => 0,
            Self::Library => 1,
        }
    }
}

/// A change asked in the dialog.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginChange {
    /// Turn a plugin of the game on or off.
    Enable(String, bool),
    /// Set one setting from what its control holds.
    Set {
        id: String,
        name: String,
        text: String,
    },
    /// Copy a plugin from its library into the game, or update the
    /// game's copy from it.
    Add(String),
    /// Take a plugin out of the game.
    Remove(String),
    /// A folder of plugins, as typed.
    AddLibrary(String),
    /// Forget the library folder at this place in the list.
    RemoveLibrary(usize),
    /// Get what the git address, as typed, holds.
    Look(String),
    /// Put the plugin an address holds, by its id, in the game.
    Take(String),
    /// Ask the addresses for newer versions.
    CheckUpdates,
    /// Take the newer version of a plugin, as it was shown.
    Update(String),
    /// Get again the plugin whose folder is gone.
    Restore(String),
    Close,
}

/// What the dialog shows, kept by the editor while it is open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PluginsState {
    pub open: bool,
    pub listing: Listing,
    /// The library folders, from the editor's settings.
    pub libraries: Vec<PathBuf>,
    /// The footer's words: what the last change did, or why it did not.
    pub note: String,
    /// What git is doing; empty when it is not.
    pub busy: String,
    /// What the last address holds, when there was a choice.
    pub offers: Vec<Offer>,
    /// The newer versions found, by plugin.
    pub updates: BTreeMap<String, Update>,
}

/// Git at work for the dialog: what was asked for which game, and where
/// the answer comes.
pub(super) struct Job {
    root: PathBuf,
    /// A node of the tree may be read by any thread, a receiver not.
    answer: Mutex<Receiver<Result<Got, String>>>,
}

/// What git brought.
enum Got {
    Offers(Vec<Offer>),
    Checked(Vec<Checked>),
    Missing(Vec<Offer>),
}

/// The controls of one of the game's plugins.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginRow {
    pub id: String,
    pub switch: NodeId,
    pub update: Option<NodeId>,
    /// Gets a folder that is gone again.
    pub restore: Option<NodeId>,
    pub remove: NodeId,
    pub settings: Vec<SettingControl>,
}

/// One setting's control.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingControl {
    pub name: String,
    pub control: NodeId,
    /// A segmented control's choices; empty for a switch or a field.
    pub choices: Vec<String>,
}

#[derive(Node, Clone, Debug)]
#[class_name = "EditorPluginsDialog"]
pub struct PluginsDialog {
    pub name: String,
    pub shell: Shell,
    /// The columns the listing's rows are made in.
    pub game_list: NodeId,
    pub available_list: NodeId,
    pub folders_list: NodeId,
    /// The path typed for a new library folder, and its button.
    pub folder_field: NodeId,
    pub add_folder: NodeId,
    /// The git address typed, and its button.
    pub address_field: NodeId,
    pub add_address: NodeId,
    /// What the address holds, when there is a choice: each one's id and
    /// its Add button.
    pub offers: Vec<(String, Option<NodeId>)>,
    offers_list: NodeId,
    /// Check for updates, when a plugin came from an address.
    pub check: Option<NodeId>,
    /// The newer versions found, under that button: each plugin's id
    /// and the button that takes it.
    pub updates: Vec<(String, NodeId)>,
    /// The game's plugins, as shown.
    pub rows: Vec<PluginRow>,
    /// The library's plugins: their id and their Add or Update button
    /// (none for one the game has, up to date).
    pub available: Vec<(String, Option<NodeId>)>,
    /// Each library folder's Remove button.
    pub folders: Vec<NodeId>,
    /// What was made from the listing, despawned when it changes.
    made: Vec<NodeId>,
    /// The shell's own rows; the listing's come after them.
    fixed_rows: usize,
    /// What the rows were made from, the settings' values left out.
    shown: Option<Shape>,
    /// The rows were just made: the search is applied to them again.
    refilter: bool,
    /// The width the rows wrap their words to.
    row_w: f32,
    /// What is typed in a setting's field and not yet kept: the field,
    /// and the change it asks. Return keeps it, and so does anything
    /// else done in the dialog but Escape: a half-typed number is never
    /// written.
    pending: Option<(NodeId, PluginChange)>,
    pub page: PluginsPage,
}

pub(super) fn pages() -> [PageSpec; 2] {
    [
        PageSpec {
            label: "Plugins",
            icon: Icon::Layers,
            hint: "What the game's plugins folder holds",
            ready: true,
        },
        PageSpec {
            label: "Plugin library",
            icon: Icon::Folder,
            hint: "Plugins to add, from your folders or a git address",
            ready: true,
        },
    ]
}

/// What decides which rows there are.
#[derive(Debug, Clone, PartialEq)]
struct Shape {
    listing: Listing,
    libraries: Vec<PathBuf>,
    offers: Vec<Offer>,
    updates: BTreeMap<String, Update>,
}

/// `listing` with every value a game set left out: what the rows are
/// made from.
fn shape(listing: &Listing) -> Listing {
    let mut l = listing.clone();
    for r in &mut l.rows {
        r.settings.clear();
    }
    l
}

/// "Kit  1.2.0", or the folder's name while its file does not read.
fn title_of(row: &Row) -> String {
    match &row.manifest {
        Ok(m) => format!("{}  {}", m.name, m.version),
        Err(_) => row.id.clone(),
    }
}

/// What is said under a plugin's name.
fn description_of(row: &Row) -> String {
    let mut parts: Vec<String> = Vec::new();
    match &row.manifest {
        Ok(m) => {
            if !m.description.is_empty() {
                parts.push(sentence(&m.description));
            }
            if !m.ships {
                parts.push("For making the game: no export takes it.".into());
            }
        }
        Err(e) if row.lost => parts.push(format!(
            "{} Turn it off, remove it, or put its folder back.",
            sentence(&capital(e))
        )),
        Err(e) => parts.push(format!("Its plugin.ron does not read: {}", sentence(e))),
    }
    if let Some(why) = &row.blocked {
        parts.push(why.clone());
    }
    if let Some(source) = &row.source {
        parts.push(format!("From {}.", source.words()));
    }
    parts.join(" ")
}

/// What is said under a newer version's title.
fn update_words(update: &Update) -> String {
    let mut parts = vec![format!("This game has {}.", update.have)];
    if let Some(why) = update.offer.manifest.as_ref().ok().and_then(blocked) {
        parts.push(why);
    }
    if let Some(warning) = update.warning() {
        parts.push(format!(
            "{warning} Updating replaces it; its copy goes to the trash."
        ));
    }
    parts.join(" ")
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// `text` ending as a sentence does.
fn sentence(text: &str) -> String {
    let t = text.trim();
    if t.is_empty() || t.ends_with(['.', '!', '?']) {
        t.to_string()
    } else {
        format!("{t}.")
    }
}

/// A setting's name as a row reads it: `menu_key` is "Menu key".
fn setting_title(name: &str) -> String {
    let words = name.replace(['_', '-'], " ");
    let mut letters = words.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => name.to_string(),
    }
}

/// What is said under a setting's name: its description and the
/// numbers it takes.
fn setting_words(s: &PluginSetting) -> String {
    let mut parts = Vec::new();
    if !s.description.is_empty() {
        parts.push(sentence(&s.description));
    }
    match (s.min, s.max) {
        (Some(a), Some(b)) => parts.push(format!("From {a} to {b}.")),
        (Some(a), None) => parts.push(format!("{a} or more.")),
        (None, Some(b)) => parts.push(format!("{b} or less.")),
        (None, None) => {}
    }
    parts.join(" ")
}

/// Where a row goes: its card (the panel and the column of its rows),
/// the page the card is on, and the section title above it, if any.
#[derive(Debug, Clone, Copy)]
struct In {
    card: (NodeId, NodeId),
    page: usize,
    section: Option<NodeId>,
}

/// A control centred in the height of a row's box.
fn centred(ctx: &mut NodeContext, row: NodeId, control: impl ember_scene::Node) -> NodeId {
    let col = ctx.spawn_child(row, VBox::new());
    ctx.spawn_child(col, Panel::transparent().expanding());
    let id = ctx.spawn_child(col, control);
    ctx.spawn_child(col, Panel::transparent().expanding());
    id
}

impl PluginsDialog {
    pub fn build(tree: &mut NodeTree, ui_root: NodeId, layout: &EditorLayout) -> Self {
        let specs = pages();
        let mut shell = Shell::build_in(
            tree,
            ui_root,
            ShellSpec {
                title: "Plugins",
                subtitle: "",
                icon: Icon::Layers,
                pages: &specs,
                footnote: "A plugin is a folder in the game's plugins folder. plugins.ron keeps which are on.",
                primary: "Done",
            },
            Some(dialog::Window::Plugins),
        );
        // Nothing to cancel: each change is made when asked.
        set_visible(tree, shell.cancel, false);
        let column = || VBox::new().with_spacing(0.0).collapsing_hidden();
        let game_list = add(tree, shell.pages[0], column());
        let available_list = add(tree, shell.pages[1], column());
        let sec = shell.section(tree, 1, "From a git address");
        let card = shell.card(tree, 1, Some(sec));
        let row = shell.row(
            tree,
            &card,
            "Add from an address",
            "A git repository that holds plugins, or the page of one of its folders. Add only plugins you trust: one can change your scenes.",
            false,
        );
        let address_field = dialog::text_field(tree, row, "https://github.com/…");
        let add_address = add(tree, row, dialog::ghost("Add"));
        let offers_list = add(tree, shell.pages[1], column());
        let sec = shell.section(tree, 1, "Library folders");
        let card = shell.card(tree, 1, Some(sec));
        let row = shell.row(
            tree,
            &card,
            "Add a folder",
            "A folder that holds plugin folders. It is kept in your editor settings, so every game finds it.",
            false,
        );
        let folder_field = dialog::text_field(tree, row, "~/ember-plugins");
        let add_folder = add(tree, row, dialog::ghost("Add"));
        shell.gap(tree, 1, space::MD);
        let folders_list = add(tree, shell.pages[1], column());
        let fixed_rows = shell.rows.len();
        let panel = Self {
            name: "PluginsDialog".into(),
            shell,
            game_list,
            available_list,
            folders_list,
            folder_field,
            add_folder,
            address_field,
            add_address,
            offers: Vec::new(),
            offers_list,
            check: None,
            updates: Vec::new(),
            rows: Vec::new(),
            available: Vec::new(),
            folders: Vec::new(),
            made: Vec::new(),
            fixed_rows,
            shown: None,
            refilter: false,
            row_w: 0.0,
            pending: None,
            page: PluginsPage::Game,
        };
        panel.place(tree, layout);
        panel
    }

    pub fn place(&self, tree: &mut NodeTree, layout: &EditorLayout) {
        self.shell.place(tree, layout.window);
    }

    pub fn is_open(&self, tree: &NodeTree) -> bool {
        self.shell.is_open(tree)
    }

    /// Show it on `page` for the game named `game`; the rows are made
    /// again by the next [`sync`](Self::sync).
    pub fn open(&mut self, tree: &mut NodeTree, page: PluginsPage, game: &str) {
        super::set_label(tree, self.shell.subtitle, game);
        self.shell.open(tree, page.index());
        self.page = page;
        self.shown = None;
        self.pending = None;
        for field in [self.folder_field, self.address_field] {
            if let Some(f) = node_mut::<TextInput>(tree, field) {
                f.set_text("");
            }
        }
    }

    pub fn close(&self, tree: &mut NodeTree) {
        self.shell.close(tree);
    }

    pub fn set_icons(&mut self, tree: &mut NodeTree, sheet: IconSheet) {
        self.shell.set_icons(tree, sheet);
    }

    /// Show `s`: the footer, the switches, and the rows again when the
    /// listing changed shape.
    pub fn sync(&mut self, ctx: &mut NodeContext, s: &PluginsState, window: Vec2) {
        let tree = ctx.tree();
        if std::mem::take(&mut self.refilter) {
            let query = self.shell.query.clone();
            let page = self.shell.page;
            self.shell.filter(tree, &query);
            if query.is_empty() {
                self.shell.show_page(tree, page);
            }
        }
        let note = if !s.busy.is_empty() {
            &s.busy
        } else if s.note.is_empty() {
            "Changes apply at once"
        } else {
            &s.note
        };
        self.shell.set_footer(tree, false, note);
        let row_w = Shell::content_width(Shell::rect_for(window).w);
        let now = Shape {
            listing: shape(&s.listing),
            libraries: s.libraries.clone(),
            offers: s.offers.clone(),
            updates: s.updates.clone(),
        };
        // One thing at a time is asked of git.
        let busy = !s.busy.is_empty();
        let ask = |d: &Self| {
            let rows = d.rows.iter().filter_map(|r| r.restore);
            let ids: Vec<NodeId> = rows.chain(d.check).chain([d.add_address]).collect();
            ids
        };
        for id in ask(self) {
            if let Some(b) = node_mut::<Button>(tree, id)
                && b.is_disabled() != busy
            {
                b.set_disabled(busy);
            }
        }
        if self.shown.as_ref() == Some(&now) && self.row_w == row_w {
            // A change that was refused puts its control back: a
            // plugin's switch, and a setting's switch or field (but not
            // the field being typed in).
            let typing = self.pending.as_ref().map(|(field, _)| *field);
            for r in &self.rows {
                let row = s.listing.get(&r.id);
                let on = row.is_some_and(|row| row.enabled);
                if let Some(sw) = node_mut::<Switch>(tree, r.switch)
                    && sw.is_on() != on
                {
                    sw.set_on(on);
                }
                for c in &r.settings {
                    let Some(value) = row.and_then(|row| row.value(&c.name)) else {
                        continue;
                    };
                    if let SettingValue::Bool(on) = value {
                        if let Some(sw) = node_mut::<Switch>(tree, c.control)
                            && sw.is_on() != on
                        {
                            sw.set_on(on);
                        }
                    } else if typing != Some(c.control)
                        && let Some(field) = node_mut::<TextInput>(tree, c.control)
                        && field.text() != value.to_string()
                    {
                        field.set_text(value.to_string());
                    }
                }
            }
            return;
        }
        self.row_w = row_w;
        // The fields are made again from what is kept.
        self.pending = None;
        self.rebuild(ctx, s);
        self.shown = Some(now);
        self.refilter = true;
    }

    /// A card on `parent`: its panel and the column its rows go in.
    fn card(&mut self, ctx: &mut NodeContext, parent: NodeId) -> (NodeId, NodeId) {
        let p = style::palette();
        let panel = ctx.spawn_child(
            parent,
            Panel::new()
                .with_background(p.card)
                .with_border(1.0, Some(p.line))
                .with_corner_radius(10.0),
        );
        let list = ctx.spawn_child(
            panel,
            VBox::new()
                .with_spacing(0.0)
                .with_anchors(Anchors::FULL_RECT)
                .collapsing_hidden(),
        );
        self.made.push(panel);
        (panel, list)
    }

    fn gap(&mut self, ctx: &mut NodeContext, parent: NodeId, h: f32) {
        let id = ctx.spawn_child(
            parent,
            Panel::transparent().with_min_size(Vec2::new(0.0, h)),
        );
        self.made.push(id);
    }

    /// A section's title, as [`Shell::section`] draws one.
    fn section(&mut self, ctx: &mut NodeContext, parent: NodeId, text: &str) -> NodeId {
        let col = ctx.spawn_child(
            parent,
            VBox::new().with_padding(Margins::new(space::XXS, space::XL, 0.0, space::SM)),
        );
        ctx.spawn_child(col, Label::new(text).with_role(TextRole::Section));
        self.made.push(col);
        col
    }

    /// A line of plain words where a list has nothing to show.
    fn words(&mut self, ctx: &mut NodeContext, parent: NodeId, text: &str) {
        let p = style::palette();
        let width = (self.row_w / 7.0).max(24.0) as usize;
        let col = ctx.spawn_child(
            parent,
            VBox::new()
                .with_spacing(space::XXS)
                .with_padding(Margins::new(space::XXS, space::LG, 0.0, space::SM)),
        );
        for line in dialog::wrap(text, width) {
            ctx.spawn_child(col, Label::new(line).with_color(p.text_muted));
        }
        self.made.push(col);
    }

    /// A row in the card `at`: `title` over `description`, and the box
    /// its controls go in (returned). The search finds it by its words.
    fn row(
        &mut self,
        ctx: &mut NodeContext,
        at: In,
        title: &str,
        description: &str,
        first: bool,
    ) -> NodeId {
        let In {
            card,
            page,
            section,
        } = at;
        let p = style::palette();
        let line = (!first).then(|| {
            ctx.spawn_child(
                card.1,
                Panel::new()
                    .with_background(p.line)
                    .with_border(0.0, None)
                    .with_min_size(Vec2::new(0.0, 1.0)),
            )
        });
        let mut setting = SettingRow::new(title, description);
        setting.width = self.row_w;
        let row = ctx.spawn_child(card.1, setting);
        let control = ctx.spawn_child(row, HBox::new().with_spacing(space::SM));
        self.shell.rows.push(SearchRow {
            page,
            row,
            line,
            card: card.0,
            section,
            words: format!("{title} {description}").to_lowercase(),
        });
        control
    }

    fn rebuild(&mut self, ctx: &mut NodeContext, s: &PluginsState) {
        for id in std::mem::take(&mut self.made) {
            ctx.despawn(id);
        }
        self.rows.clear();
        self.available.clear();
        self.folders.clear();
        self.offers.clear();
        self.check = None;
        self.updates.clear();
        self.shell.rows.truncate(self.fixed_rows);
        let p = style::palette();
        // While plugins.ron does not read nothing is changed.
        let locked = s.listing.broken.is_some();

        // --- In this game ---
        let list = self.game_list;
        self.gap(ctx, list, space::LG);
        if let Some(why) = &s.listing.broken {
            let card = self.card(ctx, list);
            self.row(
                ctx,
                In { card, page: 0, section: None },
                "plugins.ron does not read",
                &format!(
                    "{} Until it is fixed the game starts with no plugin, and nothing here changes it.",
                    sentence(why)
                ),
                true,
            );
            self.gap(ctx, list, space::MD);
        }
        if let Some(why) = &s.listing.broken_lock {
            let card = self.card(ctx, list);
            self.row(
                ctx,
                In { card, page: 0, section: None },
                "plugins.lock does not read",
                &format!(
                    "{} The game runs all the same. Until it is fixed no plugin is added, updated or removed.",
                    sentence(why)
                ),
                true,
            );
            self.gap(ctx, list, space::MD);
        }
        let mine: Vec<&Row> = s.listing.rows.iter().filter(|r| r.installed).collect();
        if mine.iter().any(|r| r.source.is_some() && !r.lost) {
            let card = self.card(ctx, list);
            let control = self.row(
                ctx,
                In {
                    card,
                    page: 0,
                    section: None,
                },
                "Plugins from a git address",
                "Asks each address for a newer version. Nothing is taken until you say so.",
                true,
            );
            self.check = Some(centred(ctx, control, dialog::ghost("Check for updates")));
            for (id, update) in &s.updates {
                let button = self.update_rows(ctx, card, update, locked);
                self.updates.push((id.clone(), button));
            }
            self.gap(ctx, list, space::MD);
        }
        if mine.is_empty() {
            self.words(
                ctx,
                list,
                "This game has no plugins yet. The Plugin library page adds one; or make a folder with a plugin.ron in the game's plugins folder.",
            );
        }
        for (i, row) in mine.into_iter().enumerate() {
            if i > 0 {
                self.gap(ctx, list, space::MD);
            }
            let card = self.card(ctx, list);
            let head = self.row(
                ctx,
                In {
                    card,
                    page: 0,
                    section: None,
                },
                &title_of(row),
                &description_of(row),
                true,
            );
            let update = row.update.as_ref().map(|version| {
                let mut b = dialog::ghost(&format!("Update to {version}")).with_tooltip(
                    "Takes the library's copy; the one it replaces goes to the trash",
                );
                if locked {
                    b = b.disabled();
                }
                centred(ctx, head, b)
            });
            let restore = (row.lost && row.source.is_some()).then(|| {
                let b = dialog::ghost("Restore")
                    .with_tooltip("Gets the same commit from its address again");
                centred(ctx, head, b)
            });
            let remove = centred(
                ctx,
                head,
                dialog::ghost("Remove").with_tooltip("Its folder goes to the trash"),
            );
            // Turning off is always there: a plugin whose file does
            // not read stops the game while it is on.
            let cannot =
                locked || (!row.enabled && (row.manifest.is_err() || row.blocked.is_some()));
            let mut sw = Switch::new(row.enabled).with_min_size(ember_ui::widgets::SWITCH_SIZE);
            if cannot {
                sw.set_disabled(true);
            }
            let switch = centred(ctx, head, sw);
            let mut settings = Vec::new();
            if let (true, Ok(manifest)) = (row.enabled, &row.manifest) {
                for setting in &manifest.settings {
                    let value = row
                        .value(&setting.name)
                        .unwrap_or_else(|| setting.default.clone());
                    let control = self.row(
                        ctx,
                        In {
                            card,
                            page: 0,
                            section: None,
                        },
                        &setting_title(&setting.name),
                        &setting_words(setting),
                        false,
                    );
                    let (control, choices) = match &value {
                        SettingValue::Bool(on) => {
                            let mut sw =
                                Switch::new(*on).with_min_size(ember_ui::widgets::SWITCH_SIZE);
                            sw.set_disabled(locked);
                            (ctx.spawn_child(control, sw), Vec::new())
                        }
                        SettingValue::Text(text) if !setting.choices.is_empty() => {
                            let at = setting.choices.iter().position(|c| c == text).unwrap_or(0);
                            let seg = Segmented::new(setting.choices.clone(), at)
                                .with_min_size(Vec2::new(0.0, FIELD_H));
                            (ctx.spawn_child(control, seg), setting.choices.clone())
                        }
                        other => {
                            let number = !matches!(other, SettingValue::Text(_));
                            let w = if number { MIN_FIELD_W } else { FIELD_W };
                            let mut field = TextInput::new()
                                .with_text(other.to_string())
                                .with_min_size(Vec2::new(w, FIELD_H));
                            field.set_disabled(locked);
                            (ctx.spawn_child(control, field), Vec::new())
                        }
                    };
                    settings.push(SettingControl {
                        name: setting.name.clone(),
                        control,
                        choices,
                    });
                }
            }
            self.rows.push(PluginRow {
                id: row.id.clone(),
                switch,
                update,
                restore,
                remove,
                settings,
            });
        }

        // --- Library: what the folders hold ---
        let list = self.available_list;
        let section = self.section(ctx, list, "Available");
        let shelf: Vec<&Row> = s
            .listing
            .rows
            .iter()
            .filter(|r| r.library.is_some())
            .collect();
        if shelf.is_empty() {
            self.words(
                ctx,
                list,
                if s.libraries.is_empty() {
                    "No library folder yet. Add one below: each plugin in it is a folder with a plugin.ron."
                } else {
                    "Your library folders hold no plugin: each one is a folder with a plugin.ron."
                },
            );
        } else {
            let card = self.card(ctx, list);
            for (i, row) in shelf.into_iter().enumerate() {
                // The library's version: what Add or Update would bring.
                let title = match (&row.manifest, &row.update) {
                    (Ok(m), Some(version)) => format!("{}  {version}", m.name),
                    _ => title_of(row),
                };
                let control = self.row(
                    ctx,
                    In {
                        card,
                        page: 1,
                        section: Some(section),
                    },
                    &title,
                    &description_of(row),
                    i == 0,
                );
                let cannot = locked || row.manifest.is_err() || row.blocked.is_some();
                let button = match (row.installed && !row.lost, &row.update) {
                    (true, None) => {
                        ctx.spawn_child(
                            control,
                            Label::new("In this game")
                                .with_color(p.text_muted)
                                .with_min_size(Vec2::new(0.0, FIELD_H)),
                        );
                        None
                    }
                    (installed, update) => {
                        let mut b = match update {
                            Some(_) if installed => dialog::ghost("Update").with_tooltip(
                                "The game takes this copy; the one it replaces goes to the trash",
                            ),
                            _ => dialog::ghost("Add")
                                .with_tooltip("Copies it into the game and turns it on"),
                        };
                        if cannot {
                            b = b.disabled();
                        }
                        Some(ctx.spawn_child(control, b))
                    }
                };
                self.available.push((row.id.clone(), button));
            }
        }

        // --- Library: what the address holds ---
        if !s.offers.is_empty() {
            let list = self.offers_list;
            self.gap(ctx, list, space::MD);
            let card = self.card(ctx, list);
            for (i, offer) in s.offers.iter().enumerate() {
                let have = s.listing.get(&offer.id).filter(|r| r.installed && !r.lost);
                let why = offer.manifest.as_ref().ok().and_then(blocked);
                let same = have.is_some_and(|r| r.source.as_ref() == Some(&offer.source));
                let (title, mut words) = match &offer.manifest {
                    Ok(m) => (
                        format!("{}  {}", m.name, m.version),
                        sentence(&m.description),
                    ),
                    Err(e) => (
                        offer.id.clone(),
                        format!("Its plugin.ron does not read: {}", sentence(e)),
                    ),
                };
                let more = [
                    why.clone(),
                    have.filter(|_| !same).map(|r| {
                        let version = r.manifest.as_ref().map_or("another", |m| &m.version);
                        format!("This game has {version}; its copy would go to the trash.")
                    }),
                ];
                for part in more.into_iter().flatten() {
                    words = format!("{words} {part}").trim().to_string();
                }
                let control = self.row(
                    ctx,
                    In {
                        card,
                        page: 1,
                        section: None,
                    },
                    &title,
                    &words,
                    i == 0,
                );
                let button = if same {
                    ctx.spawn_child(
                        control,
                        Label::new("In this game")
                            .with_color(p.text_muted)
                            .with_min_size(Vec2::new(0.0, FIELD_H)),
                    );
                    None
                } else {
                    let mut b = dialog::ghost(if have.is_some() { "Replace" } else { "Add" });
                    if locked || why.is_some() || offer.manifest.is_err() {
                        b = b.disabled();
                    }
                    Some(ctx.spawn_child(control, b))
                };
                self.offers.push((offer.id.clone(), button));
            }
        }

        // --- Library: the folders ---
        if !s.libraries.is_empty() {
            let list = self.folders_list;
            let card = self.card(ctx, list);
            for (i, dir) in s.libraries.iter().enumerate() {
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| dir.display().to_string());
                let words = if dir.is_dir() {
                    let n = ember_assets::plugins::find_plugins(dir).len();
                    let plugins = if n == 1 { "plugin" } else { "plugins" };
                    format!("{}  ·  {n} {plugins}", folder_words(dir))
                } else {
                    format!("{}  ·  this folder is not there", folder_words(dir))
                };
                let control = self.row(
                    ctx,
                    In {
                        card,
                        page: 1,
                        section: None,
                    },
                    &name,
                    &words,
                    i == 0,
                );
                let remove = ctx.spawn_child(
                    control,
                    dialog::ghost("Forget").with_tooltip(
                        "The editor stops looking in it; the folder and the games are left alone",
                    ),
                );
                self.folders.push(remove);
            }
        }
    }

    /// A plugin's newer version: what changed in it, and the button that
    /// takes it (returned).
    fn update_rows(
        &mut self,
        ctx: &mut NodeContext,
        card: (NodeId, NodeId),
        update: &Update,
        locked: bool,
    ) -> NodeId {
        let at = In {
            card,
            page: 0,
            section: None,
        };
        let title = format!("{} {} is out", update.offer.name(), update.version());
        let words = update_words(update);
        let control = self.row(ctx, at, &title, &words, false);
        let mut b = dialog::ghost(&format!("Update to {}", update.version()));
        if locked || update.offer.manifest.as_ref().is_ok_and(|m| !m.runs_here()) {
            b = b.disabled();
        }
        let button = centred(ctx, control, b);
        let p = style::palette();
        let col = ctx.spawn_child(
            card.1,
            VBox::new()
                .with_spacing(space::XXS)
                .with_padding(Margins::new(space::LG, 0.0, space::LG, space::MD)),
        );
        for line in update.change_lines() {
            ctx.spawn_child(
                col,
                Label::new(format!("•  {line}"))
                    .with_ellipsis()
                    .with_color(p.text_secondary),
            );
        }
        // The search shows and hides the lines with their version.
        self.shell.rows.push(SearchRow {
            page: 0,
            row: col,
            line: None,
            card: card.0,
            section: None,
            words: format!("{title} {words}").to_lowercase(),
        });
        button
    }

    /// What a click on `button` asks.
    fn on_click(&mut self, tree: &mut NodeTree, button: NodeId) -> Option<EditorCommand> {
        if let Some(open) = self.shell.link(button) {
            return Some(open);
        }
        if let Some(action) = self.shell.click(button) {
            return match action {
                dialog::ShellAction::Page(i) => {
                    self.shell.show_page(tree, i);
                    self.page = if i == 1 {
                        PluginsPage::Library
                    } else {
                        PluginsPage::Game
                    };
                    None
                }
                dialog::ShellAction::Close
                | dialog::ShellAction::Cancel
                | dialog::ShellAction::Primary => Some(PluginChange::Close),
            }
            .map(EditorCommand::Plugin);
        }
        let change = if button == self.add_folder {
            let text = tree
                .get_as::<TextInput>(self.folder_field)
                .map(|f| f.text().trim().to_string())
                .unwrap_or_default();
            PluginChange::AddLibrary(text)
        } else if button == self.add_address {
            let text = tree
                .get_as::<TextInput>(self.address_field)
                .map(|f| f.text().trim().to_string())
                .unwrap_or_default();
            PluginChange::Look(text)
        } else if Some(button) == self.check {
            PluginChange::CheckUpdates
        } else if let Some((id, _)) = self.offers.iter().find(|(_, b)| *b == Some(button)) {
            PluginChange::Take(id.clone())
        } else if let Some((id, _)) = self.updates.iter().find(|(_, b)| *b == button) {
            PluginChange::Update(id.clone())
        } else if let Some(r) = self.rows.iter().find(|r| r.restore == Some(button)) {
            PluginChange::Restore(r.id.clone())
        } else if let Some(i) = self.folders.iter().position(|&b| b == button) {
            PluginChange::RemoveLibrary(i)
        } else if let Some((id, _)) = self.available.iter().find(|(_, b)| *b == Some(button)) {
            PluginChange::Add(id.clone())
        } else if let Some(r) = self.rows.iter().find(|r| r.update == Some(button)) {
            PluginChange::Add(r.id.clone())
        } else {
            let r = self.rows.iter().find(|r| r.remove == button)?;
            PluginChange::Remove(r.id.clone())
        };
        Some(EditorCommand::Plugin(change))
    }

    /// The setting `control` is for: its plugin and itself.
    fn setting_of(&self, control: NodeId) -> Option<(&PluginRow, &SettingControl)> {
        self.rows
            .iter()
            .find_map(|r| Some((r, r.settings.iter().find(|s| s.control == control)?)))
    }

    fn on_toggle(&self, switch: NodeId, on: bool) -> Option<EditorCommand> {
        let change = if let Some(r) = self.rows.iter().find(|r| r.switch == switch) {
            PluginChange::Enable(r.id.clone(), on)
        } else {
            let (r, s) = self.setting_of(switch)?;
            PluginChange::Set {
                id: r.id.clone(),
                name: s.name.clone(),
                text: on.to_string(),
            }
        };
        Some(EditorCommand::Plugin(change))
    }

    /// A field's text or a picked choice, as the setting's new value.
    fn on_value(&self, control: NodeId, text: Option<&str>, index: usize) -> Option<EditorCommand> {
        let (r, s) = self.setting_of(control)?;
        let text = match text {
            Some(t) => t.to_string(),
            None => s.choices.get(index)?.clone(),
        };
        Some(EditorCommand::Plugin(PluginChange::Set {
            id: r.id.clone(),
            name: s.name.clone(),
            text,
        }))
    }
}

/// A library folder's path for its row: the home folder as `~`.
fn folder_words(dir: &Path) -> String {
    super::start::short_path(dir, super::start::PATH_CHARS)
}

fn emit(ctx: &mut NodeContext, command: Option<EditorCommand>) {
    if let Some(command) = command {
        let me = ctx.current_id();
        ctx.emit(CommandRequested {
            sender: me,
            command,
        });
    }
}

impl ember_scene::Node for PluginsDialog {
    fn ready(&mut self, ctx: &mut NodeContext) {
        let me = ctx.current_id();
        ctx.connect::<ButtonClicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut panel) = ctx.tree().get_as::<PluginsDialog>(me).cloned() else {
                return;
            };
            let command = panel.on_click(ctx.tree(), ev.button);
            if let Some(slot) = node_mut::<PluginsDialog>(ctx.tree(), me) {
                *slot = panel;
            }
            emit(ctx, command);
        });
        ctx.connect::<Toggled>(me, |ctx, ev| {
            let me = ctx.current_id();
            let command = ctx
                .tree()
                .get_as::<PluginsDialog>(me)
                .and_then(|p| p.on_toggle(ev.switch, ev.on));
            emit(ctx, command);
        });
        ctx.connect::<SegmentPicked>(me, |ctx, ev| {
            let me = ctx.current_id();
            let command = ctx
                .tree()
                .get_as::<PluginsDialog>(me)
                .and_then(|p| p.on_value(ev.control, None, ev.index));
            emit(ctx, command);
        });
        ctx.connect::<TextChanged>(me, |ctx, ev| {
            let me = ctx.current_id();
            let Some(mut panel) = ctx.tree().get_as::<PluginsDialog>(me).cloned() else {
                return;
            };
            if ev.input != panel.shell.search {
                // Kept when Return is pressed or something else is
                // done, not at each key. What was typed in another
                // field before this one is kept now.
                let before = panel.pending.take().filter(|(field, _)| *field != ev.input);
                panel.pending = panel
                    .on_value(ev.input, Some(&ev.text), 0)
                    .and_then(|command| match command {
                        EditorCommand::Plugin(change) => Some((ev.input, change)),
                        _ => None,
                    });
                if let Some(slot) = node_mut::<PluginsDialog>(ctx.tree(), me) {
                    *slot = panel;
                }
                emit(ctx, before.map(|(_, change)| EditorCommand::Plugin(change)));
                return;
            }
            panel.shell.filter(ctx.tree(), &ev.text);
            panel.page = if panel.shell.page == 1 {
                PluginsPage::Library
            } else {
                PluginsPage::Game
            };
            if let Some(slot) = node_mut::<PluginsDialog>(ctx.tree(), me) {
                *slot = panel;
            }
        });
        ctx.connect::<TextSubmitted>(me, |ctx, ev| {
            let me = ctx.current_id();
            let text = ev.text.trim().to_string();
            let ours = ctx.tree().get_as::<PluginsDialog>(me).and_then(|p| {
                if p.folder_field == ev.input {
                    Some(PluginChange::AddLibrary(text))
                } else if p.address_field == ev.input {
                    Some(PluginChange::Look(text))
                } else {
                    None
                }
            });
            if ours.is_some() {
                emit(ctx, ours.map(EditorCommand::Plugin));
                return;
            }
            // Return in a setting's field keeps what was typed.
            let typed = node_mut::<PluginsDialog>(ctx.tree(), me).and_then(|p| {
                p.pending
                    .take_if(|(field, _)| *field == ev.input)
                    .map(|(_, change)| change)
            });
            emit(ctx, typed.map(EditorCommand::Plugin));
        });
    }
}

// --- The editor's side ------------------------------------------------------

impl super::EditorApp {
    /// Read the game's plugins and the library folders again.
    fn read_plugins(&mut self) {
        let Some((root, _)) = self.project.clone() else {
            return;
        };
        if let Some(dir) = self.prefs_dir() {
            self.plugins.libraries = crate::prefs::EditorSettings::load(&dir).plugin_libraries();
        }
        self.plugins.listing = Listing::read(&root, &self.plugins.libraries);
        // An update is for a copy that came from the address it is of.
        let listing = &self.plugins.listing;
        self.plugins.updates.retain(|id, update| {
            listing
                .get(id)
                .and_then(|r| r.source.as_ref())
                .is_some_and(|s| s.address == update.offer.source.address)
        });
    }

    /// File › Plugins…: open the dialog on `page`.
    pub(super) fn open_plugins(
        &mut self,
        page: PluginsPage,
        ctx: &mut NodeContext,
        panels: super::Panels,
    ) {
        // Editing is off while a game plays.
        if self.running() {
            return;
        }
        let Some((_, game)) = self.project.clone() else {
            self.status = "Plugins belong to a game: this scene is not in one".into();
            return;
        };
        self.plugins.note.clear();
        self.plugins.offers.clear();
        self.plugins.updates.clear();
        self.read_plugins();
        self.plugins.open = true;
        super::with_panel::<PluginsDialog>(ctx, panels.plugins, |d, ctx| {
            d.open(ctx.tree(), page, &game)
        });
    }

    /// Make a change asked in the Plugins dialog, and say what it did
    /// in its footer.
    pub(super) fn plugin_change(
        &mut self,
        change: PluginChange,
        ctx: &mut NodeContext,
        panels: super::Panels,
    ) {
        let Some((root, _)) = self.project.clone() else {
            return;
        };
        let name = |listing: &Listing, id: &str| {
            listing
                .get(id)
                .map_or_else(|| id.to_string(), |r| r.name().to_string())
        };
        // What was typed in a setting's field is kept before anything
        // else is done.
        let mut typed = None;
        super::with_panel::<PluginsDialog>(ctx, panels.plugins, |d, _| {
            typed = d.pending.take().map(|(_, change)| change);
        });
        if let Some(typed) = typed.filter(|typed| *typed != change) {
            self.plugin_change(typed, ctx, panels);
        }
        let trash = crate::files::trash_dir(&root);
        let done: Result<String, String> = match change {
            PluginChange::Close => {
                self.plugins.open = false;
                self.plugins.offers.clear();
                self.plugins.updates.clear();
                if self.plugin_job.take().is_some() {
                    self.plugins.busy.clear();
                    self.status = "The Plugins window was closed: git was not waited for".into();
                }
                super::with_panel::<PluginsDialog>(ctx, panels.plugins, |d, ctx| {
                    d.close(ctx.tree())
                });
                return;
            }
            PluginChange::Enable(id, on) => crate::plugins::set_enabled(&root, &id, on).map(|()| {
                let name = name(&self.plugins.listing, &id);
                if on {
                    format!("{name} is on: the next Play has it")
                } else {
                    format!("{name} is off")
                }
            }),
            PluginChange::Set { id, name, text } => self
                .plugins
                .listing
                .get(&id)
                .and_then(|row| row.manifest.as_ref().ok()?.setting(&name).cloned())
                .ok_or_else(|| format!("{id} has no setting `{name}`"))
                .and_then(|setting| crate::plugins::parse_value(&setting.default, &text))
                .and_then(|value| {
                    crate::plugins::set_setting(&root, &id, &name, &value)
                        .map(|()| format!("{name} is {value}"))
                }),
            PluginChange::Add(id) => match self.plugins.listing.get(&id).cloned() {
                Some(Row {
                    library: Some(from),
                    ..
                }) => match self.plugin_scene_open(&id) {
                    Some(why) => Err(why),
                    None => crate::plugins::add(&root, &from, &trash).map(|done| {
                        // Its files are new to the Project tab.
                        self.files_stale = true;
                        self.refresh_scenes();
                        let name = name(&Listing::read(&root, &self.plugins.libraries), &id);
                        if done.updated {
                            format!("Updated {name}: the copy it replaced is in the trash")
                        } else {
                            format!("Added {name}, and turned it on")
                        }
                    }),
                },
                _ => Err(format!("No library folder has `{id}`")),
            },
            PluginChange::Remove(id) => {
                let row = self.plugins.listing.get(&id);
                let lost = row.is_some_and(|r| r.lost);
                let name = name(&self.plugins.listing, &id);
                match self.plugin_scene_open(&id) {
                    Some(why) => Err(why),
                    None => crate::plugins::remove(&root, &id, &trash).map(|()| {
                        self.files_stale = true;
                        self.refresh_scenes();
                        if lost {
                            format!("Removed {name} from plugins.ron")
                        } else {
                            format!("Removed {name}: its folder is in the trash")
                        }
                    }),
                }
            }
            PluginChange::AddLibrary(text) => self.add_plugin_library(&text),
            PluginChange::Look(text) => {
                let address = if text.is_empty() {
                    Err("paste an address first".to_string())
                } else {
                    Address::parse(&text)
                };
                address.and_then(|address| {
                    self.plugins.offers.clear();
                    let busy = format!("Getting {}…", plugin_git::short(&address.url));
                    self.ask_git(&root, busy, move |_| {
                        plugin_git::look(&address).map(Got::Offers)
                    })
                })
            }
            PluginChange::CheckUpdates => {
                self.plugins.updates.clear();
                self.ask_git(&root, "Asking for newer versions…".into(), |root| {
                    plugin_git::check(root, None).map(Got::Checked)
                })
            }
            PluginChange::Restore(id) => {
                let busy = format!("Getting {id} again…");
                self.ask_git(&root, busy, move |root| {
                    plugin_git::missing(root, Some(&id)).map(Got::Missing)
                })
            }
            PluginChange::Take(id) => {
                match self.plugins.offers.iter().find(|o| o.id == id).cloned() {
                    Some(offer) => self.install_offer(&root, &offer),
                    None => Err(format!("the address holds no `{id}`")),
                }
            }
            PluginChange::Update(id) => match self.plugins.updates.get(&id).cloned() {
                Some(update) => self.install_offer(&root, &update.offer),
                None => Err(format!("there is no newer version of `{id}`")),
            },
            PluginChange::RemoveLibrary(i) => {
                let mut dirs = self.plugins.libraries.clone();
                if i < dirs.len() {
                    let gone = dirs.remove(i);
                    self.save_plugin_libraries(&dirs).map(|()| {
                        format!(
                            "The editor no longer looks in {}",
                            super::start::short_path(&gone, super::start::PATH_CHARS)
                        )
                    })
                } else {
                    Ok(String::new())
                }
            }
        };
        self.plugins.note = match done {
            Ok(note) => note,
            Err(why) => format!("Not done: {why}"),
        };
        self.read_plugins();
        // What a script may `require`, and so what it exports and what
        // is wrong in it, goes by the plugins that are on.
        self.plugins_changed();
    }

    /// Run `work` for the game in `root` on a thread, git's network
    /// being slow; [`poll_plugin_job`](Self::poll_plugin_job) takes the
    /// answer.
    fn ask_git(
        &mut self,
        root: &Path,
        busy: String,
        work: impl FnOnce(&Path) -> Result<Got, String> + Send + 'static,
    ) -> Result<String, String> {
        if self.plugin_job.is_some() {
            return Err("git is still at work on the last thing asked".into());
        }
        let (send, answer) = channel();
        let game = root.to_path_buf();
        std::thread::Builder::new()
            .name("plugin-git".into())
            .spawn(move || {
                // Nobody listens any more when the window was closed.
                let _ = send.send(work(&game));
            })
            .map_err(|e| e.to_string())?;
        self.plugin_job = Some(Job {
            root: root.to_path_buf(),
            answer: Mutex::new(answer),
        });
        self.plugins.busy = busy;
        Ok(String::new())
    }

    /// Take git's answer when it is there.
    pub(super) fn poll_plugin_job(&mut self) {
        let Some(job) = &self.plugin_job else {
            return;
        };
        let answer = job.answer.lock().map(|a| a.try_recv());
        let got = match answer.unwrap_or(Err(TryRecvError::Disconnected)) {
            Ok(got) => got,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("git was stopped".into()),
        };
        let root = job.root.clone();
        self.plugin_job = None;
        self.plugins.busy.clear();
        // For another game than the one that is open now.
        if self.project.as_ref().is_none_or(|(now, _)| *now != root) {
            return;
        }
        let done = got.and_then(|got| match got {
            Got::Offers(offers) => {
                // One, new to the game: it is what was asked for.
                if let [offer] = offers.as_slice()
                    && self
                        .plugins
                        .listing
                        .get(&offer.id)
                        .is_none_or(|r| !r.installed)
                {
                    return self.install_offer(&root, offer);
                }
                let n = offers.len();
                self.plugins.offers = offers;
                Ok(match n {
                    1 => "The game has this plugin already: replace it?".to_string(),
                    n => format!("The address holds {n} plugins: pick one"),
                })
            }
            Got::Checked(checked) => Ok(self.show_updates(checked)),
            Got::Missing(offers) => match offers.first() {
                Some(offer) => {
                    let trash = crate::files::trash_dir(&root);
                    plugin_git::put_back(&root, offer, &trash).map(|_| {
                        self.files_stale = true;
                        self.refresh_scenes();
                        format!("{} is back, as it was", offer.name())
                    })
                }
                None => Err("its folder is there".into()),
            },
        });
        self.plugins.note = match done {
            Ok(note) => note,
            Err(why) => format!("Not done: {why}"),
        };
        self.read_plugins();
        self.plugins_changed();
    }

    /// Keep the newer versions found; what to say of them.
    fn show_updates(&mut self, checked: Vec<Checked>) -> String {
        let all = checked.len();
        let mut failed = Vec::new();
        for Checked { id, result } in checked {
            match result {
                Ok(Some(update)) => {
                    self.plugins.updates.insert(id, update);
                }
                Ok(None) => {}
                Err(e) => failed.push(format!("{id}: {e}")),
            }
        }
        let found = match (self.plugins.updates.len(), all) {
            (0, _) if !failed.is_empty() => "No newer version found".to_string(),
            (0, 1) => "It is up to date".to_string(),
            (0, _) => "They are all up to date".to_string(),
            (1, _) => "1 newer version: see what changed".to_string(),
            (n, _) => format!("{n} newer versions: see what changed"),
        };
        match failed.first() {
            None => found,
            Some(first) => format!("{found}. Not asked: {first}"),
        }
    }

    /// Put what git brought in the game, and say so.
    fn install_offer(&mut self, root: &Path, offer: &Offer) -> Result<String, String> {
        if let Some(why) = self.plugin_scene_open(&offer.id) {
            return Err(why);
        }
        let trash = crate::files::trash_dir(root);
        let done = plugin_git::install(root, offer, &trash)?;
        self.plugins.updates.remove(&done.id);
        // Its files are new to the Project tab.
        self.files_stale = true;
        self.refresh_scenes();
        let (name, version) = (offer.name(), &offer.source.version);
        Ok(if done.updated {
            format!("{name} is now {version}: the copy it replaced is in the trash")
        } else {
            format!("Added {name} {version}, and turned it on")
        })
    }

    /// A scene of the plugin `id` that is open would be saved back over
    /// the new copy, or into a folder that is gone.
    fn plugin_scene_open(&self, id: &str) -> Option<String> {
        let folder = format!("{}/{id}/", ember_assets::plugins::PLUGINS_DIR);
        self.current_rel()
            .filter(|scene| scene.starts_with(&folder))
            .map(|scene| format!("{scene} is open: open another scene first"))
    }

    /// Keep `text` (a path, `~` for the home folder) as a library folder.
    fn add_plugin_library(&mut self, text: &str) -> Result<String, String> {
        if text.trim().is_empty() {
            return Err("type the folder's path first".into());
        }
        let dir = super::start::expand_home(text);
        if !dir.is_absolute() {
            return Err(format!("{text} is not a whole path (it starts at / or ~)"));
        }
        if !dir.is_dir() {
            return Err(format!("{text} is not a folder"));
        }
        let mut dirs = self.plugins.libraries.clone();
        if dirs.contains(&dir) {
            return Err("that folder is already in the list".into());
        }
        let found = ember_assets::plugins::find_plugins(&dir).len();
        dirs.push(dir);
        self.save_plugin_libraries(&dirs)?;
        Ok(match found {
            0 => "Added the folder; it holds no plugin yet".to_string(),
            1 => "Added the folder: 1 plugin".to_string(),
            n => format!("Added the folder: {n} plugins"),
        })
    }

    /// Write the library folders in the editor's settings.
    fn save_plugin_libraries(&mut self, dirs: &[PathBuf]) -> Result<(), String> {
        let dir = self
            .prefs_dir()
            .ok_or("the editor has no settings folder to keep it in")?;
        let mut settings = crate::prefs::EditorSettings::load(&dir);
        settings.set_plugin_libraries(dirs);
        settings.save(&dir).map_err(|e| e.to_string())?;
        // Editor Settings, if it opens next, starts from the same file.
        self.prefs.current.set_plugin_libraries(dirs);
        Ok(())
    }

    /// Keys while the Plugins dialog is open: Esc, Return, Cmd+S or a
    /// click beside it closes it (nothing is left to save).
    pub(super) fn plugins_keys(
        &mut self,
        input: &ember_input::Input,
        escape: bool,
        tree: &mut NodeTree,
        panels: super::Panels,
    ) {
        let focused = node_mut::<UiRoot>(tree, panels.ui_root).and_then(|r| r.focused());
        let keys = dialog::keys(input, tree, focused);
        let outside = input.mouse_left_pressed
            && super::panel_of::<PluginsDialog>(tree, panels.plugins)
                .is_some_and(|p| p.shell.outside(tree, input.mouse_pos));
        if escape {
            // Escape drops what is half typed in a field.
            if let Some(d) = node_mut::<PluginsDialog>(tree, panels.plugins) {
                d.pending = None;
            }
        }
        if escape || keys.save || keys.enter || outside {
            self.request(EditorCommand::Plugin(PluginChange::Close));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_assets::plugins::PluginManifest;

    fn row(manifest: Result<PluginManifest, String>) -> Row {
        Row {
            id: "kit".into(),
            manifest,
            installed: true,
            enabled: true,
            settings: Default::default(),
            library: None,
            update: None,
            blocked: None,
            lost: false,
            source: None,
        }
    }

    #[test]
    fn a_setting_row_is_titled_in_words() {
        assert_eq!(setting_title("menu_key"), "Menu key");
        assert_eq!(setting_title("font-size"), "Font size");
        assert_eq!(setting_title("pad"), "Pad");
        assert_eq!(setting_title("_"), "_");
    }

    #[test]
    fn a_plugin_row_says_its_name_version_and_what_holds_it_back() {
        let mut m = PluginManifest::new("Kit");
        m.version = "1.2.0".into();
        m.description = "Helpers for every game".into();
        m.ships = false;
        let mut r = row(Ok(m));
        assert_eq!(title_of(&r), "Kit  1.2.0");
        assert_eq!(
            description_of(&r),
            "Helpers for every game. For making the game: no export takes it."
        );
        r.blocked = Some("Needs Ember 9.0; this is Ember 0.4.3.".into());
        assert!(description_of(&r).ends_with("Needs Ember 9.0; this is Ember 0.4.3."));
        let broken = row(Err("line 2: expected a name".into()));
        assert_eq!(title_of(&broken), "kit");
        assert_eq!(
            description_of(&broken),
            "Its plugin.ron does not read: line 2: expected a name."
        );
    }

    #[test]
    fn a_setting_row_says_the_numbers_it_takes() {
        let s = |min, max| PluginSetting {
            name: "speed".into(),
            default: SettingValue::Float(1.0),
            description: "How fast time runs".into(),
            min,
            max,
            choices: Vec::new(),
        };
        assert_eq!(
            setting_words(&s(Some(0.25), Some(8.0))),
            "How fast time runs. From 0.25 to 8."
        );
        assert_eq!(
            setting_words(&s(Some(1.0), None)),
            "How fast time runs. 1 or more."
        );
        assert_eq!(setting_words(&s(None, None)), "How fast time runs.");
    }

    #[test]
    fn the_rows_are_made_from_the_listing_without_its_values() {
        let mut a = Listing {
            rows: vec![row(Ok(PluginManifest::new("Kit")))],
            broken: None,
            broken_lock: None,
        };
        let before = shape(&a);
        a.rows[0]
            .settings
            .insert("speed".into(), SettingValue::Float(2.0));
        assert_eq!(shape(&a), before, "a value does not make the rows again");
        a.rows[0].enabled = false;
        assert_ne!(shape(&a), before);
    }
}
