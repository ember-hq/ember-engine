//! Scripts attached to nodes (ADR-068): the tree's side.
//!
//! A script is not a node type. Any node can carry one, set with
//! [`NodeTree::set_script`](crate::NodeTree::set_script) or the
//! `script:` key of an `.escene` entry: the script *extends* that node,
//! and `self` in it is the node. The tree keeps a [`ScriptRef`] per
//! scripted node (plain data, so the tree stays `Send + Sync`) and calls
//! the loop's [`ScriptHost`] after each of the node's own callbacks:
//! `ready`, then `process(dt)` and `physics_process(dt)` every frame.
//!
//! The host is a server, like the `AssetServer`: `ember-scene` knows no
//! Lua. `ember_script::LuaHost` implements it; a game without scripts
//! has none, and scripted nodes then run as plain nodes.
//!
//! A script that fails (to load, or in a callback) is marked failed: its
//! node keeps running without it, and the error is reported once.

use crate::{Node, NodeContext};
use ember_core::Variant;
use std::collections::BTreeMap;

/// Which callback a [`ScriptHost`] is asked to run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Callback {
    Ready,
    Process(f32),
    PhysicsProcess(f32),
}

impl Callback {
    /// The function name a script defines for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Process(_) => "process",
            Self::PhysicsProcess(_) => "physics_process",
        }
    }
}

/// Runs scripts for the tree (ADR-068). Every method takes `&self`, so a
/// host can be reached from inside a script's own callback.
pub trait ScriptHost {
    /// Load `path` (cached per file) and make an instance for one node:
    /// its exported fields start at the script's defaults, then take
    /// `overrides` (the scene file's values). `Err` is the message to
    /// report (`path:line: …`).
    fn instantiate(&self, path: &str, overrides: &BTreeMap<String, Variant>)
    -> Result<u64, String>;

    /// Run `callback` of `instance` on `node`, the node it extends (checked
    /// out of the tree, as for its own callbacks). A script without that
    /// function is `Ok`.
    fn call(
        &self,
        instance: u64,
        callback: Callback,
        node: &mut dyn Node,
        ctx: &mut NodeContext,
    ) -> Result<(), String>;

    /// The current value of an exported field, `None` if the script does
    /// not export `key`.
    fn export(&self, instance: u64, key: &str) -> Option<Variant>;

    /// The names of `instance`'s exported fields, sorted.
    fn exports(&self, instance: u64) -> Vec<String>;

    /// The node is gone: drop the instance.
    fn free(&self, instance: u64);
}

/// A node's script, as the tree keeps it: the file, the scene file's
/// values for its exported fields, and, once `ready` ran, the host's
/// instance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptRef {
    /// The script file, from the project root (`scripts/player.luau`).
    pub path: String,
    /// Values for the script's exported fields, as the scene file wrote
    /// them. Saved back unchanged.
    pub overrides: BTreeMap<String, Variant>,
    instance: Option<u64>,
    failed: bool,
}

impl ScriptRef {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    /// Builder: a value for exported field `key`.
    pub fn with(mut self, key: &str, value: Variant) -> Self {
        self.overrides.insert(key.into(), value);
        self
    }

    /// The host's instance, once the node was readied with a host.
    pub fn instance(&self) -> Option<u64> {
        self.instance
    }

    /// The script failed to load or in a callback: it no longer runs.
    pub fn failed(&self) -> bool {
        self.failed
    }

    pub(crate) fn set_instance(&mut self, instance: Option<u64>) {
        self.instance = instance;
    }

    pub(crate) fn fail(&mut self) {
        self.failed = true;
    }
}
