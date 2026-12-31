//! Spine import (ADR-156): a JSON export and its pictures become a scene
//! with a skeleton, its meshes, a `.eanim` and a `.eskin`. Read from the
//! published JSON format; no Spine code.
//!
//! Spine's world has y going up and turns in degrees counter-clockwise;
//! here y goes down and turns are radians clockwise. So every y and every
//! angle changes sign.

mod atlas;
mod timelines;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use ember_core::{Color, Variant};
use ember_scene::animation::{
    ANIMATION_FORMAT, Animation, AnimationFile, AnimationRepeat, CallKey, KeyEase, Track, ValueKey,
};
use ember_scene::{MeshFile, NodeId, SkinFile};
use glam::{Affine2, Vec2};
use serde_json::Value;

use crate::Document;
use atlas::{Atlas, Pictures};
use timelines::{ease, keys, list, number, sample, time};

/// What an import made.
#[derive(Debug, Clone, Default)]
pub struct Imported {
    /// The scene, as a path in the game folder.
    pub scene: String,
    pub bones: usize,
    pub pictures: usize,
    pub animations: usize,
    /// What could not be carried over as it was.
    pub warnings: Vec<String>,
}

impl Imported {
    /// One line, then the warnings.
    pub fn report(&self) -> String {
        let mut out = format!(
            "{}: {} bones, {} pictures, {} animations",
            self.scene, self.bones, self.pictures, self.animations
        );
        for w in &self.warnings {
            out.push_str("\n  warning: ");
            out.push_str(w);
        }
        out
    }
}

/// A name a node or a file can have.
fn clean(name: &str) -> String {
    name.chars()
        .map(|c| match c.is_alphanumeric() || "-_ ".contains(c) {
            true => c,
            false => '_',
        })
        .collect()
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn entries(value: Option<&Value>) -> impl Iterator<Item = (&String, &Value)> {
    value.and_then(Value::as_object).into_iter().flatten()
}

fn colour(hex: &str) -> Color {
    let part = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .map_or(1.0, |v| f32::from(v) / 255.0)
    };
    Color::new(part(0), part(2), part(4), part(6))
}

/// The features a game would silently lose: named, and nothing is made.
fn refused(root: &Value) -> Vec<String> {
    let mut found = BTreeSet::new();
    for (field, what) in [
        ("path", "path constraints"),
        ("transform", "transform constraints"),
        ("physics", "physics constraints"),
    ] {
        if root.get(field).is_some_and(|v| !list(v).is_empty()) {
            found.insert(what);
        }
    }
    for bone in root.get("bones").map_or(&[][..], list) {
        if number(bone, "shearX", 0.0) != 0.0 || number(bone, "shearY", 0.0) != 0.0 {
            found.insert("shear");
        }
        let inherit = text(bone, "inherit").or(text(bone, "transform"));
        if inherit.is_some_and(|i| i != "normal") {
            found.insert("bones that do not inherit their parent's transform");
        }
    }
    if root
        .get("slots")
        .map_or(&[][..], list)
        .iter()
        .any(|s| s.get("dark").is_some())
    {
        found.insert("two-colour tint");
    }
    for (_, skin) in skins(root) {
        for (_, slot) in entries(Some(skin)) {
            for (_, attachment) in entries(Some(slot)) {
                if text(attachment, "type") == Some("clipping") {
                    found.insert("clipping");
                }
            }
        }
    }
    for (_, animation) in entries(root.get("animations")) {
        for (_, bone) in entries(animation.get("bones")) {
            if bone.get("shear").is_some() {
                found.insert("shear");
            }
        }
        for (_, slot) in entries(animation.get("slots")) {
            if slot.get("twoColor").is_some() || slot.get("rgba2").is_some() {
                found.insert("two-colour tint");
            }
        }
        if animation.get("path").is_some() {
            found.insert("path constraints");
        }
        if animation.get("transform").is_some() {
            found.insert("transform constraints");
        }
    }
    found.into_iter().map(String::from).collect()
}

/// The skins by name, from either spelling of the format.
fn skins(root: &Value) -> Vec<(String, &Value)> {
    match root.get("skins") {
        Some(Value::Array(all)) => all
            .iter()
            .filter_map(|s| Some((text(s, "name")?.to_string(), s.get("attachments")?)))
            .collect(),
        other => entries(other).map(|(n, v)| (n.clone(), v)).collect(),
    }
}

struct Bone {
    /// Its path from the skeleton.
    path: String,
    parent: Option<usize>,
    id: NodeId,
    /// The setup pose, in Spine's numbers.
    position: Vec2,
    degrees: f32,
    scale: Vec2,
    /// From its space to the skeleton's, in ours.
    world: Affine2,
}

fn pose(position: Vec2, degrees: f32, scale: Vec2) -> (Vec2, f32, Vec2) {
    (
        Vec2::new(position.x, -position.y),
        -degrees.to_radians(),
        scale,
    )
}

/// The geometry of a mesh attachment.
struct Shape {
    mesh: MeshFile,
    /// Each corner's influences as `(bone, offset, weight)`, for `deform`.
    held: Vec<Vec<(usize, Vec2, f32)>>,
    weighted: bool,
}

/// One node: an attachment a slot can show.
struct Part {
    path: String,
    slot: usize,
    attachment: String,
    held: Vec<Vec<(usize, Vec2, f32)>>,
    weighted: bool,
    corners: usize,
}

struct Import<'a> {
    root: &'a Value,
    version: u32,
    name: String,
    /// The folder made, as a path in the game folder and on disk.
    folder: String,
    disk: PathBuf,
    pictures: Pictures,
    sizes: HashMap<String, Vec2>,
    bones: Vec<Bone>,
    bone_index: HashMap<String, usize>,
    slots: Vec<String>,
    parts: Vec<Part>,
    warnings: BTreeSet<String>,
}

fn failed(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Import<'_> {
    /// Write the picture `name` once; its path in the game and its size.
    fn picture(&mut self, name: &str) -> Result<(String, Vec2), String> {
        let file = format!("{}/images/{}.png", self.folder, clean(name));
        if let Some(&size) = self.sizes.get(&file) {
            return Ok((file, size));
        }
        let image = self.pictures.get(name)?;
        let size = Vec2::new(image.width() as f32, image.height() as f32);
        let disk = self
            .disk
            .join("images")
            .join(format!("{}.png", clean(name)));
        atlas::write_png(&disk, &image)?;
        self.sizes.insert(file.clone(), size);
        Ok((file, size))
    }

    fn bones(&mut self, doc: &mut Document) -> Result<(), String> {
        let skeleton = doc.root();
        for data in self.root.get("bones").map_or(&[][..], list) {
            let name = text(data, "name").ok_or("a bone has no name")?;
            let parent = match text(data, "parent") {
                Some(p) => Some(
                    *self
                        .bone_index
                        .get(p)
                        .ok_or_else(|| format!("bone {name:?} comes before its parent"))?,
                ),
                None => None,
            };
            let position = Vec2::new(number(data, "x", 0.0), number(data, "y", 0.0));
            let degrees = number(data, "rotation", 0.0);
            let scale = Vec2::new(number(data, "scaleX", 1.0), number(data, "scaleY", 1.0));
            let (at, turn, by) = pose(position, degrees, scale);
            let length = number(data, "length", 0.0);
            let under = parent.map_or(skeleton, |p| self.bones[p].id);
            let id = doc
                .add_node_with(
                    under,
                    "Bone2D",
                    &clean(name),
                    &[
                        ("position", Variant::Vec2(at)),
                        ("rotation", Variant::Float(turn.into())),
                        ("scale", Variant::Vec2(by)),
                        ("length", Variant::Float(length.into())),
                        ("rest_position", Variant::Vec2(at)),
                        ("rest_rotation", Variant::Float(turn.into())),
                        ("rest_scale", Variant::Vec2(by)),
                    ],
                )
                .map_err(failed)?;
            let node = doc.tree().get(id).map_or("", |n| n.name()).to_string();
            let local = Affine2::from_scale_angle_translation(by, turn, at);
            let (path, world) = match parent {
                Some(p) => (
                    format!("{}/{node}", self.bones[p].path),
                    self.bones[p].world * local,
                ),
                None => (node, local),
            };
            self.bone_index.insert(name.to_string(), self.bones.len());
            self.bones.push(Bone {
                path,
                parent,
                id,
                position,
                degrees,
                scale,
                world,
            });
        }
        Ok(())
    }

    /// The corners, triangles and weights of a mesh attachment.
    fn shape(&mut self, data: &Value, size: Vec2) -> Result<Shape, String> {
        let values = |key: &str| -> Vec<f32> {
            data.get(key)
                .map_or(&[][..], list)
                .iter()
                .filter_map(Value::as_f64)
                .map(|v| v as f32)
                .collect()
        };
        let (uvs, vertices) = (values("uvs"), values("vertices"));
        let corners = uvs.len() / 2;
        let mut mesh = MeshFile::default();
        mesh.vertices = uvs
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| (p[0] * size.x, p[1] * size.y))
            .collect();
        let indices: Vec<u16> = values("triangles").iter().map(|&i| i as u16).collect();
        mesh.triangles = indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| [t[0], t[1], t[2]])
            .collect();
        let weighted = vertices.len() > uvs.len();
        let mut held = Vec::new();
        if !weighted {
            mesh.points = vertices
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| (p[0], -p[1]))
                .collect();
        } else {
            let mut used: Vec<usize> = Vec::new();
            let mut at = 0;
            let next = |at: &mut usize| {
                let v = vertices.get(*at).copied();
                *at += 1;
                v.ok_or("a weighted mesh ends early")
            };
            for _ in 0..corners {
                let count = next(&mut at)? as usize;
                let mut influences = Vec::new();
                for _ in 0..count {
                    let bone = next(&mut at)? as usize;
                    let offset = Vec2::new(next(&mut at)?, -next(&mut at)?);
                    let weight = next(&mut at)?;
                    if bone >= self.bones.len() {
                        return Err("a mesh names a bone that is not there".into());
                    }
                    influences.push((bone, offset, weight));
                }
                // Where the setup pose puts the corner.
                let place = influences.iter().fold(Vec2::ZERO, |sum, &(b, offset, w)| {
                    sum + self.bones[b].world.transform_point2(offset) * w
                });
                mesh.points.push((place.x, place.y));
                let mut kept = influences.clone();
                kept.sort_by(|a, b| b.2.total_cmp(&a.2));
                if kept.len() > 4 {
                    self.warnings.insert(
                        "corners held by more than four bones keep the strongest four".into(),
                    );
                    kept.truncate(4);
                }
                let all: f32 = kept.iter().map(|k| k.2).sum::<f32>().max(1e-6);
                mesh.weights.push(
                    kept.iter()
                        .map(|&(b, _, w)| {
                            let slot = used.iter().position(|&u| u == b).unwrap_or_else(|| {
                                used.push(b);
                                used.len() - 1
                            });
                            (slot as u16, w / all)
                        })
                        .collect(),
                );
                held.push(influences);
            }
            mesh.bones = used.iter().map(|&b| self.bones[b].path.clone()).collect();
        }
        if mesh.points.len() != mesh.vertices.len() {
            return Err("a mesh's corners and pictures do not match".into());
        }
        Ok(Shape {
            mesh,
            held,
            weighted,
        })
    }

    /// The properties an attachment gives its node.
    #[allow(clippy::type_complexity)]
    fn attachment(
        &mut self,
        name: &str,
        data: &Value,
        file: &str,
    ) -> Result<Option<(&'static str, Vec<(&'static str, Variant)>, Option<Shape>)>, String> {
        let kind = text(data, "type").unwrap_or("region");
        let picture_name = text(data, "path").or(text(data, "name")).unwrap_or(name);
        match kind {
            "region" => {
                let (texture, size) = self.picture(picture_name)?;
                let (at, turn, by) = pose(
                    Vec2::new(number(data, "x", 0.0), number(data, "y", 0.0)),
                    number(data, "rotation", 0.0),
                    Vec2::new(number(data, "scaleX", 1.0), number(data, "scaleY", 1.0)),
                );
                let drawn = Vec2::new(
                    number(data, "width", size.x),
                    number(data, "height", size.y),
                );
                Ok(Some((
                    "Sprite",
                    vec![
                        ("texture", Variant::String(texture)),
                        ("position", Variant::Vec2(at)),
                        ("rotation", Variant::Float(turn.into())),
                        ("scale", Variant::Vec2(by * drawn / size.max(Vec2::ONE))),
                    ],
                    None,
                )))
            }
            "mesh" => {
                let (texture, size) = self.picture(picture_name)?;
                let shape = self.shape(data, size)?;
                let path = self.disk.join("meshes").join(format!("{file}.emesh"));
                std::fs::write(&path, shape.mesh.to_ron()?).map_err(failed)?;
                Ok(Some((
                    "Mesh2D",
                    vec![
                        ("texture", Variant::String(texture)),
                        (
                            "mesh",
                            Variant::String(format!("{}/meshes/{file}.emesh", self.folder)),
                        ),
                    ],
                    Some(shape),
                )))
            }
            other => {
                self.warnings
                    .insert(format!("{other} attachments are left out"));
                Ok(None)
            }
        }
    }

    /// A linked mesh is its parent's geometry with a picture of its own.
    fn linked(&self, data: &Value, slot: &str, skin: &str) -> Value {
        if text(data, "type") != Some("linkedmesh") {
            return data.clone();
        }
        let from = text(data, "skin").unwrap_or(skin);
        let parent = skins(self.root)
            .into_iter()
            .find(|s| s.0 == from || (from == skin && s.0 == "default"))
            .and_then(|(_, s)| s.get(slot)?.get(text(data, "parent")?).cloned());
        let Some(mut whole) = parent else {
            return data.clone();
        };
        for key in ["path", "name"] {
            if let Some(value) = data.get(key) {
                whole[key] = value.clone();
            }
        }
        whole
    }

    /// The nodes the slots show, and the skins.
    fn parts(&mut self, doc: &mut Document) -> Result<SkinFile, String> {
        let skeleton = doc.root();
        let all = skins(self.root);
        let mut file = SkinFile::new();
        let slots = self.root.get("slots").map_or(&[][..], list);
        for (index, slot) in slots.iter().enumerate() {
            let slot_name = text(slot, "name").ok_or("a slot has no name")?.to_string();
            self.slots.push(slot_name.clone());
            let bone = text(slot, "bone")
                .and_then(|b| self.bone_index.get(b).copied())
                .ok_or_else(|| format!("slot {slot_name:?} names no bone"))?;
            // Every attachment any skin has, the default's first.
            let mut names: Vec<String> = Vec::new();
            let mut found: Vec<(String, String, Value)> = Vec::new();
            let mut ordered = all.clone();
            ordered.sort_by_key(|s| s.0 != "default");
            for (skin, attachments) in &ordered {
                for (name, data) in entries(attachments.get(&slot_name)) {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                    found.push((
                        skin.clone(),
                        name.clone(),
                        self.linked(data, &slot_name, skin),
                    ));
                }
            }
            for name in &names {
                let base = found.iter().position(|f| f.1 == *name).unwrap_or(0);
                let node_name = match names.len() {
                    1 => clean(&slot_name),
                    _ => format!("{}_{}", clean(&slot_name), clean(name)),
                };
                let data = found[base].2.clone();
                let Some((class, mut properties, shape)) =
                    self.attachment(name, &data, &node_name)?
                else {
                    continue;
                };
                // An unweighted mesh or a picture moves with its bone; a
                // weighted mesh follows its bones from the skeleton.
                let weighted = shape.as_ref().is_some_and(|s| s.weighted);
                let parent = match weighted {
                    true => skeleton,
                    false => self.bones[bone].id,
                };
                let tint = text(slot, "color").map_or(Color::WHITE, colour);
                properties.push(("modulate", Variant::Color(tint)));
                properties.push(("z", Variant::Float(index as f64)));
                properties.push((
                    "visible",
                    Variant::Bool(text(slot, "attachment") == Some(name)),
                ));
                match text(slot, "blend") {
                    Some("additive") if class == "Sprite" => {
                        properties.push(("blend", Variant::String("Add".into())));
                    }
                    Some("normal") | None => {}
                    Some(other) => {
                        self.warnings
                            .insert(format!("{other} blending is drawn plain here"));
                    }
                }
                let id = doc
                    .add_node_with(parent, class, &node_name, &properties)
                    .map_err(failed)?;
                let node = doc.tree().get(id).map_or("", |n| n.name()).to_string();
                let path = match weighted {
                    true => node,
                    false => format!("{}/{node}", self.bones[bone].path),
                };
                // What each named skin changes on this node.
                for (skin, _, data) in found.iter().filter(|f| f.1 == *name && f.0 != "default") {
                    let other = format!("{node_name}_{}", clean(skin));
                    if let Some((other_class, changed, _)) = self.attachment(name, data, &other)? {
                        if other_class != class {
                            self.warnings.insert(format!(
                                "skin {skin:?} changes what kind of picture {name:?} is: left out"
                            ));
                            continue;
                        }
                        let values = changed
                            .into_iter()
                            .map(|(k, v)| (k.to_string(), v))
                            .collect();
                        file.skins
                            .entry(skin.clone())
                            .or_default()
                            .insert(path.clone(), values);
                    }
                }
                // A picture only named skins have: the others show nothing.
                if !found.iter().any(|f| f.1 == *name && f.0 == "default") {
                    for (skin, _) in all.iter().filter(|s| s.0 != "default") {
                        if !found.iter().any(|f| f.1 == *name && f.0 == *skin) {
                            file.skins
                                .entry(skin.clone())
                                .or_default()
                                .entry(path.clone())
                                .or_default()
                                .insert("visible".into(), Variant::Bool(false));
                        }
                    }
                }
                let (held, corners) = shape.map_or((Vec::new(), 0), |s| {
                    let corners = s.mesh.vertices.len();
                    (s.held, corners)
                });
                self.parts.push(Part {
                    path,
                    slot: index,
                    attachment: name.clone(),
                    held,
                    weighted,
                    corners,
                });
            }
        }
        Ok(file)
    }

    /// Two-bone IK becomes a `Reach2D` whose own place is where the target
    /// bone is.
    fn reaches(&mut self, doc: &mut Document) -> Result<HashMap<String, String>, String> {
        let skeleton = doc.root();
        let mut made = HashMap::new();
        for ik in self.root.get("ik").map_or(&[][..], list) {
            let name = text(ik, "name").unwrap_or("ik").to_string();
            let chain: Vec<usize> = ik
                .get("bones")
                .map_or(&[][..], list)
                .iter()
                .filter_map(|b| self.bone_index.get(b.as_str()?).copied())
                .collect();
            let target = text(ik, "target").and_then(|t| self.bone_index.get(t).copied());
            let (&[upper, lower], Some(target)) = (chain.as_slice(), target) else {
                self.warnings
                    .insert(format!("IK {name:?} is not of two bones: left out"));
                continue;
            };
            if self.bones[lower].parent != Some(upper) {
                self.warnings.insert(format!(
                    "IK {name:?} is not of a bone and its child: left out"
                ));
                continue;
            }
            let bend = ik
                .get("bendPositive")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let id = doc
                .add_node_with(
                    skeleton,
                    "Reach2D",
                    &clean(&name),
                    &[
                        (
                            "bone",
                            Variant::String(format!("../{}", self.bones[lower].path)),
                        ),
                        (
                            "target",
                            Variant::String(format!("../{}", self.bones[target].path)),
                        ),
                        ("flip", Variant::Bool(bend)),
                        ("weight", Variant::Float(number(ik, "mix", 1.0).into())),
                    ],
                )
                .map_err(failed)?;
            let node = doc.tree().get(id).map_or("", |n| n.name()).to_string();
            made.insert(name, node);
        }
        Ok(made)
    }

    fn bone_tracks(&mut self, data: &Value, tracks: &mut Vec<Track>) {
        for (name, timelines) in entries(data.get("bones")) {
            let Some(&i) = self.bone_index.get(name) else {
                continue;
            };
            let bone = &self.bones[i];
            let mut add = |property: &str, keys: Vec<ValueKey>| {
                if !keys.is_empty() {
                    tracks.push(Track::Value {
                        node: bone.path.clone(),
                        property: property.into(),
                        keys,
                    });
                }
            };
            // Version 3 keys an angle, and turns the shorter way.
            if let Some(timeline) = timelines.get("rotate") {
                let timeline = list(timeline);
                let field = match timeline.iter().any(|k| k.get("angle").is_some()) {
                    true => "angle",
                    false => "value",
                };
                let mut turned = timeline.to_vec();
                if self.version < 4 {
                    let mut last: Option<f32> = None;
                    for key in &mut turned {
                        let mut v = number(key, field, 0.0);
                        if let Some(last) = last {
                            v = last + (v - last + 180.0).rem_euclid(360.0) - 180.0;
                        }
                        last = Some(v);
                        key[field] = v.into();
                    }
                }
                let setup = bone.degrees;
                add(
                    "rotation",
                    keys(&turned, &[(field, 0.0)], self.version, |v| {
                        Variant::Float((-(setup + v[0]).to_radians()).into())
                    }),
                );
            }
            for (property, whole, one, or) in [
                ("position", "translate", ["translatex", "translatey"], 0.0),
                ("scale", "scale", ["scalex", "scaley"], 1.0),
            ] {
                let (setup, scale) = (bone.position, bone.scale);
                let value = move |v: &[f32]| {
                    Variant::Vec2(match property {
                        "position" => Vec2::new(setup.x + v[0], -(setup.y + v[1])),
                        _ => scale * Vec2::new(v[0], v[1]),
                    })
                };
                if let Some(timeline) = timelines.get(whole) {
                    add(
                        property,
                        keys(list(timeline), &[("x", or), ("y", or)], self.version, value),
                    );
                    continue;
                }
                // One axis at a time: joined, straight between keys.
                let axes = one.map(|a| timelines.get(a).map_or(&[][..], list));
                let mut times: Vec<f32> = axes.iter().flat_map(|a| a.iter().map(time)).collect();
                if times.is_empty() {
                    continue;
                }
                times.sort_by(f32::total_cmp);
                times.dedup();
                self.warnings
                    .insert("a timeline of one axis is read without its curves".into());
                add(
                    property,
                    times
                        .into_iter()
                        .map(|at| ValueKey {
                            at,
                            value: value(&[
                                sample(axes[0], "value", or, at),
                                sample(axes[1], "value", or, at),
                            ]),
                            ease: KeyEase::Linear,
                        })
                        .collect(),
                );
            }
        }
    }

    fn slot_tracks(&mut self, data: &Value, tracks: &mut Vec<Track>) {
        for (name, timelines) in entries(data.get("slots")) {
            let Some(slot) = self.slots.iter().position(|s| s == name) else {
                continue;
            };
            let setup = self
                .root
                .get("slots")
                .map_or(&[][..], list)
                .get(slot)
                .cloned()
                .unwrap_or_default();
            for part in self.parts.iter().filter(|p| p.slot == slot) {
                if let Some(timeline) = timelines.get("attachment") {
                    let shows = |n: Option<&str>| n == Some(part.attachment.as_str());
                    let mut keys: Vec<ValueKey> = list(timeline)
                        .iter()
                        .map(|k| ValueKey {
                            at: time(k),
                            value: Variant::Bool(shows(text(k, "name"))),
                            ease: KeyEase::Hold,
                        })
                        .collect();
                    if keys.first().is_some_and(|k| k.at > 0.0) {
                        keys.insert(
                            0,
                            ValueKey {
                                at: 0.0,
                                value: Variant::Bool(shows(text(&setup, "attachment"))),
                                ease: KeyEase::Hold,
                            },
                        );
                    }
                    tracks.push(Track::Value {
                        node: part.path.clone(),
                        property: "visible".into(),
                        keys,
                    });
                }
                let tint = text(&setup, "color").map_or(Color::WHITE, colour);
                for kind in ["color", "rgba", "rgb", "alpha"] {
                    let Some(timeline) = timelines.get(kind) else {
                        continue;
                    };
                    let timeline = list(timeline);
                    let read = |k: &Value| match kind {
                        "alpha" => Color::new(tint.r, tint.g, tint.b, number(k, "value", 1.0)),
                        "rgb" => {
                            let c = text(k, "color").map_or(tint, colour);
                            Color::new(c.r, c.g, c.b, tint.a)
                        }
                        _ => text(k, "color").map_or(tint, colour),
                    };
                    let keys = timeline
                        .iter()
                        .enumerate()
                        .map(|(i, k)| {
                            let now = read(k);
                            let ease = timeline.get(i + 1).map_or(KeyEase::Linear, |next| {
                                let then = read(next);
                                let (channel, range) = match kind {
                                    "alpha" => (0, (now.a, then.a)),
                                    _ => (0, (now.r, then.r)),
                                };
                                ease(k, time(next), channel, range, self.version)
                            });
                            ValueKey {
                                at: time(k),
                                value: Variant::Color(now),
                                ease,
                            }
                        })
                        .collect();
                    tracks.push(Track::Value {
                        node: part.path.clone(),
                        property: "modulate".into(),
                        keys,
                    });
                }
            }
        }
    }

    /// Draw order changes become `z` keys.
    fn order_tracks(&mut self, data: &Value, tracks: &mut Vec<Track>) {
        let Some(timeline) = data.get("drawOrder").or(data.get("draworder")) else {
            return;
        };
        let count = self.slots.len();
        // At each key, where each slot is drawn.
        let orders: Vec<(f32, Vec<usize>)> = list(timeline)
            .iter()
            .map(|key| {
                let mut order = vec![None; count];
                let mut rest = Vec::new();
                let mut next = 0;
                let mut moved: Vec<(usize, i64)> = key
                    .get("offsets")
                    .map_or(&[][..], list)
                    .iter()
                    .filter_map(|o| {
                        let slot = text(o, "slot")?;
                        let at = self.slots.iter().position(|s| s == slot)?;
                        Some((at, number(o, "offset", 0.0) as i64))
                    })
                    .collect();
                moved.sort_unstable();
                for (slot, offset) in moved {
                    while next < slot {
                        rest.push(next);
                        next += 1;
                    }
                    let to = (next as i64 + offset).clamp(0, count as i64 - 1) as usize;
                    order[to] = Some(next);
                    next += 1;
                }
                rest.extend(next..count);
                let mut left = rest.into_iter().rev();
                for place in order.iter_mut().rev() {
                    if place.is_none() {
                        *place = left.next();
                    }
                }
                let mut z = vec![0; count];
                for (at, slot) in order.iter().enumerate() {
                    if let Some(slot) = slot {
                        z[*slot] = at;
                    }
                }
                (time(key), z)
            })
            .collect();
        for part in &self.parts {
            if orders.iter().all(|o| o.1[part.slot] == part.slot) {
                continue;
            }
            let held = |at: f32, z: usize| ValueKey {
                at,
                value: Variant::Float(z as f64),
                ease: KeyEase::Hold,
            };
            let mut keys: Vec<ValueKey> = orders
                .iter()
                .map(|(at, z)| held(*at, z[part.slot]))
                .collect();
            if keys.first().is_some_and(|k| k.at > 0.0) {
                keys.insert(0, held(0.0, part.slot));
            }
            tracks.push(Track::Value {
                node: part.path.clone(),
                property: "z".into(),
                keys,
            });
        }
    }

    /// Mesh corners moved by hand.
    fn deform_tracks(&mut self, data: &Value, tracks: &mut Vec<Track>) {
        // (slot, attachment, keys), from either spelling.
        let mut found: Vec<(&str, &str, &[Value])> = Vec::new();
        for (_, skin) in entries(data.get("deform")) {
            for (slot, attachments) in entries(Some(skin)) {
                for (name, keys) in entries(Some(attachments)) {
                    found.push((slot, name, list(keys)));
                }
            }
        }
        for (_, skin) in entries(data.get("attachments")) {
            for (slot, attachments) in entries(Some(skin)) {
                for (name, timelines) in entries(Some(attachments)) {
                    if let Some(keys) = timelines.get("deform") {
                        found.push((slot, name, list(keys)));
                    }
                }
            }
        }
        for (slot, name, timeline) in found {
            let part = self
                .parts
                .iter()
                .find(|p| self.slots[p.slot] == slot && p.attachment == name && p.corners > 0);
            let Some(part) = part else {
                continue;
            };
            let keys = timeline
                .iter()
                .enumerate()
                .map(|(i, key)| {
                    // The numbers from `offset` on; the rest are zero.
                    let start = number(key, "offset", 0.0) as usize;
                    let given: Vec<f32> = key
                        .get("vertices")
                        .map_or(&[][..], list)
                        .iter()
                        .filter_map(Value::as_f64)
                        .map(|v| v as f32)
                        .collect();
                    let at = |i: usize| {
                        i.checked_sub(start)
                            .and_then(|i| given.get(i))
                            .copied()
                            .unwrap_or(0.0)
                    };
                    let mut next = 0;
                    let mut pair = || {
                        let v = Vec2::new(at(next), -at(next + 1));
                        next += 2;
                        v
                    };
                    let moves: Vec<Variant> = (0..part.corners)
                        .map(|corner| match part.weighted {
                            false => Variant::Vec2(pair()),
                            true => Variant::Vec2(part.held[corner].iter().fold(
                                Vec2::ZERO,
                                |sum, &(bone, _, w)| {
                                    sum + self.bones[bone].world.transform_vector2(pair()) * w
                                },
                            )),
                        })
                        .collect();
                    ValueKey {
                        at: time(key),
                        value: Variant::Array(moves),
                        ease: timeline.get(i + 1).map_or(KeyEase::Linear, |next| {
                            // Its curve runs from 0 to 1 between keys.
                            ease(key, time(next), 0, (0.0, 1.0), self.version)
                        }),
                    }
                })
                .collect();
            tracks.push(Track::Value {
                node: part.path.clone(),
                property: "deform".into(),
                keys,
            });
        }
    }

    fn animations(&mut self, reaches: &HashMap<String, String>) -> AnimationFile {
        let mut file = AnimationFile {
            format: ANIMATION_FORMAT,
            ..AnimationFile::default()
        };
        for (name, data) in entries(self.root.get("animations")) {
            let mut tracks = Vec::new();
            self.bone_tracks(data, &mut tracks);
            self.slot_tracks(data, &mut tracks);
            self.order_tracks(data, &mut tracks);
            self.deform_tracks(data, &mut tracks);
            for (ik, timeline) in entries(data.get("ik")) {
                let Some(node) = reaches.get(ik) else {
                    continue;
                };
                let timeline = list(timeline);
                tracks.push(Track::Value {
                    node: node.clone(),
                    property: "weight".into(),
                    keys: keys(timeline, &[("mix", 1.0)], self.version, |v| {
                        Variant::Float(v[0].into())
                    }),
                });
                tracks.push(Track::Value {
                    node: node.clone(),
                    property: "flip".into(),
                    keys: timeline
                        .iter()
                        .map(|k| ValueKey {
                            at: time(k),
                            value: Variant::Bool(
                                k.get("bendPositive")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(true),
                            ),
                            ease: KeyEase::Hold,
                        })
                        .collect(),
                });
            }
            let events = data.get("events").map_or(&[][..], list);
            if !events.is_empty() {
                tracks.push(Track::Call {
                    node: ".".into(),
                    keys: events
                        .iter()
                        .filter_map(|e| {
                            Some(CallKey {
                                at: time(e),
                                method: text(e, "name")?.to_string(),
                                args: Vec::new(),
                            })
                        })
                        .collect(),
                });
            }
            let length = tracks
                .iter()
                .flat_map(|t| match t {
                    Track::Value { keys, .. } => keys.iter().map(|k| k.at).collect(),
                    Track::Call { keys, .. } => keys.iter().map(|k| k.at).collect::<Vec<_>>(),
                    _ => Vec::new(),
                })
                .fold(0.0, f32::max);
            file.animations.insert(
                name.clone(),
                Animation {
                    length,
                    repeat: AnimationRepeat::Loop,
                    tracks,
                },
            );
        }
        file
    }
}

/// Make `<into>/<name>.escene` and what goes with it in the game at
/// `game` from the Spine JSON export at `json`. The pictures come from
/// the `.atlas` beside it, or from an `images` folder. `into` empty:
/// `spine/<name>`.
pub fn import(game: &Path, json: &Path, into: &str) -> Result<Imported, String> {
    let source = std::fs::read_to_string(json).map_err(|e| format!("{}: {e}", json.display()))?;
    let root: Value = serde_json::from_str(&source).map_err(|e| {
        format!(
            "{}: not a JSON export ({e}); export as JSON from Spine",
            json.display()
        )
    })?;
    if root.get("bones").is_none() {
        return Err(format!("{}: not a Spine skeleton", json.display()));
    }
    let lost = refused(&root);
    if !lost.is_empty() {
        return Err(format!(
            "this skeleton uses what cannot be imported: {}",
            lost.join(", ")
        ));
    }
    let name = clean(&json.file_stem().unwrap_or_default().to_string_lossy());
    let folder = match into.trim_matches('/') {
        "" => format!("spine/{name}"),
        other => other.to_string(),
    };
    if Path::new(&folder)
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err("the folder must be inside the game".into());
    }
    let disk = game.join(&folder);
    let scene = format!("{folder}/{name}.escene");
    if game.join(&scene).exists() {
        return Err(format!("{scene} is there already: choose another folder"));
    }
    let beside = json.parent().unwrap_or_else(|| Path::new("."));
    let atlas = [format!("{name}.atlas"), format!("{name}.atlas.txt")]
        .into_iter()
        .map(|f| beside.join(f))
        .find(|p| p.is_file())
        .or_else(|| {
            let mut all = std::fs::read_dir(beside).ok()?.flatten().map(|e| e.path());
            all.find(|p| p.extension().is_some_and(|e| e == "atlas"))
        });
    let pictures = match atlas {
        Some(path) => Pictures::Atlas(Atlas::read(&path)?),
        None => {
            let images = root
                .get("skeleton")
                .and_then(|s| text(s, "images"))
                .unwrap_or("./images/");
            Pictures::Folder(beside.join(images))
        }
    };
    let version = root
        .get("skeleton")
        .and_then(|s| text(s, "spine"))
        .and_then(|v| v.split('.').next()?.parse().ok())
        .unwrap_or(4);
    let made = !disk.exists();
    let result = build(game, &root, version, name, folder, disk.clone(), pictures);
    if result.is_err() && made {
        let _ = std::fs::remove_dir_all(&disk);
    }
    result
}

fn build(
    game: &Path,
    root: &Value,
    version: u32,
    name: String,
    folder: String,
    disk: PathBuf,
    pictures: Pictures,
) -> Result<Imported, String> {
    let scene = format!("{folder}/{name}.escene");
    for sub in ["images", "meshes"] {
        std::fs::create_dir_all(disk.join(sub)).map_err(failed)?;
    }
    std::fs::write(
        game.join(&scene),
        format!(
            "(\n    format: 1,\n    uid: \"uid://spine_{}\",\n    nodes: [\n        (name: \"{name}\", class: \"Skeleton2D\"),\n    ],\n)\n",
            name.replace([' ', '-'], "_").to_lowercase()
        ),
    )
    .map_err(failed)?;
    let mut doc = Document::open_with(
        game.join(&scene),
        ember_scene::builtin_classes(),
        ember_assets::AssetServer::new(game).map_err(failed)?,
    )
    .map_err(failed)?;
    let mut import = Import {
        root,
        version,
        name,
        folder,
        disk,
        pictures,
        sizes: HashMap::new(),
        bones: Vec::new(),
        bone_index: HashMap::new(),
        slots: Vec::new(),
        parts: Vec::new(),
        warnings: BTreeSet::new(),
    };
    import.bones(&mut doc)?;
    let skin_file = import.parts(&mut doc)?;
    let reaches = import.reaches(&mut doc)?;
    let animations = import.animations(&reaches);
    let skeleton = doc.root();
    let (folder, name) = (import.folder.clone(), import.name.clone());
    let set = |doc: &mut Document, key: &str, value: String| {
        doc.set_property(skeleton, key, &Variant::String(value))
            .map_err(failed)
    };
    if !skin_file.skins.is_empty() {
        let file = format!("{folder}/{name}.eskin");
        std::fs::write(game.join(&file), skin_file.to_ron()?).map_err(failed)?;
        set(&mut doc, "skins", file)?;
    }
    if !animations.animations.is_empty() {
        let file = format!("{folder}/{name}.eanim");
        std::fs::write(game.join(&file), animations.to_ron()?).map_err(failed)?;
        let first = ["idle", "Idle"]
            .into_iter()
            .find(|n| animations.animations.contains_key(*n))
            .map(String::from)
            .or_else(|| animations.animations.keys().next().cloned())
            .unwrap_or_default();
        doc.add_node_with(
            skeleton,
            "AnimationPlayer",
            "Player",
            &[
                ("file", Variant::String(file)),
                ("autoplay", Variant::String(first)),
            ],
        )
        .map_err(failed)?;
    }
    doc.save().map_err(failed)?;
    let mut warnings: Vec<String> = import.warnings.into_iter().collect();
    warnings.sort();
    Ok(Imported {
        scene,
        bones: import.bones.len(),
        pictures: import.parts.len(),
        animations: animations.animations.len(),
        warnings,
    })
}
