//! Debugging in the editor window (ADR-163): breakpoints in the script
//! editor's gutter, and while the game is stopped, a panel with the call
//! stack, the variables and the watches.

use super::script_view::{DocView, ScriptPanel};
use super::style::space;
use super::{EditorApp, add, game_canvas, node_mut, panel_of, place, set_visible};
use crate::PlaySession;
use crate::PlayStep;
use crate::debugging::{Debugging, Run, Stop, Turn};
use crate::play::OutputLine;
use ember_scene::{NodeContext, NodeId};
use ember_script::debug::wire::{FromGame, ToGame};
use ember_script::debug::{Answer, Breakpoint, HALTED, Reason, Resume, Var};
use ember_servers::{Canvas, RenderingServer};
use ember_ui::prelude::*;
use ember_ui::widgets::TextInput;
use glam::Vec2;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A frame of the game that a debugger may stop.
type Frame = Run<(PlaySession, PlayStep)>;

/// This Play's debugger, and the frame it holds. Neither may cross
/// threads and the editor's node must, so they stay here by number, as
/// the script hosts do.
struct Session {
    debugging: Debugging,
    run: Option<Frame>,
}

thread_local! {
    static SESSIONS: RefCell<HashMap<u64, Session>> = RefCell::new(HashMap::new());
}
static NEXT: AtomicU64 = AtomicU64::new(1);

/// What a button of the panel does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DebugAction {
    Go(Resume),
    Level(usize),
    Open(String),
    Unwatch(usize),
    StopOnErrors,
}

#[derive(Default)]
pub(super) struct DebugView {
    /// Kept from one Play to the next. Lines count from 1.
    breakpoints: BTreeMap<String, Vec<Breakpoint>>,
    stop_on_error: bool,
    /// This Play's, among `SESSIONS`.
    session: Option<u64>,
    /// Where it is stopped.
    stop: Option<Stop>,
    /// The game's sounds, held while it is.
    sound: Option<Arc<AtomicBool>>,
    /// The stack frame looked at.
    level: usize,
    watches: Vec<String>,
    /// Variables shown with what they hold.
    open: BTreeSet<String>,
    panel: Option<NodeId>,
    input: Option<NodeId>,
    actions: Vec<(NodeId, DebugAction)>,
    /// The panel's words are out of date.
    stale: bool,
    /// The script at the stop is to be shown.
    /// The stop brought the Script view over the game.
    took_view: bool,
    /// Give the game its view back: it went on.
    give_back: bool,
    reveal: bool,
}

impl DebugView {
    pub(super) fn action(&self, button: NodeId) -> Option<DebugAction> {
        self.actions
            .iter()
            .find(|(b, _)| *b == button)
            .map(|(_, a)| a.clone())
    }

    pub(super) fn takes(&self, input: NodeId) -> bool {
        self.input == Some(input)
    }

    /// A game is stopped inside a script.
    pub(super) fn paused(&self) -> bool {
        self.stop.is_some()
    }

    /// Something to stop at.
    pub(super) fn armed(&self) -> bool {
        self.session.is_some() && (self.stop_on_error || !self.breakpoints.is_empty())
    }

    /// This Play's debugger.
    fn debugging(&self) -> Option<Debugging> {
        let id = self.session?;
        SESSIONS.with(|s| s.borrow().get(&id).map(|s| s.debugging.clone()))
    }

    /// A new Play's debugger, with the breakpoints set so far.
    pub(super) fn begin(&mut self) -> Debugging {
        self.end();
        let debugging = Debugging::default();
        for (path, list) in &self.breakpoints {
            debugging.debugger().set_breakpoints(path, list.clone());
        }
        debugging.debugger().set_stop_on_error(self.stop_on_error);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let session = Session {
            debugging: debugging.clone(),
            run: None,
        };
        SESSIONS.with(|s| s.borrow_mut().insert(id, session));
        self.session = Some(id);
        debugging
    }

    /// Forget the game (the breakpoints stay). A stopped script ends.
    pub(super) fn end(&mut self) {
        if let Some(id) = self.session.take() {
            // Taken out before it is dropped, which runs the game.
            let ended = SESSIONS.try_with(|s| s.borrow_mut().remove(&id));
            drop(ended);
        }
        self.stop = None;
        self.took_view = false;
        self.give_back = false;
        self.release_sound();
        self.sound = None;
        self.open.clear();
        self.stale = true;
    }

    fn release_sound(&self) {
        if let Some(sound) = &self.sound {
            sound.store(false, Ordering::Relaxed);
        }
    }

    /// Stop, while a script of this window's game is halted: the script
    /// ends and the game comes back, to be stopped like any other.
    pub(super) fn unwind(&mut self) -> Option<(PlaySession, Vec<OutputLine>)> {
        let run = self.take_run()?;
        let (mut play, _) = run.finish(&mut ember_servers::MockRenderer::new())?;
        // Halting it is not the script's mistake.
        let mut lines = play.take_output();
        lines.retain(|line| !line.text().contains(HALTED));
        Some((play, lines))
    }

    pub(super) fn breakpoints(&self) -> BTreeMap<String, Vec<Breakpoint>> {
        self.breakpoints.clone()
    }

    pub(super) fn stops_on_error(&self) -> bool {
        self.stop_on_error
    }

    /// A game in another process stopped here, or went on.
    fn remote(&mut self, stop: Option<Stop>) {
        self.reveal = stop.is_some();
        self.stop = stop;
        self.level = 0;
        self.stale = true;
    }

    fn take_run(&mut self) -> Option<Frame> {
        let id = self.session?;
        SESSIONS.with(|s| s.borrow_mut().get_mut(&id)?.run.take())
    }

    fn stopped(&mut self, run: Frame, sound: Option<Arc<AtomicBool>>) {
        let Some(id) = self.session else { return };
        if let Some(sound) = &sound {
            sound.store(true, Ordering::Relaxed);
        }
        self.sound = sound;
        self.stop = Some(run.stop());
        SESSIONS.with(|s| {
            if let Some(session) = s.borrow_mut().get_mut(&id) {
                session.run = Some(run);
            }
        });
        self.level = 0;
        self.stale = true;
        self.reveal = true;
    }
}

impl Drop for DebugView {
    fn drop(&mut self) {
        self.end();
    }
}

fn reason(stop: &Stop) -> String {
    match &stop.reason {
        Reason::Breakpoint => "Breakpoint".into(),
        Reason::Step => "Step".into(),
        Reason::Condition(e) => format!("The condition failed: {e}"),
        Reason::Error(e) => format!("Error: {e}"),
    }
}

impl EditorApp {
    /// The stack frame the panel shows.
    pub(super) fn debug_level(&self) -> usize {
        self.debug.level
    }

    /// A game plays in this window, stopped at a breakpoint or not.
    pub(super) fn game_here(&self) -> bool {
        self.play.is_some() || (self.debug.paused() && self.play_window.is_none())
    }

    /// The breakpoints, by script, lines from 1.
    pub fn breakpoints(&self) -> BTreeMap<String, Vec<Breakpoint>> {
        self.debug.breakpoints.clone()
    }

    /// The breakpoints of the script `path`, in place of those it had.
    /// A running game takes them at once.
    pub fn set_breakpoints(&mut self, path: &str, breakpoints: Vec<Breakpoint>) {
        if let Some(window) = self.play_window.as_mut() {
            window.tell(&ToGame::Breakpoints {
                path: path.into(),
                list: breakpoints.clone(),
            });
        }
        if let Some(debugging) = self.debug.debugging() {
            debugging
                .debugger()
                .set_breakpoints(path, breakpoints.clone());
        }
        if breakpoints.is_empty() {
            self.debug.breakpoints.remove(path);
        } else {
            self.debug.breakpoints.insert(path.into(), breakpoints);
        }
        self.debug.stale = true;
    }

    /// Stop Play where a script raises an error.
    pub fn set_stop_on_error(&mut self, on: bool) {
        self.debug.stop_on_error = on;
        if let Some(window) = self.play_window.as_mut() {
            window.tell(&ToGame::StopOnError(on));
        }
        if let Some(debugging) = self.debug.debugging() {
            debugging.debugger().set_stop_on_error(on);
        }
        self.debug.stale = true;
    }

    pub fn stops_on_error(&self) -> bool {
        self.debug.stop_on_error
    }

    /// Where the game is stopped, if it is.
    pub fn debug_stop(&self) -> Option<Stop> {
        self.debug.stop.clone()
    }

    /// Run `source` in the stopped frame `level`.
    pub fn debug_eval(
        &mut self,
        level: usize,
        source: &str,
        rendering: &mut dyn RenderingServer,
    ) -> Result<Answer, String> {
        if let Some(window) = self.play_window.as_mut() {
            if !self.debug.paused() {
                return Err("the game is not stopped".into());
            }
            return window.eval(level, source);
        }
        let mut run = self.debug.take_run().ok_or("the game is not stopped")?;
        let answer = run.eval(rendering, level, source);
        let id = self.debug.session.unwrap_or_default();
        SESSIONS.with(|s| {
            if let Some(session) = s.borrow_mut().get_mut(&id) {
                session.run = Some(run);
            }
        });
        answer
    }

    /// Go on from a stop.
    pub fn debug_go(&mut self, resume: Resume, rendering: &mut dyn RenderingServer) {
        if let Some(window) = self.play_window.as_mut()
            && self.debug.paused()
        {
            if resume == Resume::Stop {
                return self.stop("Stopped from the debugger");
            }
            window.tell(&ToGame::Go(resume));
            // It says where it stops next, if it does.
            self.debug.remote(None);
            self.status = "Playing in a window — F5 stops".into();
            return;
        }
        let Some(run) = self.debug.take_run() else {
            return;
        };
        self.debug.stale = true;
        self.debug.stop = None;
        self.debug.release_sound();
        let sound = self.debug.sound.take();
        let canvas = game_canvas(self.viewport, &self.layout);
        let turn = run.go(&mut Canvas::new(rendering, canvas), resume);
        match turn {
            Turn::Done((play, step)) => {
                self.play = Some(play);
                self.debug.give_back = std::mem::take(&mut self.debug.took_view);
                if resume == Resume::Stop {
                    return self.stop("Stopped from the debugger");
                }
                self.status = "Playing — F5 stops".into();
                self.finish_frame(0.0, step, rendering);
            }
            Turn::Stopped(run) => self.debug_stopped(run, sound),
        }
    }

    /// What the window's game said.
    pub(super) fn window_debug(&mut self, said: Vec<FromGame>) {
        for message in said {
            match message {
                FromGame::Stopped { reason, frames } => {
                    if let Some(top) = frames.first() {
                        self.status = format!(
                            "Stopped at {}:{} — F5 goes on, F10 steps",
                            top.path, top.line
                        );
                    }
                    self.debug.remote(Some(Stop { reason, frames }));
                }
                FromGame::Resumed => self.debug.remote(None),
                FromGame::Answer { .. } => {}
            }
        }
    }

    fn debug_stopped(&mut self, run: Frame, sound: Option<Arc<AtomicBool>>) {
        let stop = run.stop();
        if let Some(top) = stop.frames.first() {
            self.status = format!(
                "Stopped at {}:{} — F5 goes on, F10 steps",
                top.path, top.line
            );
        }
        self.debug.stopped(run, sound);
    }

    /// The game's `ready`, or one frame of it: on a stack of its own
    /// when there is something to stop at.
    pub(super) fn game_turn(&mut self, dt: f32, ready: bool, rendering: &mut dyn RenderingServer) {
        let canvas = game_canvas(self.viewport, &self.layout);
        let classes = self.doc.shared_classes();
        let work = move |play: &mut PlaySession, rendering: &mut dyn RenderingServer| {
            if ready {
                play.ready(rendering, &classes)
            } else {
                play.frame(dt, rendering, &classes)
            }
        };
        let debugging = self.debug.debugging().filter(|_| self.debug.armed());
        let Some(debugging) = debugging else {
            if let Some(play) = self.play.as_mut() {
                let step = work(play, &mut Canvas::new(rendering, canvas));
                self.after_turn(dt, ready, step, rendering);
            }
            return;
        };
        let Some(mut play) = self.play.take() else {
            return;
        };
        let sound = play.hearing().hold_switch();
        let turn = debugging.run(&mut Canvas::new(rendering, canvas), move |rendering| {
            let step = work(&mut play, rendering);
            (play, step)
        });
        match turn {
            Ok(Turn::Done((play, step))) => {
                self.play = Some(play);
                self.after_turn(dt, ready, step, rendering);
            }
            Ok(Turn::Stopped(run)) => self.debug_stopped(run, sound),
            Err(e) => self.stop(&format!("Play stopped: {e}")),
        }
    }

    fn after_turn(
        &mut self,
        dt: f32,
        ready: bool,
        step: PlayStep,
        rendering: &mut dyn RenderingServer,
    ) {
        // A game that cannot start never played.
        if let (true, PlayStep::Failed(e)) = (ready, &step) {
            let lines = self.play.as_mut().map(PlaySession::take_output);
            self.output.extend(lines.unwrap_or_default());
            let why = format!("Cannot play: {e}");
            self.output.push(OutputLine::Error(why.clone()));
            self.stop(&why);
            self.status = why;
            return;
        }
        self.finish_frame(dt, step, rendering);
    }

    /// The gutter of the shown script, and the panel.
    pub(super) fn poll_debug(&mut self, ctx: &mut NodeContext) {
        if std::mem::take(&mut self.debug.give_back) && self.play_script {
            self.store_script_text(ctx.tree());
            self.play_script = false;
            self.push_scripts_to_play(true);
        }
        self.reveal_stop(ctx);
        self.sync_gutter(ctx);
        if self.debug.stale {
            self.debug.stale = false;
            self.build_debug_panel(ctx);
        }
    }

    fn reveal_stop(&mut self, ctx: &mut NodeContext) {
        if !std::mem::take(&mut self.debug.reveal) {
            return;
        }
        let Some(stop) = self.debug_stop() else {
            return;
        };
        let Some(frame) = stop.frames.get(self.debug.level) else {
            return;
        };
        // Over the game, where this window shows it.
        if self.play_window.is_none() && !self.play_script {
            self.play_script = true;
            self.debug.took_view = true;
            self.inspector_stale = true;
        }
        self.open_script(&frame.path.clone(), ctx);
        let line = frame.line.saturating_sub(1) as usize;
        if let Some(editor) = self.script_editor(ctx)
            && let Some(edit) = node_mut::<TextEdit>(ctx.tree(), editor)
        {
            edit.reveal_line(line);
        }
    }

    fn script_editor(&self, ctx: &mut NodeContext) -> Option<NodeId> {
        let panels = self.panels?;
        panel_of::<ScriptPanel>(ctx.tree(), panels.script).map(|v| v.editor)
    }

    fn sync_gutter(&mut self, ctx: &mut NodeContext) {
        let Some(editor) = self.script_editor(ctx) else {
            return;
        };
        let code = self
            .scripts
            .get(self.script_current)
            .filter(|s| s.view() == DocView::Code && s.path.ends_with(".luau"))
            .map(|s| s.path.clone());
        let stopped = self.debug_stop().and_then(|stop| {
            let frame = stop.frames.get(self.debug.level)?;
            (Some(&frame.path) == code.as_ref()).then(|| frame.line.saturating_sub(1) as usize)
        });
        let Some(edit) = node_mut::<TextEdit>(ctx.tree(), editor) else {
            return;
        };
        let click = edit.take_gutter_click();
        let Some(path) = code else {
            edit.set_breakpoints(None);
            edit.set_stopped_line(None);
            return;
        };
        let mut list = self
            .debug
            .breakpoints
            .get(&path)
            .cloned()
            .unwrap_or_default();
        let lines = list.iter().map(|b| b.line.saturating_sub(1) as usize);
        edit.set_breakpoints(Some(lines.collect()));
        edit.set_stopped_line(stopped);
        if let Some(line) = click {
            let line = line as u32 + 1;
            match list.iter().position(|b| b.line == line) {
                Some(i) => {
                    list.remove(i);
                }
                None => list.push(Breakpoint {
                    line,
                    condition: None,
                }),
            }
            self.set_breakpoints(&path, list);
        }
    }

    pub(super) fn debug_action(&mut self, action: DebugAction, ctx: &mut NodeContext) {
        match action {
            DebugAction::Go(resume) => self.debug_go(resume, ctx.render()),
            DebugAction::Level(level) => {
                self.debug.level = level;
                self.debug.reveal = true;
            }
            DebugAction::Open(name) => {
                if !self.debug.open.remove(&name) {
                    self.debug.open.insert(name);
                }
            }
            DebugAction::Unwatch(i) => {
                if i < self.debug.watches.len() {
                    self.debug.watches.remove(i);
                }
            }
            DebugAction::StopOnErrors => self.set_stop_on_error(!self.debug.stop_on_error),
        }
        self.debug.stale = true;
    }

    /// An expression to keep an eye on.
    pub fn add_watch(&mut self, source: &str) {
        let source = source.trim();
        if !source.is_empty() {
            self.debug.watches.push(source.into());
            self.debug.stale = true;
        }
    }

    fn build_debug_panel(&mut self, ctx: &mut NodeContext) {
        let Some(panels) = self.panels else { return };
        if let Some(panel) = self.debug.panel.take() {
            ctx.tree().remove(panel);
        }
        self.debug.input = None;
        self.debug.actions.clear();
        let Some(stop) = self.debug_stop() else {
            return;
        };
        let level = self.debug.level.min(stop.frames.len().saturating_sub(1));
        let watched: Vec<(String, Result<Answer, String>)> = self
            .debug
            .watches
            .clone()
            .into_iter()
            .map(|w| {
                let answer = self.debug_eval(level, &w, ctx.render());
                (w, answer)
            })
            .collect();
        let mut held: BTreeMap<String, Vec<Var>> = BTreeMap::new();
        for name in self.debug.open.clone() {
            if let Ok(answer) = self.debug_eval(level, &name, ctx.render()) {
                held.insert(name, answer.children);
            }
        }

        let area = self.layout.inspector();
        let p = super::style::palette();
        let tree = ctx.tree();
        let panel = add(
            tree,
            panels.ui_root,
            Panel::new().with_background(p.dialog).floating(),
        );
        place::<Panel>(
            tree,
            panel,
            Vec2::new(area.x, area.y),
            Vec2::new(area.w, area.h),
        );
        set_visible(tree, panel, true);
        self.debug.panel = Some(panel);
        let column = add(
            tree,
            panel,
            VBox::new()
                .with_spacing(space::SM)
                .with_padding(space::xy(space::SM, space::SM))
                .with_anchors(Anchors::FULL_RECT),
        );
        add(tree, column, super::dialog::title_label("Stopped"));
        add(tree, column, Label::new(reason(&stop)).with_ellipsis());
        let going = add(tree, column, HBox::new().with_spacing(space::XXS));
        for (text, resume) in [
            ("Continue", Resume::Continue),
            ("Over", Resume::Over),
            ("Into", Resume::Into),
            ("Out", Resume::Out),
        ] {
            self.debug_button(tree, going, text, DebugAction::Go(resume), false);
        }
        let errors = if self.debug.stop_on_error {
            "Stop on errors: on"
        } else {
            "Stop on errors: off"
        };
        self.debug_button(tree, column, errors, DebugAction::StopOnErrors, true);
        let scroll = add(tree, column, ScrollContainer::new().expanding());
        let list = add(tree, scroll, VBox::new().with_spacing(space::XXS));

        add(tree, list, Label::new("Call stack"));
        for (i, frame) in stop.frames.iter().enumerate() {
            let mark = if i == level { "> " } else { "   " };
            let name = match frame.function.as_str() {
                "" => "(file)",
                name => name,
            };
            let file = frame.path.rsplit('/').next().unwrap_or(&frame.path);
            let text = format!("{mark}{name}  {file}:{}", frame.line);
            self.debug_button(tree, list, &text, DebugAction::Level(i), true);
        }
        if let Some(frame) = stop.frames.get(level) {
            for (title, vars) in [("Locals", &frame.locals), ("Upvalues", &frame.upvalues)] {
                if vars.is_empty() {
                    continue;
                }
                add(tree, list, Label::new(title));
                for var in vars {
                    self.debug_var(tree, list, var, &var.name, &held);
                }
            }
        }

        add(tree, list, Label::new("Watches"));
        for (i, (source, answer)) in watched.into_iter().enumerate() {
            let row = add(tree, list, HBox::new().with_spacing(space::XXS));
            let value = match answer {
                Ok(a) => a.value.value,
                Err(e) => e,
            };
            add(
                tree,
                row,
                Label::new(format!("{source} = {value}"))
                    .with_ellipsis()
                    .expanding(),
            );
            self.debug_button(tree, row, "x", DebugAction::Unwatch(i), false);
        }
        let input = add(tree, list, TextInput::new().with_placeholder("Watch…"));
        self.debug.input = Some(input);
    }

    fn debug_var(
        &mut self,
        tree: &mut ember_scene::NodeTree,
        list: NodeId,
        var: &Var,
        path: &str,
        held: &BTreeMap<String, Vec<Var>>,
    ) {
        let text = format!("{} = {}", var.name, var.value);
        if !var.has_children {
            add(tree, list, Label::new(format!("   {text}")).with_ellipsis());
            return;
        }
        let mark = if self.debug.open.contains(path) {
            "- "
        } else {
            "+ "
        };
        let action = DebugAction::Open(path.into());
        self.debug_button(tree, list, &format!("{mark}{text}"), action, true);
        for child in held.get(path).into_iter().flatten() {
            let name = format!("   {} = {}", child.name, child.value);
            add(tree, list, Label::new(format!("   {name}")).with_ellipsis());
        }
    }

    fn debug_button(
        &mut self,
        tree: &mut ember_scene::NodeTree,
        parent: NodeId,
        text: &str,
        action: DebugAction,
        flat: bool,
    ) {
        let button = Button::new(text);
        let button = if flat { button.flat() } else { button };
        let id = add(tree, parent, button);
        self.debug.actions.push((id, action));
    }
}

/// A variable as a tool reads it.
fn var_json(var: &Var) -> Value {
    json!({
        "name": var.name,
        "value": var.value,
        "type": var.kind,
        "has_children": var.has_children,
    })
}

impl EditorApp {
    /// The breakpoints and the stop, as `debug_state` gives them.
    pub(super) fn debug_report(&mut self, rendering: &mut dyn RenderingServer) -> Value {
        let breakpoints: serde_json::Map<String, Value> = self
            .debug
            .breakpoints
            .iter()
            .map(|(path, list)| {
                let list: Vec<Value> = list
                    .iter()
                    .map(|b| json!({ "line": b.line, "condition": b.condition }))
                    .collect();
                (path.clone(), Value::Array(list))
            })
            .collect();
        let mut report = json!({
            "playing": self.game_here(),
            "stopped": self.debug.paused(),
            "stop_on_error": self.debug.stop_on_error,
            "breakpoints": breakpoints,
        });
        let Some(stop) = self.debug_stop() else {
            return report;
        };
        let stack: Vec<Value> = stop
            .frames
            .iter()
            .map(|f| {
                json!({
                    "path": f.path,
                    "line": f.line,
                    "function": f.function,
                    "locals": f.locals.iter().map(var_json).collect::<Vec<_>>(),
                    "upvalues": f.upvalues.iter().map(var_json).collect::<Vec<_>>(),
                })
            })
            .collect();
        report["reason"] = json!(reason(&stop));
        report["stack"] = Value::Array(stack);
        // What the script keeps on `self`, which is what is mostly asked.
        if let Ok(this) = self.debug_eval(0, "self", rendering) {
            report["self"] = this.children.iter().map(var_json).collect();
        }
        report
    }

    /// `set_breakpoints`, `debug_state`, `debug_step`, `debug_eval`.
    pub(super) fn bridge_debug(
        &mut self,
        op: &str,
        args: &Value,
        who: &str,
        rendering: &mut dyn RenderingServer,
    ) -> Result<Value, String> {
        match op {
            "set_breakpoints" => {
                if let Some(path) = args["path"].as_str() {
                    let root = self.files_root().ok_or("no game is open")?;
                    if !path.ends_with(".luau") || !root.join(path).is_file() {
                        return Err(format!("`{path}` is not a script of the game"));
                    }
                    let list = breakpoints_of(&args["breakpoints"])?;
                    self.output.push(OutputLine::Info(format!(
                        "Bridge · {who}: {} breakpoint(s) in {path}",
                        list.len()
                    )));
                    self.set_breakpoints(path, list);
                }
                if let Some(on) = args["stop_on_error"].as_bool() {
                    self.set_stop_on_error(on);
                }
                let mut report = self.debug_report(rendering);
                if let Some(map) = report.as_object_mut() {
                    map.retain(|k, _| matches!(k.as_str(), "breakpoints" | "stop_on_error"));
                }
                Ok(report)
            }
            "debug_state" => Ok(self.debug_report(rendering)),
            "debug_step" => {
                let resume = match args["action"].as_str().unwrap_or("continue") {
                    "continue" => Resume::Continue,
                    "over" => Resume::Over,
                    "into" => Resume::Into,
                    "out" => Resume::Out,
                    "stop" => Resume::Stop,
                    other => {
                        return Err(format!(
                            "`action` is continue, over, into, out or stop, not {other}"
                        ));
                    }
                };
                if !self.debug.paused() {
                    return Err("the game is not stopped in a script".into());
                }
                self.debug_go(resume, rendering);
                Ok(self.debug_report(rendering))
            }
            _ => {
                let source = args["expression"]
                    .as_str()
                    .ok_or("`expression` is missing")?;
                let level = args["frame"].as_u64().unwrap_or(0) as usize;
                let answer = self.debug_eval(level, source, rendering)?;
                Ok(json!({
                    "value": answer.value.value,
                    "type": answer.value.kind,
                    "children": answer.children.iter().map(var_json).collect::<Vec<_>>(),
                }))
            }
        }
    }
}

/// `[4, { "line": 9, "condition": "hp < 0" }]`.
fn breakpoints_of(list: &Value) -> Result<Vec<Breakpoint>, String> {
    let wrong = || "`breakpoints` is a list of line numbers, or { line, condition }".to_string();
    list.as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|entry| {
            let line = entry.as_u64().or_else(|| entry["line"].as_u64());
            let line = line.filter(|&l| l > 0).ok_or_else(wrong)?;
            Ok(Breakpoint {
                line: u32::try_from(line).map_err(|_| wrong())?,
                condition: entry["condition"].as_str().map(str::to_string),
            })
        })
        .collect()
}
