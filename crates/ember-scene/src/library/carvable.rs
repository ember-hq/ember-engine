//! `CarvableSprite`: a sprite you cut pixel by pixel (v0.5 C1, ADR-119).
//!
//! It keeps its own copy of its picture and a mask of the pixels still
//! there ([`ember_core::carve`]). A cut clears pixels in the mask and in
//! the copy; once per frame the node sends only the changed part of the
//! picture to the GPU, rebuilds its collision shapes, and, when a cut went
//! all the way through, splits: it keeps the largest piece and spawns a
//! new `CarvableSprite` beside it for each other piece.

use super::canvas::{canvas_item, tint};
use crate::{DrawContext, Node, NodeContext, NodeId};
use ember_core::carve::{
    Carved, Connectivity, ConvexShapes, Mask, PieceSettings, Pieces, PixelRect,
};
use ember_core::math::{Rect, Transform2D};
use ember_core::{Color, Image};
use ember_macros::Node;
use ember_servers::{TextureFilter, TextureId};
use glam::Vec2;

/// Emitted (once a frame at most) after cuts took pixels from `node`:
/// `removed` pixels in all since the last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteCarved {
    pub node: NodeId,
    pub removed: u32,
}

/// Emitted when a cut went through `node`: it kept its largest piece, and
/// `pieces` are the new `CarvableSprite`s made for the others (in the tree
/// by the end of the pass).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteSplit {
    pub node: NodeId,
    pub pieces: Vec<NodeId>,
}

/// A node that gives a physics body convex shapes (v0.5 C1): the
/// pieces in the node's own space, in metres, and a number that changes
/// whenever they do. A rigid body reads it after each frame's cuts and
/// swaps its shapes (`replace_shapes`) when the version moved.
pub trait ConvexShapeSource {
    /// The shapes, in metres, the node's origin at (0, 0), y down like
    /// the node (a y-up physics world flips them, see
    /// [`ember_core::carve::Pieces::to_metres`]).
    fn convex_shapes(&self) -> &ConvexShapes;
    /// Changes each time the shapes change.
    fn shapes_version(&self) -> u64;
}

/// A sprite you can cut pixel by pixel. Its collision shapes follow the
/// cuts, and a cut that goes all the way through splits it in pieces.
///
/// - `texture`: the picture (a PNG). Its pixels with alpha at or above
///   `alpha_threshold` are solid. The node makes its own copy and its own
///   texture: cutting one log leaves the others whole.
/// - `normal_map`: cut along with the picture, so lights still shade the
///   cut faces (ADR-111).
/// - `carved_mask`: optional, a PNG the size of `texture`; its clear
///   pixels start cut (a log already notched). Cuts made while the game
///   runs are not saved in the scene.
/// - The cuts take positions in the node's own space, in pixels (as its
///   children are placed); sizes are texture pixels. Luau's take world
///   positions (`docs/guides/carving.md`).
/// - Under a `StaticBody2D`, `KinematicBody2D` or `Area2D` its solid
///   pixels collide, as boxes that cover them exactly. Its convex pieces
///   for a rigid body are [`ConvexShapeSource`].
#[derive(Node, Debug)]
#[class_name = "CarvableSprite"]
pub struct CarvableSprite {
    name: String,
    #[transform]
    pub transform: Transform2D,
    /// The picture to cut: an image file from the project. The node keeps its
    /// own copy.
    #[export]
    pub texture: String,
    /// A normal map the size of `texture` (ADR-111), cut with it so lights
    /// still shade the cut faces. Empty: lit flat.
    #[export]
    pub normal_map: String,
    /// Optional: a picture the size of `texture` whose clear pixels start
    /// cut, for a log already notched. Empty: the picture starts whole.
    #[export]
    pub carved_mask: String,
    /// Optional: a picture the size of `texture` whose solid pixels carry
    /// weight, like a tree's trunk and limbs. Only they collide; the others
    /// (twigs, needles) snap on the hard ground of a `Matter2D` under a rigid
    /// body and leave litter. A piece with none of them collides whole.
    /// Empty: every pixel collides.
    #[export]
    pub core_mask: String,
    /// Optional: a picture the size of `texture` with what is inside it, like
    /// the pale wood under a tree's bark. A cut shows it on the pixels around
    /// the hole, `inner_depth` deep. Empty: the cut keeps the picture's colours.
    #[export]
    pub inner_texture: String,
    /// How many pixels beside a cut show `inner_texture`.
    #[export]
    pub inner_depth: f32,
    /// On: the picture is centred on the node. Off: its top-left corner is
    /// there.
    #[export]
    pub centered: bool,
    /// Moves the picture from the node's place, in pixels.
    #[export]
    pub offset: Vec2,
    /// Tints the picture: white keeps its colours, and its alpha fades it.
    #[export]
    pub modulate: Color,
    /// Nearest keeps pixel art sharp when it grows. Linear smooths it.
    #[export(enum = "Linear,Nearest")]
    pub filter: TextureFilter,
    /// Pixels at least this opaque (0 to 1) are solid and can be cut; the
    /// others are already empty.
    #[export]
    pub alpha_threshold: f32,
    /// On: a cut that goes all the way through splits the sprite. It keeps
    /// the biggest piece; each other piece becomes a new CarvableSprite
    /// beside it. Off: it stays one node.
    #[export]
    pub splits: bool,
    /// Four: pixels that touch only at a corner are apart, so a thin diagonal
    /// cut goes through. Eight: a corner holds them together.
    #[export(enum = "Four,Eight")]
    pub connectivity: Connectivity,
    /// Pieces smaller than this many pixels are crumbs: a split clears them
    /// instead of making a node for each.
    #[export]
    pub min_piece_area: f32,
    /// How far, in pixels, the collision outline may stray from the pixels to
    /// stay simple. 0 follows every pixel step.
    #[export]
    pub simplify: f32,
    /// Pixels in one metre, for the convex shapes a rigid body takes.
    #[export]
    pub pixels_per_metre: f32,
    #[export]
    pub visible: bool,
    #[export]
    pub z: f32,
    // --- Runtime state (not saved) ---
    /// The picture as loaded, with what cuts laid bare painted in.
    source: Option<Image>,
    /// What is inside it (`inner_texture`), and the path it was read from.
    inner: Option<Image>,
    inner_loaded: String,
    /// The path the core mask was read from.
    core_loaded: String,
    /// The picture now: `source` with cut pixels made clear.
    image: Option<Image>,
    normal_source: Option<Image>,
    normal_image: Option<Image>,
    mask: Mask,
    /// The pixels `core_mask` says carry weight.
    core: Option<Mask>,
    /// What of it collides, as the shapes were last built.
    solid: Mask,
    /// The node's own textures, and the part of each to send again.
    texture_id: Option<TextureId>,
    normal_id: Option<TextureId>,
    upload: Option<PixelRect>,
    /// Pixels cut since the last `carved` signal.
    removed: u32,
    /// Changes with every cut and every new picture.
    cuts: u64,
    /// The mask changed since the shapes were built.
    reshape: bool,
    pieces: Pieces,
    shapes: ConvexShapes,
    rects: Vec<PixelRect>,
    version: u64,
    /// The paths the images came from; a picture the game gave
    /// (`set_image`) has none and stays.
    loaded: (String, String, String),
    set_by_game: bool,
    /// Pieces split off so far (their names count up).
    split_count: u32,
}

impl Default for CarvableSprite {
    fn default() -> Self {
        Self {
            name: "CarvableSprite".into(),
            transform: Transform2D::IDENTITY,
            texture: String::new(),
            normal_map: String::new(),
            carved_mask: String::new(),
            core_mask: String::new(),
            inner_texture: String::new(),
            inner_depth: 1.0,
            centered: true,
            offset: Vec2::ZERO,
            modulate: Color::WHITE,
            filter: TextureFilter::Nearest,
            alpha_threshold: 0.5,
            splits: true,
            connectivity: Connectivity::Four,
            min_piece_area: 6.0,
            simplify: 0.75,
            pixels_per_metre: 100.0,
            visible: true,
            z: 0.0,
            source: None,
            inner: None,
            inner_loaded: String::new(),
            image: None,
            normal_source: None,
            normal_image: None,
            mask: Mask::new(0, 0),
            core: None,
            core_loaded: String::new(),
            solid: Mask::new(0, 0),
            texture_id: None,
            normal_id: None,
            upload: None,
            removed: 0,
            cuts: 0,
            reshape: false,
            pieces: Pieces::default(),
            shapes: ConvexShapes::default(),
            rects: Vec::new(),
            version: 0,
            loaded: Default::default(),
            set_by_game: false,
            split_count: 0,
        }
    }
}

/// A copy keeps the pictures and the mask but not the textures, which
/// belong to the node that made them: the copy makes its own when it
/// next runs.
impl Clone for CarvableSprite {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            transform: self.transform,
            texture: self.texture.clone(),
            normal_map: self.normal_map.clone(),
            carved_mask: self.carved_mask.clone(),
            core_mask: self.core_mask.clone(),
            inner_texture: self.inner_texture.clone(),
            inner_depth: self.inner_depth,
            centered: self.centered,
            offset: self.offset,
            modulate: self.modulate,
            filter: self.filter,
            alpha_threshold: self.alpha_threshold,
            splits: self.splits,
            connectivity: self.connectivity,
            min_piece_area: self.min_piece_area,
            simplify: self.simplify,
            pixels_per_metre: self.pixels_per_metre,
            visible: self.visible,
            z: self.z,
            source: self.source.clone(),
            inner: self.inner.clone(),
            inner_loaded: self.inner_loaded.clone(),
            image: self.image.clone(),
            normal_source: self.normal_source.clone(),
            normal_image: self.normal_image.clone(),
            mask: self.mask.clone(),
            core: self.core.clone(),
            core_loaded: self.core_loaded.clone(),
            solid: self.solid.clone(),
            texture_id: None,
            normal_id: None,
            upload: None,
            removed: 0,
            cuts: self.cuts,
            reshape: self.reshape,
            pieces: self.pieces.clone(),
            shapes: self.shapes.clone(),
            rects: self.rects.clone(),
            version: self.version,
            loaded: self.loaded.clone(),
            set_by_game: self.set_by_game,
            split_count: self.split_count,
        }
    }
}

/// A piece with fewer pixels of core than this collides whole: a stub does
/// not hold a branch up.
const LEAST_CORE: u32 = 12;

/// `image` with the pixels `mask` says are cut made clear, inside `rect`.
fn clear_cut(image: &mut Image, mask: &Mask, rect: PixelRect) {
    let w = image.width();
    let Some(r) = rect.clip(w.min(mask.width()), image.height().min(mask.height())) else {
        return;
    };
    let bytes = image.as_bytes_mut();
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            if !mask.get(x as i32, y as i32) {
                bytes[((y * w + x) * 4 + 3) as usize] = 0;
            }
        }
    }
}

impl CarvableSprite {
    /// A carvable sprite of the picture at `path` (loaded in `ready`).
    pub fn new(path: &str) -> Self {
        Self {
            texture: path.into(),
            ..Self::default()
        }
    }

    /// A carvable sprite of a picture the game made (no file).
    pub fn from_image(image: Image) -> Self {
        let mut s = Self::default();
        s.set_image(image);
        s
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn at(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    /// Builder: cut `normal` (the size of the picture) with it.
    pub fn with_normal_image(mut self, normal: Image) -> Self {
        self.set_normal_image(Some(normal));
        self
    }

    /// Use `image` as the picture, whole again (its alpha says what is
    /// solid). It stays until the game gives another.
    pub fn set_image(&mut self, image: Image) {
        self.set_by_game = true;
        self.core = None;
        self.core_loaded = self.core_mask.clone();
        self.inner = None;
        self.inner_loaded = self.inner_texture.clone();
        self.start(image, None);
    }

    /// Cut `normal` along with the picture; `None` drops it.
    pub fn set_normal_image(&mut self, normal: Option<Image>) {
        self.normal_source = normal;
        self.normal_image = self.normal_source.clone();
        if let Some(n) = &mut self.normal_image {
            clear_cut(n, &self.mask, PixelRect::new(0, 0, n.width(), n.height()));
        }
        self.upload = Some(self.full_rect());
    }

    fn threshold(&self) -> u8 {
        (self.alpha_threshold.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    /// A fresh picture: its mask from its alpha (and `cut`'s), and
    /// everything sent and shaped again.
    fn start(&mut self, image: Image, cut: Option<&Image>) {
        let threshold = self.threshold();
        let (w, h) = (image.width(), image.height());
        let mut mask =
            Mask::from_alpha(w, h, image.as_bytes(), threshold).unwrap_or(Mask::new(0, 0));
        if let Some(cut) = cut.and_then(|c| Mask::from_alpha(w, h, c.as_bytes(), threshold)) {
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    if !cut.get(x, y) {
                        mask.set(x, y, false);
                    }
                }
            }
        }
        self.mask = mask;
        let mut now = image.clone();
        clear_cut(&mut now, &self.mask, PixelRect::new(0, 0, w, h));
        self.source = Some(image);
        self.image = Some(now);
        if let Some(n) = &self.normal_source {
            let mut n = n.clone();
            clear_cut(&mut n, &self.mask, PixelRect::new(0, 0, w, h));
            self.normal_image = Some(n);
        }
        self.upload = Some(PixelRect::new(0, 0, w, h));
        self.reshape = true;
        self.cuts += 1;
    }

    fn full_rect(&self) -> PixelRect {
        PixelRect::new(0, 0, self.mask.width(), self.mask.height())
    }

    /// The picture's size in pixels.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.mask.width() as f32, self.mask.height() as f32)
    }

    /// Where the picture's top-left corner is in the node's space.
    pub fn corner(&self) -> Vec2 {
        if self.centered {
            self.offset - self.size() / 2.0
        } else {
            self.offset
        }
    }

    /// A point in the node's space as a picture pixel position.
    pub fn to_pixel(&self, local: Vec2) -> Vec2 {
        local - self.corner()
    }

    /// A picture pixel position in the node's space.
    pub fn to_local(&self, pixel: Vec2) -> Vec2 {
        pixel + self.corner()
    }

    /// The pixels still there.
    pub fn mask(&self) -> &Mask {
        &self.mask
    }

    /// The picture as it is now (cut pixels clear).
    pub fn image(&self) -> Option<&Image> {
        self.image.as_ref()
    }

    /// The node's own texture, once made.
    pub fn texture_id(&self) -> Option<TextureId> {
        self.texture_id
    }

    /// Whether the picture pixel `(x, y)` is still there.
    pub fn pixel_solid(&self, x: i32, y: i32) -> bool {
        self.mask.get(x, y)
    }

    /// Solid pixels left in the picture rectangle `x, y, w, h` (from the
    /// top-left): how thick the hinge between two notches is.
    pub fn count_solid(&self, x: u32, y: u32, w: u32, h: u32) -> u32 {
        self.mask
            .count_in(ember_core::carve::PixelRect::new(x, y, w, h))
    }

    /// Solid pixels left.
    pub fn area(&self) -> u32 {
        self.mask.area()
    }

    /// Paint what is inside on the pixels beside those cut in `rect`. The
    /// part of the picture it changed.
    fn lay_bare(&mut self, rect: PixelRect) -> PixelRect {
        let (Some(inner), Some(source), Some(image)) =
            (&self.inner, &mut self.source, &mut self.image)
        else {
            return rect;
        };
        let deep = self.inner_depth.clamp(0.0, 32.0);
        let (reach, threshold) = (deep as i32, (self.alpha_threshold * 255.0).round() as u8);
        let (w, h) = (self.mask.width() as i32, self.mask.height() as i32);
        let at = |x: i32, y: i32| ((y * w + x) * 4) as usize;
        let (x0, y0) = (rect.x as i32, rect.y as i32);
        let (x1, y1) = (x0 + rect.w as i32, y0 + rect.h as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                // Only a hole in the picture: what was clear is its outside.
                if self.mask.get(x, y) || source.as_bytes()[at(x, y) + 3] < threshold {
                    continue;
                }
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let (px, py) = (x + dx, y + dy);
                        if ((dx * dx + dy * dy) as f32) > deep * deep || !self.mask.get(px, py) {
                            continue;
                        }
                        let i = at(px, py);
                        let Ok(wood) = <[u8; 4]>::try_from(&inner.as_bytes()[i..i + 4]) else {
                            continue;
                        };
                        if wood[3] >= threshold {
                            source.as_bytes_mut()[i..i + 4].copy_from_slice(&wood);
                            image.as_bytes_mut()[i..i + 4].copy_from_slice(&wood);
                        }
                    }
                }
            }
        }
        let (x0, y0) = ((x0 - reach).max(0), (y0 - reach).max(0));
        let (x1, y1) = ((x1 + reach).min(w), (y1 + reach).min(h));
        PixelRect::new(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    /// Clear what `carved` took from the picture copies, and note it for
    /// the next frame. Returns the pixels taken.
    fn took(&mut self, carved: Carved) -> u32 {
        if let Some(rect) = carved.rect {
            let rect = if carved.removed > 0 {
                self.lay_bare(rect)
            } else {
                rect
            };
            if let Some(img) = &mut self.image {
                clear_cut(img, &self.mask, rect);
            }
            if let Some(n) = &mut self.normal_image {
                clear_cut(n, &self.mask, rect);
            }
            self.upload = Some(self.upload.map_or(rect, |u| u.union(rect)));
            self.removed += carved.removed;
            self.cuts += 1;
            self.reshape = true;
        }
        carved.removed
    }

    /// Cut a disc of `radius` pixels at `center` (node space). The pixels
    /// taken.
    pub fn carve_circle(&mut self, center: Vec2, radius: f32) -> u32 {
        let c = self.mask.carve_circle(self.to_pixel(center), radius);
        self.took(c)
    }

    /// Cut inside a polygon (node space, at least 3 points).
    pub fn carve_polygon(&mut self, points: &[Vec2]) -> u32 {
        let pts: Vec<Vec2> = points.iter().map(|p| self.to_pixel(*p)).collect();
        let c = self.mask.carve_polygon(&pts);
        self.took(c)
    }

    /// Cut a line `width` pixels wide from `a` to `b` (node space): a saw.
    pub fn carve_line(&mut self, a: Vec2, b: Vec2, width: f32) -> u32 {
        let c = self
            .mask
            .carve_line(self.to_pixel(a), self.to_pixel(b), width);
        self.took(c)
    }

    /// Cut the wedge between two rays from `apex` (node space): a notch.
    pub fn carve_wedge(&mut self, apex: Vec2, dir_a: Vec2, dir_b: Vec2) -> u32 {
        let c = self.mask.carve_wedge(self.to_pixel(apex), dir_a, dir_b);
        self.took(c)
    }

    /// One axe stroke from `point` along `direction` (node space): a
    /// V-shaped chip `width` wide and `depth` deep where it meets the
    /// wood ([`Mask::bite`]).
    pub fn bite(&mut self, point: Vec2, direction: Vec2, depth: f32, width: f32) -> u32 {
        let c = self
            .mask
            .bite(self.to_pixel(point), direction, depth, width);
        self.took(c)
    }

    /// A number that changes whenever its pixels do.
    pub(crate) fn cuts(&self) -> u64 {
        self.cuts
    }

    /// Every pixel still there: column, row, and whether its neighbours up
    /// and to the left are there too.
    pub(crate) fn each_pixel(&self, mut f: impl FnMut(u32, u32, bool)) {
        let w = self.mask.width() as usize;
        let pixels = self.mask.as_bytes();
        for (i, _) in pixels.iter().enumerate().filter(|(_, is)| **is != 0) {
            let (x, y) = (i % w, i / w);
            let inner = x > 0 && y > 0 && pixels[i - 1] & pixels[i - w] & pixels[i - w - 1] != 0;
            f(x as u32, y as u32, inner);
        }
    }

    /// Whether it says which of its pixels carry weight.
    pub(crate) fn has_core(&self) -> bool {
        self.core.is_some()
    }

    /// Breaks off the pixels that carry nothing (outside `core_mask`)
    /// where `hits` says that their middle, in the node's space, is in
    /// something hard. The pixels that broke.
    pub fn snap_twigs(&mut self, mut hits: impl FnMut(Vec2) -> bool) -> u32 {
        let Some(core) = &self.core else {
            return 0;
        };
        let corner = self.corner();
        let w = self.mask.width() as usize;
        let mut broken = Vec::new();
        let pixels = self.mask.as_bytes().iter().zip(core.as_bytes());
        for (i, (&is, &carries)) in pixels.enumerate() {
            if is > carries {
                let (x, y) = (i % w, i / w);
                if hits(corner + Vec2::new(x as f32 + 0.5, y as f32 + 0.5)) {
                    broken.push((x as u32, y as u32));
                }
            }
        }
        let mut rect: Option<PixelRect> = None;
        for &(x, y) in &broken {
            self.mask.set(x as i32, y as i32, false);
            let one = PixelRect::new(x, y, 1, 1);
            rect = Some(rect.map_or(one, |r| r.union(one)));
        }
        self.took(Carved {
            removed: broken.len() as u32,
            rect,
        })
    }

    /// The convex pieces, in picture pixels (rebuilt once a frame after
    /// cuts).
    pub fn pieces(&self) -> &Pieces {
        &self.pieces
    }

    /// Rectangles covering the solid pixels exactly, in picture pixels:
    /// what collides today (ADR-119).
    pub fn collision_rects(&self) -> &[PixelRect] {
        &self.rects
    }

    /// The collision boxes in the node's space: `(centre, half size)`.
    pub(crate) fn local_boxes(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        let corner = self.corner();
        self.rects.iter().map(move |r| {
            let half = Vec2::new(r.w as f32, r.h as f32) / 2.0;
            (corner + Vec2::new(r.x as f32, r.y as f32) + half, half)
        })
    }

    /// The pixels that collide: the core's that are left, or all of them
    /// when there is no core, or next to nothing of it.
    fn carrying(&self) -> Mask {
        let Some(core) = &self.core else {
            return self.mask.clone();
        };
        let mut both = self.mask.clone();
        for y in 0..both.height() as i32 {
            for x in 0..both.width() as i32 {
                if !core.get(x, y) {
                    both.set(x, y, false);
                }
            }
        }
        if both.area() < LEAST_CORE {
            return self.mask.clone();
        }
        both
    }

    /// Rebuild the shapes now if cuts changed the mask (the frame does it
    /// itself; a test or a tool without a tree calls this).
    pub fn rebuild_shapes(&mut self) {
        if !self.reshape {
            return;
        }
        self.reshape = false;
        let solid = self.carrying();
        if self.core.is_some() && self.version > 0 && solid == self.solid {
            // Only twigs went: what collides is as it was.
            return;
        }
        self.solid = solid;
        let settings = PieceSettings {
            simplify: self.simplify.max(0.0),
            ..PieceSettings::default()
        };
        self.pieces = self.solid.pieces(&settings);
        let ppm = if self.pixels_per_metre > 0.0 {
            self.pixels_per_metre
        } else {
            100.0
        };
        // The node's origin is at -corner in picture pixels.
        self.shapes = self.pieces.to_metres(-self.corner(), 1.0 / ppm, false);
        self.rects = self.solid.rects();
        self.version += 1;
    }

    /// The paths (texture, normal map, carved mask, core mask, inner texture) when they changed
    /// since they were last loaded: what [`load_images`](Self::load_images)
    /// wants. `None`: the pictures are current.
    pub fn paths_to_load(&self) -> Option<(String, String, String)> {
        let paths = (
            self.texture.clone(),
            self.normal_map.clone(),
            self.carved_mask.clone(),
        );
        (self.loaded != paths && !(self.set_by_game && self.texture.is_empty())).then_some(paths)
    }

    /// The `inner_texture` still to be read: what
    /// [`set_inner_image`](Self::set_inner_image) wants, after the other
    /// pictures. `None`: it is current.
    pub fn inner_to_load(&self) -> Option<String> {
        (self.inner_loaded != self.inner_texture).then(|| self.inner_texture.clone())
    }

    /// Take the picture of what is inside, read from `path`. One that is not
    /// the size of the texture is ignored, and said.
    pub fn set_inner_image(&mut self, path: String, inner: Option<Image>) {
        self.inner_loaded = path;
        self.inner = inner.filter(|i| {
            let size = self.source.as_ref().map(|s| (s.width(), s.height()));
            let fits = size == Some((i.width(), i.height()));
            if !fits {
                ember_core::log_warn!(
                    "⚠️  {}: the inner texture is not the size of the texture; ignored",
                    self.name
                );
            }
            fits
        });
    }

    /// The `core_mask` still to be read: what
    /// [`set_core_image`](Self::set_core_image) wants, after the other
    /// pictures. `None`: it is current.
    pub fn core_to_load(&self) -> Option<String> {
        (self.core_loaded != self.core_mask).then(|| self.core_mask.clone())
    }

    /// Take the picture of what carries weight, read from `path`. One that is
    /// not the size of the texture is ignored, and said.
    pub fn set_core_image(&mut self, path: String, core: Option<Image>) {
        self.core_loaded = path;
        let size = self.source.as_ref().map(|s| (s.width(), s.height()));
        let core = core.filter(|i| {
            let fits = size == Some((i.width(), i.height()));
            if !fits {
                ember_core::log_warn!(
                    "⚠️  {}: the core mask is not the size of the texture; ignored",
                    self.name
                );
            }
            fits
        });
        let threshold = self.threshold();
        self.core =
            core.and_then(|c| Mask::from_alpha(c.width(), c.height(), c.as_bytes(), threshold));
        self.reshape = true;
    }

    fn load_core(&mut self, ctx: &mut NodeContext) {
        // Waits for the texture, whose size it has to match.
        if self.paths_to_load().is_some() {
            return;
        }
        let Some(path) = self.core_to_load() else {
            return;
        };
        let Some(assets) = ctx.assets() else {
            return;
        };
        let (core, _, _) = read_images(
            assets,
            &self.name,
            &(path.clone(), String::new(), String::new()),
        );
        self.set_core_image(path, core);
    }

    fn load_inner(&mut self, ctx: &mut NodeContext) {
        // Waits for the texture, whose size it has to match.
        if self.paths_to_load().is_some() {
            return;
        }
        let Some(path) = self.inner_to_load() else {
            return;
        };
        let Some(assets) = ctx.assets() else {
            return;
        };
        let (inner, _, _) = read_images(
            assets,
            &self.name,
            &(path.clone(), String::new(), String::new()),
        );
        self.set_inner_image(path, inner);
    }

    /// Load what the paths name, when they changed.
    fn load(&mut self, ctx: &mut NodeContext) {
        let Some(paths) = self.paths_to_load() else {
            return;
        };
        let Some(assets) = ctx.assets() else {
            return;
        };
        let images = read_images(assets, &self.name, &paths);
        self.load_images(paths, images);
    }

    /// Take the pictures `paths` named (as [`read_images`] reads them),
    /// so the pixels are there at once: a script that made the node this
    /// frame can count and cut them before its first `process` (v0.5 P1).
    pub fn load_images(
        &mut self,
        paths: (String, String, String),
        (image, normal, cut): (Option<Image>, Option<Image>, Option<Image>),
    ) {
        let fits = |i: &Option<Image>, what: &str| match (i, &image) {
            (Some(i), Some(m)) if (i.width(), i.height()) != (m.width(), m.height()) => {
                ember_core::log_warn!(
                    "⚠️  {}: the {what} is {}×{}, not {}×{} like the texture; ignored",
                    self.name,
                    i.width(),
                    i.height(),
                    m.width(),
                    m.height()
                );
                false
            }
            (i, _) => i.is_some(),
        };
        let normal = fits(&normal, "normal map").then_some(normal).flatten();
        let cut = fits(&cut, "carved mask").then_some(cut).flatten();
        self.loaded = paths;
        self.set_by_game = false;
        // Read again, against the new texture's size.
        self.core = None;
        self.core_loaded.clear();
        self.inner = None;
        self.inner_loaded.clear();
        self.normal_source = normal;
        self.normal_image = None;
        match image {
            Some(image) => self.start(image, cut.as_ref()),
            None => {
                self.source = None;
                self.image = None;
                self.mask = Mask::new(0, 0);
                self.reshape = true;
            }
        }
    }

    /// Send the changed part of the pictures to the GPU, making the
    /// textures first if needed.
    fn send(&mut self, ctx: &mut NodeContext) {
        let Some(rect) = self.upload.take() else {
            return;
        };
        let filter = self.filter;
        let pairs = [
            (self.image.as_ref(), &mut self.texture_id),
            (self.normal_image.as_ref(), &mut self.normal_id),
        ];
        for (image, id) in pairs {
            let Some(image) = image else {
                if let Some(old) = id.take() {
                    ctx.render().destroy_texture(old);
                    ctx.release_texture(old);
                }
                continue;
            };
            let full = rect == PixelRect::new(0, 0, image.width(), image.height());
            if let Some(tex) = *id {
                let part = image.crop(rect.x, rect.y, rect.w, rect.h);
                if !full && ctx.render().update_texture(tex, rect.x, rect.y, &part) {
                    continue;
                }
                if full && ctx.render().update_texture(tex, 0, 0, image) {
                    continue;
                }
                ctx.render().destroy_texture(tex);
                ctx.release_texture(tex);
                *id = None;
            }
            if image.width() == 0 || image.height() == 0 {
                continue;
            }
            match ctx.render().create_texture(image) {
                Ok(tex) => {
                    ctx.render().set_texture_filter(tex, filter);
                    ctx.own_texture(tex);
                    *id = Some(tex);
                }
                Err(e) => ember_core::log_warn!("⚠️  {}: {e}", self.name),
            }
        }
    }

    /// Split off every piece but the largest (crumbs are cleared), as new
    /// sprites beside this one. Their ids.
    fn split(&mut self, ctx: &mut NodeContext) -> Vec<NodeId> {
        let parts = self.mask.components(self.connectivity);
        if parts.len() <= 1 {
            return Vec::new();
        }
        if !self.splits
            && parts
                .iter()
                .skip(1)
                .all(|p| p.area as f32 >= self.min_piece_area)
        {
            return Vec::new();
        }
        let crumb = self.min_piece_area.max(0.0);
        let mut spawned = Vec::new();
        let corner = self.corner();
        let place = self.transform.to_affine();
        for (k, part) in parts.iter().enumerate() {
            let small = k > 0 && (part.area as f32) < crumb;
            if small || (k > 0 && self.splits) {
                // Out of this node: clear its pixels here.
                let r = part.rect;
                for y in 0..r.h as i32 {
                    for x in 0..r.w as i32 {
                        if part.mask.get(x, y) {
                            self.mask.set(x + r.x as i32, y + r.y as i32, false);
                        }
                    }
                }
                self.took(Carved {
                    removed: 0,
                    rect: Some(r),
                });
            }
            if k == 0 || small || !self.splits {
                continue;
            }
            let r = part.rect;
            let cut_out = |img: &Option<Image>| {
                img.as_ref().map(|i| {
                    let mut c = i.crop(r.x, r.y, r.w, r.h);
                    clear_cut(&mut c, &part.mask, PixelRect::new(0, 0, r.w, r.h));
                    c
                })
            };
            let Some(image) = cut_out(&self.source) else {
                continue;
            };
            self.split_count += 1;
            let centre = corner
                + Vec2::new(r.x as f32, r.y as f32)
                + Vec2::new(r.w as f32, r.h as f32) / 2.0;
            let mut piece = CarvableSprite {
                name: format!("{}_{}", self.name, self.split_count),
                // The same picture's name (v0.5 P1), marked as loaded:
                // the piece keeps its cropped pixels.
                texture: self.texture.clone(),
                normal_map: self.normal_map.clone(),
                carved_mask: self.carved_mask.clone(),
                core_mask: self.core_mask.clone(),
                inner_texture: self.inner_texture.clone(),
                inner_depth: self.inner_depth,
                inner_loaded: self.inner_loaded.clone(),
                core_loaded: self.core_loaded.clone(),
                loaded: self.loaded.clone(),
                transform: Transform2D {
                    position: place.transform_point2(centre),
                    ..self.transform
                },
                modulate: self.modulate,
                filter: self.filter,
                alpha_threshold: self.alpha_threshold,
                splits: self.splits,
                connectivity: self.connectivity,
                min_piece_area: self.min_piece_area,
                simplify: self.simplify,
                pixels_per_metre: self.pixels_per_metre,
                visible: self.visible,
                z: self.z,
                ..CarvableSprite::default()
            };
            piece.normal_source = cut_out(&self.normal_source);
            piece.inner = self.inner.as_ref().map(|i| i.crop(r.x, r.y, r.w, r.h));
            piece.set_by_game = true;
            // Its mask is exactly the piece (not the picture's alpha).
            piece.source = Some(image.clone());
            piece.image = Some(image);
            piece.normal_image = piece.normal_source.clone();
            piece.mask = part.mask.clone();
            piece.core = self.core.as_ref().map(|c| c.crop(r));
            piece.upload = Some(piece.full_rect());
            piece.reshape = true;
            piece.rebuild_shapes();
            let id = match ctx.parent_id() {
                Some(parent) => ctx.spawn_child(parent, piece),
                None => ctx.spawn(piece),
            };
            // And the same groups.
            let me = ctx.current_id();
            for group in ctx.tree().groups_of(me).to_vec() {
                ctx.tree().add_to_group(id, &group);
            }
            spawned.push(id);
        }
        spawned
    }

    /// Everything a frame does after cuts: load, split, shapes, upload,
    /// signals.
    fn update(&mut self, ctx: &mut NodeContext) {
        self.load(ctx);
        self.load_core(ctx);
        self.load_inner(ctx);
        let mut pieces = Vec::new();
        if self.reshape && self.removed > 0 {
            pieces = self.split(ctx);
        }
        self.rebuild_shapes();
        self.send(ctx);
        let me = ctx.current_id();
        if self.removed > 0 {
            let removed = std::mem::take(&mut self.removed);
            ctx.emit(SpriteCarved { node: me, removed });
        }
        if !pieces.is_empty() {
            // At the end of the pass: the pieces are in the tree by then.
            ctx.emit_deferred(SpriteSplit { node: me, pieces });
        }
    }

    /// The drawn rectangle in the node's space (`None` without a picture).
    pub fn local_rect(&self) -> Option<Rect> {
        self.image.as_ref()?;
        let (c, s) = (self.corner(), self.size());
        Some(Rect::new(c.x, c.y, s.x, s.y))
    }
}

/// The pictures `paths` (texture, normal map, carved mask) name, read
/// from `assets`; an empty path or a file that cannot be read is `None`
/// (said once, under `name`).
pub fn read_images(
    assets: &ember_assets::AssetServer,
    name: &str,
    paths: &(String, String, String),
) -> (Option<Image>, Option<Image>, Option<Image>) {
    let read = |path: &str| -> Option<Image> {
        if path.is_empty() {
            return None;
        }
        match assets.image(path) {
            Ok(i) => Some(i),
            Err(e) => {
                ember_core::log_warn!("⚠️  {name}: {path}: {e}");
                None
            }
        }
    };
    (read(&paths.0), read(&paths.1), read(&paths.2))
}

impl ConvexShapeSource for CarvableSprite {
    fn convex_shapes(&self) -> &ConvexShapes {
        &self.shapes
    }

    fn shapes_version(&self) -> u64 {
        self.version
    }
}

impl Node for CarvableSprite {
    fn wants_physics_process(&self) -> bool {
        false
    }

    fn z(&self) -> f32 {
        self.z
    }

    fn visible(&self) -> bool {
        self.visible
    }

    /// The picture; without one, a 16×16 square so the editor can pick it.
    fn local_bounds(&self) -> Option<Rect> {
        self.local_rect()
            .or(Some(Rect::new(-8.0, -8.0, 16.0, 16.0)))
    }

    fn ready(&mut self, ctx: &mut NodeContext) {
        self.update(ctx);
    }

    fn process(&mut self, _dt: f32, ctx: &mut NodeContext) {
        self.update(ctx);
    }

    /// Cuts a script made (or a path it set) show in the frame drawn next.
    fn catch_up(&mut self, ctx: &mut NodeContext) {
        self.update(ctx);
    }

    fn draw(&self, ctx: &mut DrawContext) {
        let (Some(texture), Some(dst)) = (self.texture_id, self.local_rect()) else {
            return;
        };
        let src = Rect::new(0.0, 0.0, dst.w, dst.h);
        ctx.render()
            .draw_sprite(texture, dst, Some(src), tint(Color::WHITE, self.modulate));
        if let Some(normal) = self.normal_id {
            ctx.render().draw_normal_map(normal, dst, Some(src));
        }
    }
}

canvas_item!(CarvableSprite, modulate);
