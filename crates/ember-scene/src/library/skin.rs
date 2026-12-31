//! Skins (ADR-156): a `.eskin` file says, for parts of a skeleton, what
//! each one shows, under a name a `Skeleton2D` picks.

use std::collections::BTreeMap;

use ember_assets::{Asset, AssetError, AssetLoadContext};
use ember_core::Variant;
use serde::{Deserialize, Serialize};

use crate::{NodeId, NodeTree};

/// Properties by node path (from the skeleton).
pub type Skin = BTreeMap<String, BTreeMap<String, Variant>>;

/// The skins of a character:
///
/// ```ron
/// (format: 1, skins: {
///     "knight": { "Hip/Art": { "texture": String("knight/torso.png") } },
/// })
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkinFile {
    format: u32,
    #[serde(default)]
    pub skins: BTreeMap<String, Skin>,
}

impl SkinFile {
    /// A file with no skin yet.
    pub fn new() -> Self {
        Self {
            format: 1,
            skins: BTreeMap::new(),
        }
    }

    /// The file as text.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    pub fn from_ron(text: &str) -> Result<Self, String> {
        let file: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if file.format != 1 {
            return Err(format!("`format: {}` is not known; 1 is", file.format));
        }
        Ok(file)
    }

    /// What `skin` writes on the parts under `skeleton`, and a line for
    /// each thing it names that is not there. The empty name is no skin.
    pub fn values(
        &self,
        tree: &NodeTree,
        skeleton: NodeId,
        skin: &str,
    ) -> (Vec<(NodeId, String, Variant)>, Vec<String>) {
        let (mut values, mut missing) = (Vec::new(), Vec::new());
        if skin.is_empty() {
            return (values, missing);
        }
        let Some(parts) = self.skins.get(skin) else {
            missing.push(format!("no skin {skin:?}"));
            return (values, missing);
        };
        for (path, properties) in parts {
            let Some(node) = tree.find(skeleton, path) else {
                missing.push(format!("no node at {path:?}"));
                continue;
            };
            for (property, value) in properties {
                values.push((node, property.clone(), value.clone()));
            }
        }
        (values, missing)
    }
}

impl Default for SkinFile {
    fn default() -> Self {
        Self::new()
    }
}

impl Asset for SkinFile {
    fn extensions() -> &'static [&'static str] {
        &["eskin"]
    }

    fn load(bytes: &[u8], _ctx: &mut AssetLoadContext) -> Result<Self, AssetError> {
        let text = std::str::from_utf8(bytes).map_err(|e| AssetError::Parse(e.to_string()))?;
        Self::from_ron(text).map_err(AssetError::Parse)
    }
}
