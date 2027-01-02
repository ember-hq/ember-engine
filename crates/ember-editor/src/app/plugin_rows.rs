//! What the plugins of a game add to the window (ADR-147): their
//! commands in the Plugins menu, their panels on the right dock's
//! Plugins page, and their sections in the inspector. The rows are the
//! inspector's own ([`super::prop_row`]).

use super::inspector::{Action, Inspector, Page};
use super::prop_row::{self, Group, PropRow, RowAct, RowSpec};
use super::style::{self, CONTROL_H, ROW_H};
use super::{Edit, EditorApp, EditorCommand, MenuBar, node_mut, set_visible, with_panel};
use crate::play::OutputLine;
use crate::plugin_editors::{self, Ask, Lent, RowRef, Section};
use ember_core::Variant;
use ember_scene::{NodeContext, NodeId, PropertyHint};
use ember_script::editor_plugin::{Place, UiRow};
use ember_ui::prelude::*;
use glam::Vec2;

/// Seconds between two looks for changed plugin files.
const POLL: f32 = 1.0;

/// The plugins' side of [`EditorApp`].
#[derive(Debug, Clone, Default)]
pub struct PluginsUi {
    /// Seconds to the next look.
    pub(super) poll_in: f32,
    /// Counts the loads and what somebody asked: a panel may show
    /// something else after either.
    version: u64,
    /// The menu lists the commands of this load.
    menu_version: Option<u64>,
    loads: u64,
    /// What the panels were last drawn for: `version`, the scene, its
    /// revision, the selection.
    drawn_for: Option<PanelKey>,
}

type PanelKey = (u64, Option<std::path::PathBuf>, u64, Vec<NodeId>);

impl RowRef {
    /// The key of the row in the inspector's lists.
    pub fn key(self) -> String {
        let (kind, i) = match self.place {
            Place::Panel(i) => ('p', i),
            Place::Inspector(i) => ('i', i),
        };
        format!("{}/{kind}/{i}/{}", self.plugin, self.act)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let mut parts = key.split('/');
        let plugin = parts.next()?.parse().ok()?;
        let kind = parts.next()?;
        let i = parts.next()?.parse().ok()?;
        let place = match kind {
            "p" => Place::Panel(i),
            "i" => Place::Inspector(i),
            _ => return None,
        };
        let act = parts.next()?.parse().ok()?;
        Some(Self { plugin, place, act })
    }
}

/// The names of a choice, kept for the life of the editor as the
/// classes' are; each list once.
fn keep_names(names: &[String]) -> &'static [&'static str] {
    static KEPT: std::sync::Mutex<
        std::collections::BTreeMap<Vec<String>, &'static [&'static str]>,
    > = std::sync::Mutex::new(std::collections::BTreeMap::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(have) = kept.get(names) {
        return have;
    }
    let leaked: Vec<&'static str> = names
        .iter()
        .map(|n| &*Box::leak(n.clone().into_boxed_str()))
        .collect();
    let leaked: &'static [&'static str] = Box::leak(leaked.into_boxed_slice());
    kept.insert(names.to_vec(), leaked);
    leaked
}

/// `sections` without the values of their fields: the same shape is
/// shown in the same widgets, so a field keeps the keys.
pub(super) fn shape(sections: &[Section]) -> Vec<Section> {
    let mut out = sections.to_vec();
    for row in out
        .iter_mut()
        .filter_map(|s| s.rows.as_mut().ok())
        .flatten()
    {
        if let UiRow::Field { value, .. } = row {
            *value = match value {
                Variant::Bool(_) => Variant::Bool(false),
                Variant::Int(_) => Variant::Int(0),
                Variant::Float(_) => Variant::Float(0.0),
                Variant::Color(_) => Variant::Color(ember_core::Color::BLACK),
                _ => Variant::String(String::new()),
            };
        }
    }
    out
}

/// Put the values of `sections` in `rows`, spawned for the same shape.
pub(super) fn refresh(ctx: &mut NodeContext, rows: &mut [PropRow], sections: &[Section]) {
    let fields = sections
        .iter()
        .filter_map(|s| s.rows.as_ref().ok())
        .flatten();
    let values = fields.filter_map(|r| match r {
        UiRow::Field { value, .. } => Some(value),
        _ => None,
    });
    for (row, value) in rows.iter_mut().zip(values) {
        row.value = value.clone();
        prop_row::refresh(ctx.tree(), row, None);
    }
}

/// `section`'s rows under `list`: its fields and its buttons.
pub(super) fn spawn(
    ctx: &mut NodeContext,
    list: NodeId,
    section: &Section,
    icons: Option<crate::icons::IconSheet>,
) -> (Vec<PropRow>, Vec<(NodeId, Action)>) {
    let p = style::palette();
    let (mut rows, mut actions) = (Vec::new(), Vec::new());
    let row_ref = |act| RowRef {
        plugin: section.plugin,
        place: section.place,
        act,
    };
    let drawn = match &section.rows {
        Ok(drawn) => drawn,
        Err(why) => {
            ctx.spawn_child(
                list,
                Label::new(why.clone())
                    .with_ellipsis()
                    .with_color(p.error)
                    .with_tooltip(why.clone())
                    .with_min_size(Vec2::new(0.0, ROW_H)),
            );
            return (rows, actions);
        }
    };
    for row in drawn {
        match row {
            UiRow::Label(text) => {
                ctx.spawn_child(
                    list,
                    Label::new(text.clone())
                        .with_ellipsis()
                        .with_color(p.text_secondary)
                        .with_tooltip(text.clone())
                        .with_min_size(Vec2::new(0.0, ROW_H)),
                );
            }
            UiRow::Heading(text) => {
                ctx.spawn_child(
                    list,
                    style::caption(text).with_min_size(Vec2::new(0.0, ROW_H)),
                );
            }
            UiRow::Button { text, act } => {
                let b = ctx.spawn_child(
                    list,
                    Button::new(text.clone())
                        .with_align(Alignment::Center)
                        .with_min_size(Vec2::new(0.0, CONTROL_H)),
                );
                actions.push((b, Action::Plugin(row_ref(*act))));
            }
            UiRow::Field {
                label,
                value,
                choices,
                range,
                act,
            } => {
                let key = row_ref(*act).key();
                let hint = match choices {
                    Some(names) => PropertyHint::Enum(keep_names(names)),
                    None => PropertyHint::None,
                };
                let spec = RowSpec {
                    group: Group::Plugin,
                    title: Some(label),
                    hint,
                    range: *range,
                    icons,
                    ..RowSpec::new(&key, value)
                };
                rows.push(prop_row::spawn_row(ctx, list, &spec));
            }
        }
    }
    (rows, actions)
}

/// What an ask on one of the plugins' `rows` sends: its new value, kept
/// in its range. `Err` says what the field takes.
pub(super) fn ask_of(rows: &[PropRow], act: RowAct) -> Option<Result<EditorCommand, String>> {
    let (key, value) = match act {
        RowAct::Edit { key, edit, .. } => {
            let row = rows.iter().find(|r| r.key == key)?;
            let value = match edit {
                Edit::Set(v) => Ok(v),
                Edit::Part { index, text } => {
                    crate::value::with_component(&row.value, index, &text)
                        .map_err(|what| format!("Expects {what}"))
                }
            };
            (key, value)
        }
        // While it is dragged nothing is asked: the plugin's function
        // is one undo step, at the release.
        RowAct::Drag {
            key, value, done, ..
        } if done => (key, Ok(value)),
        _ => return None,
    };
    let range = rows.iter().find(|r| r.key == key)?.range;
    let row = RowRef::from_key(&key)?;
    Some(value.map(|value| {
        let value = match (value, range) {
            (Variant::Int(i), Some([a, b])) => {
                Variant::Int((i as f64).clamp(f64::from(a), f64::from(b)) as i64)
            }
            (Variant::Float(x), Some([a, b])) => {
                Variant::Float(x.clamp(f64::from(a), f64::from(b)))
            }
            (v, _) => v,
        };
        EditorCommand::AskPlugin(Ask::Row {
            row,
            value: Some(value),
        })
    }))
}

impl EditorApp {
    /// Look at the plugins' files now and then, and load their editor
    /// scripts when they changed: a switch in the Plugins dialog, a
    /// script saved, another game opened.
    pub(super) fn poll_plugins(&mut self, dt: f32) {
        self.plugins_ui.poll_in -= dt;
        if self.plugins_ui.poll_in > 0.0 {
            return;
        }
        self.plugins_ui.poll_in = POLL;
        let Some((dir, _)) = self.project.clone() else {
            return;
        };
        let Some(lines) = plugin_editors::reload(&dir) else {
            return;
        };
        let failed = lines.iter().filter(|l| matches!(l, OutputLine::Error(_)));
        if failed.count() > 0 {
            self.status = "A plugin's editor script did not load: see Output".into();
        }
        self.output.extend(lines);
        self.plugins_ui.version += 1;
        self.plugins_ui.loads += 1;
        self.inspector_stale = true;
    }

    /// Lend the open scene and the selection to `f`, and take them back.
    fn with_lent<R>(
        &mut self,
        f: impl FnOnce(std::sync::Arc<ember_core::ClassDB>, Lent) -> plugin_editors::Back<R>,
    ) -> (R, bool) {
        let classes = self.doc.shared_classes();
        let scene = self.current_rel();
        let doc = std::mem::replace(&mut self.doc, crate::console::stand_in(classes.clone()));
        let selection = self
            .selected
            .into_iter()
            .chain(self.also.iter().copied())
            .collect();
        let back = f(
            classes,
            Lent {
                doc,
                scene,
                selection,
            },
        );
        self.doc = back.doc;
        let mut selection = back.selection.into_iter().filter(|&n| self.doc.is_live(n));
        self.selected = selection.next();
        self.also = selection.collect();
        (back.answer, back.replaced)
    }

    /// The sections the plugins add for the node `id`.
    pub(super) fn plugin_sections(&mut self, id: NodeId) -> Vec<Section> {
        let Some(class) = self.doc.class_of(id).map(str::to_string) else {
            return Vec::new();
        };
        if self.project.is_none() || !plugin_editors::inspects(&class) {
            return Vec::new();
        }
        let path = self.scene_path(id);
        let ((sections, printed), _) = self
            .with_lent(|classes, lent| plugin_editors::draw(classes, lent, Some((&path, &class))));
        self.output
            .extend(printed.into_iter().map(OutputLine::Print));
        sections
    }

    /// The path of `id` from the root, as `editor` names it.
    fn scene_path(&self, id: NodeId) -> String {
        let tree = self.doc.tree();
        let (mut names, mut at) = (Vec::new(), id);
        while at != self.doc.root() {
            let (Some(node), Some(parent)) = (tree.get(at), tree.parent(at)) else {
                break;
            };
            names.push(node.name().to_string());
            at = parent;
        }
        if names.is_empty() {
            return ".".into();
        }
        names.reverse();
        names.join("/")
    }

    /// Run a plugin's command, or the function of a row it drew: one
    /// undo step. What it printed goes to the Output, as an error does.
    pub(super) fn ask_plugin(&mut self, ask: &Ask, ctx: &mut NodeContext) {
        if self.game_here() {
            self.status = "Stop the game first: plugins work on the scene".into();
            return;
        }
        self.doc.end_stroke();
        let title = match ask {
            Ask::Command { plugin, command } => plugin_editors::commands()
                .into_iter()
                .find(|c| c.plugin == *plugin && c.command == *command)
                .map(|c| c.title),
            Ask::Row { .. } => None,
        };
        let from = self.doc.path().map(std::path::Path::to_path_buf);
        let revision = self.doc.revision();
        let open = self.open_texts(ctx.tree());
        let ((reply, replaced), texts) = crate::find::lending(open, || {
            self.with_lent(|classes, lent| plugin_editors::act(classes, lent, ask))
        });
        self.take_changes(ctx.tree(), &texts, None);
        let changed = self.doc.revision() != revision;
        let canvas = super::game_canvas(self.viewport, &self.layout);
        let mut rendering = ember_servers::Canvas::new(ctx.render(), canvas);
        self.scene_given_back(replaced, from, &mut rendering);
        self.plugins_ui.version += 1;
        self.output
            .extend(reply.printed.into_iter().map(OutputLine::Print));
        match (reply.error, title) {
            (Some(e), _) => {
                self.output.push(OutputLine::Error(e));
                // The text it replaced is not in the scene's undo step.
                let back = texts.is_empty() || self.undo_replace(ctx.tree()).is_ok();
                self.status = match back {
                    true => "The plugin's script failed, nothing was changed: see Output".into(),
                    false => "The plugin's script failed: see Output".into(),
                };
            }
            (None, _) if replaced => {}
            (None, Some(t)) if changed => self.status = format!("{t} (Ctrl+Z to undo)"),
            (None, Some(t)) => self.status = t,
            (None, None) if changed => self.status = "Changed (Ctrl+Z to undo)".into(),
            (None, None) => {}
        }
    }

    /// Bring the menu and the panels up to date.
    pub(super) fn sync_plugins(&mut self, ctx: &mut NodeContext) {
        let Some(panels) = self.panels else { return };
        if self.plugins_ui.menu_version != Some(self.plugins_ui.loads) {
            self.plugins_ui.menu_version = Some(self.plugins_ui.loads);
            let commands = if self.project.is_some() {
                plugin_editors::commands()
            } else {
                Vec::new()
            };
            with_panel::<MenuBar>(ctx, panels.menu, |m, ctx| m.set_plugins(ctx, &commands));
            let on = self.project.is_some() && plugin_editors::has_panels();
            with_panel::<Inspector>(ctx, panels.inspector, |i, ctx| {
                set_visible(ctx.tree(), i.plugins_tab, on);
                if !on && i.page == Page::Plugins {
                    i.show_page(ctx.tree(), Page::Properties);
                }
            });
        }
        let front = node_mut::<Inspector>(ctx.tree(), panels.inspector)
            .is_some_and(|i| i.page == Page::Plugins);
        if !front || self.game_here() || self.project.is_none() {
            return;
        }
        let selection = self.selected.into_iter().chain(self.also.iter().copied());
        let key: PanelKey = (
            self.plugins_ui.version,
            self.doc.path().map(std::path::Path::to_path_buf),
            self.doc.revision(),
            selection.collect(),
        );
        if self.plugins_ui.drawn_for.as_ref() == Some(&key) {
            return;
        }
        self.plugins_ui.drawn_for = Some(key);
        let ((sections, printed), _) =
            self.with_lent(|classes, lent| plugin_editors::draw(classes, lent, None));
        self.output
            .extend(printed.into_iter().map(OutputLine::Print));
        with_panel::<Inspector>(ctx, panels.inspector, |i, ctx| i.show_panels(ctx, sections));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_key_names_it_back() {
        for place in [Place::Panel(3), Place::Inspector(0)] {
            let row = RowRef {
                plugin: 2,
                place,
                act: 11,
            };
            assert_eq!(RowRef::from_key(&row.key()), Some(row));
        }
        assert_eq!(RowRef::from_key("position"), None);
    }
}
