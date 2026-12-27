//! The pixel mask: which pixels of a carvable picture are still there.

use super::PixelRect;

/// Which neighbours join two solid pixels into one piece
/// ([`Mask::components`]).
///
/// - [`Connectivity::Four`] (the default): only pixels that share a side.
///   Two pixels that touch only at a corner are separate pieces, so a
///   cut one pixel wide on a diagonal goes all the way through. This is
///   what the outlines do too: they never pass through a corner.
/// - [`Connectivity::Eight`]: corners join pixels as well. A piece may
///   then have more than one outline (blobs held by a corner), and it is
///   still one object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Connectivity {
    #[default]
    Four,
    Eight,
}

impl Connectivity {
    /// The names a scene file and the inspector use.
    pub const NAMES: [&'static str; 2] = ["Four", "Eight"];
}

impl crate::VariantValue for Connectivity {
    fn to_variant(&self) -> crate::Variant {
        crate::Variant::String(Self::NAMES[*self as usize].into())
    }

    fn from_variant(v: &crate::Variant) -> Option<Self> {
        match v.as_str()? {
            "Four" => Some(Self::Four),
            "Eight" => Some(Self::Eight),
            _ => None,
        }
    }
}

/// A grid of solid or empty pixels, `width × height`, row by row from the
/// top-left (y grows down, like the picture it belongs to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    /// 1 solid, 0 empty, `y * width + x`.
    px: Vec<u8>,
}

/// One connected piece of a mask ([`Mask::components`]): its own mask,
/// cropped to its bounds, and where that crop sits in the source mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    /// The piece's pixels, cropped to `rect`.
    pub mask: Mask,
    /// Where `mask` sits in the mask it came from.
    pub rect: PixelRect,
    /// Its solid pixels.
    pub area: u32,
}

impl Mask {
    /// An empty mask (no solid pixel).
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            px: vec![0; (width * height) as usize],
        }
    }

    /// A mask with every pixel solid.
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            px: vec![1; (width * height) as usize],
        }
    }

    /// The solid pixels of an RGBA8 picture: those whose alpha is at
    /// least `threshold` (1 keeps every pixel that shows at all). `None`
    /// when `rgba` is not `width × height × 4` bytes.
    pub fn from_alpha(width: u32, height: u32, rgba: &[u8], threshold: u8) -> Option<Self> {
        if rgba.len() != (width * height * 4) as usize {
            return None;
        }
        let threshold = threshold.max(1);
        let px = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (c[3] >= threshold) as u8)
            .collect();
        Some(Self { width, height, px })
    }

    /// A mask from rows of text, `#` solid and anything else empty (for
    /// tests and examples). Every row must be as long as the first.
    pub fn from_rows(rows: &[&str]) -> Self {
        let height = rows.len() as u32;
        let width = rows.first().map_or(0, |r| r.len()) as u32;
        let mut m = Self::new(width, height);
        for (y, row) in rows.iter().enumerate() {
            assert_eq!(row.len() as u32, width, "row {y} is not {width} long");
            for (x, c) in row.bytes().enumerate() {
                m.px[y * width as usize + x] = (c == b'#') as u8;
            }
        }
        m
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Whether the pixel at `(x, y)` is solid; `false` outside the mask.
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && (x as u32) < self.width
            && (y as u32) < self.height
            && self.px[(y as u32 * self.width + x as u32) as usize] != 0
    }

    /// Make the pixel at `(x, y)` solid or empty; nothing outside.
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, solid: bool) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.px[(y as u32 * self.width + x as u32) as usize] = solid as u8;
        }
    }

    /// The row-major pixels, 1 solid and 0 empty.
    pub fn as_bytes(&self) -> &[u8] {
        &self.px
    }

    /// How many pixels are solid.
    pub fn area(&self) -> u32 {
        self.px.iter().map(|&p| p as u32).sum()
    }

    /// Whether no pixel is solid.
    pub fn is_empty(&self) -> bool {
        self.px.iter().all(|&p| p == 0)
    }

    /// Solid pixels inside `rect` (clipped to the mask). A game measures
    /// a hinge with it: the solid pixels left in a row or column between
    /// two cuts.
    pub fn count_in(&self, rect: PixelRect) -> u32 {
        let Some(r) = rect.clip(self.width, self.height) else {
            return 0;
        };
        let mut n = 0;
        for y in r.y..r.y + r.h {
            let row = (y * self.width) as usize;
            n += self.px[row + r.x as usize..row + (r.x + r.w) as usize]
                .iter()
                .map(|&p| p as u32)
                .sum::<u32>();
        }
        n
    }

    /// The smallest rectangle holding every solid pixel, `None` when
    /// empty.
    pub fn bounds(&self) -> Option<PixelRect> {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..self.height {
            let row = &self.px[(y * self.width) as usize..((y + 1) * self.width) as usize];
            let Some(first) = row.iter().position(|&p| p != 0) else {
                continue;
            };
            let last = row.iter().rposition(|&p| p != 0).unwrap_or(first);
            x0 = x0.min(first as u32);
            x1 = x1.max(last as u32 + 1);
            y0 = y0.min(y);
            y1 = y + 1;
        }
        (x0 != u32::MAX).then(|| PixelRect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// The pixels inside `rect` as a new mask (clipped to this one).
    pub fn crop(&self, rect: PixelRect) -> Mask {
        let Some(r) = rect.clip(self.width, self.height) else {
            return Mask::new(0, 0);
        };
        let mut out = Mask::new(r.w, r.h);
        for y in 0..r.h {
            let src = ((r.y + y) * self.width + r.x) as usize;
            let dst = (y * r.w) as usize;
            out.px[dst..dst + r.w as usize].copy_from_slice(&self.px[src..src + r.w as usize]);
        }
        out
    }

    /// Clear every pixel `keep` says no to, inside `rect`; the cleared
    /// pixels' bounds (`None`: nothing changed). The carving shapes are
    /// built on it: `keep(x, y)` sees the pixel's centre.
    pub(crate) fn clear_where(
        &mut self,
        rect: PixelRect,
        mut cut: impl FnMut(f32, f32) -> bool,
    ) -> super::Carved {
        let mut carved = super::Carved::default();
        let Some(r) = rect.clip(self.width, self.height) else {
            return carved;
        };
        for y in r.y..r.y + r.h {
            let row = (y * self.width) as usize;
            for x in r.x..r.x + r.w {
                let p = &mut self.px[row + x as usize];
                if *p != 0 && cut(x as f32 + 0.5, y as f32 + 0.5) {
                    *p = 0;
                    carved.add(x, y);
                }
            }
        }
        carved
    }

    /// The runs of solid pixels in row `y`: `(x0, x1)`, end excluded.
    fn row_runs(&self, y: u32, out: &mut Vec<(u32, u32)>) {
        let row = &self.px[(y * self.width) as usize..((y + 1) * self.width) as usize];
        let mut x = 0;
        while x < self.width {
            if row[x as usize] == 0 {
                x += 1;
                continue;
            }
            let start = x;
            while x < self.width && row[x as usize] != 0 {
                x += 1;
            }
            out.push((start, x));
        }
    }

    /// The connected pieces, largest first (ties: the one whose first
    /// pixel comes first, row by row). See [`Connectivity`].
    ///
    /// Done on runs of solid pixels, not pixel by pixel: each row's runs
    /// join the runs above them that they touch (union–find), so the cost
    /// follows the number of runs.
    pub fn components(&self, connectivity: Connectivity) -> Vec<Component> {
        let reach = match connectivity {
            Connectivity::Four => 0,
            Connectivity::Eight => 1,
        };
        // Every run: (y, x0, x1); `parent` is the union–find forest.
        let mut runs: Vec<(u32, u32, u32)> = Vec::new();
        let mut parent: Vec<u32> = Vec::new();
        fn find(parent: &mut [u32], mut i: u32) -> u32 {
            while parent[i as usize] != i {
                let up = parent[parent[i as usize] as usize];
                parent[i as usize] = up;
                i = up;
            }
            i
        }
        let mut row = Vec::new();
        let mut above = 0..0;
        for y in 0..self.height {
            row.clear();
            self.row_runs(y, &mut row);
            let first = runs.len();
            let mut j = above.start;
            for &(x0, x1) in &row {
                let id = runs.len() as u32;
                runs.push((y, x0, x1));
                parent.push(id);
                // Runs above that end before this one starts (with reach)
                // touch none of the later ones either.
                while j < above.end && runs[j].2 + reach <= x0 {
                    j += 1;
                }
                let mut k = j;
                while k < above.end && runs[k].1 < x1 + reach {
                    let (a, b) = (find(&mut parent, id), find(&mut parent, k as u32));
                    if a != b {
                        // The older root wins: labels follow scan order.
                        let (lo, hi) = (a.min(b), a.max(b));
                        parent[hi as usize] = lo;
                    }
                    k += 1;
                }
            }
            above = first..runs.len();
        }
        // Group the runs by root, in scan order of the roots.
        let mut slot: Vec<u32> = vec![u32::MAX; runs.len()];
        let mut groups: Vec<Vec<u32>> = Vec::new();
        for i in 0..runs.len() as u32 {
            let r = find(&mut parent, i) as usize;
            if slot[r] == u32::MAX {
                slot[r] = groups.len() as u32;
                groups.push(Vec::new());
            }
            groups[slot[r] as usize].push(i);
        }
        let mut out: Vec<Component> = groups
            .iter()
            .map(|g| {
                let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
                let mut area = 0;
                for &i in g {
                    let (y, a, b) = runs[i as usize];
                    x0 = x0.min(a);
                    x1 = x1.max(b);
                    y0 = y0.min(y);
                    y1 = y1.max(y + 1);
                    area += b - a;
                }
                let rect = PixelRect::new(x0, y0, x1 - x0, y1 - y0);
                let mut mask = Mask::new(rect.w, rect.h);
                for &i in g {
                    let (y, a, b) = runs[i as usize];
                    let row = ((y - y0) * rect.w) as usize;
                    mask.px[row + (a - x0) as usize..row + (b - x0) as usize].fill(1);
                }
                Component { mask, rect, area }
            })
            .collect();
        // Stable: equal areas keep their scan order.
        out.sort_by_key(|c| std::cmp::Reverse(c.area));
        out
    }

    /// Rectangles that cover the solid pixels exactly, none overlapping:
    /// runs of each row, grown down while the rows below have the same
    /// run. Few for carved logs and terrain; the physics of today, which
    /// only knows boxes and circles, collides with them.
    pub fn rects(&self) -> Vec<PixelRect> {
        let mut done: Vec<PixelRect> = Vec::new();
        // Runs still growing: (x, w, y0).
        let mut open: Vec<(u32, u32, u32)> = Vec::new();
        let mut row_runs = Vec::new();
        for y in 0..=self.height {
            row_runs.clear();
            if y < self.height {
                self.row_runs(y, &mut row_runs);
            }
            let mut next = Vec::with_capacity(row_runs.len());
            for &(x, end) in &row_runs {
                let w = end - x;
                if let Some(i) = open.iter().position(|o| o.0 == x && o.1 == w) {
                    next.push(open.swap_remove(i));
                } else {
                    next.push((x, w, y));
                }
            }
            for (x, w, y0) in open.drain(..) {
                done.push(PixelRect::new(x, y0, w, y - y0));
            }
            open = next;
        }
        done.sort_by_key(|r| (r.y, r.x));
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_threshold_picks_the_solid_pixels() {
        let rgba = [0, 0, 0, 0, 9, 9, 9, 128, 1, 1, 1, 255, 0, 0, 0, 1];
        let m = Mask::from_alpha(2, 2, &rgba, 100).unwrap();
        assert_eq!(m.as_bytes(), &[0, 1, 1, 0]);
        let any = Mask::from_alpha(2, 2, &rgba, 0).unwrap();
        assert_eq!(any.area(), 3, "threshold 0 is 1: a clear pixel stays empty");
        assert!(Mask::from_alpha(3, 2, &rgba, 1).is_none());
    }

    #[test]
    fn bounds_crop_and_count() {
        let m = Mask::from_rows(&["....", ".##.", "..#.", "...."]);
        assert_eq!(m.bounds(), Some(PixelRect::new(1, 1, 2, 2)));
        assert_eq!(
            m.crop(PixelRect::new(1, 1, 2, 2)),
            Mask::from_rows(&["##", ".#"])
        );
        assert_eq!(m.count_in(PixelRect::new(2, 0, 9, 9)), 2);
        assert_eq!(Mask::new(3, 3).bounds(), None);
    }

    #[test]
    fn four_and_eight_neighbours_differ_on_a_diagonal() {
        let m = Mask::from_rows(&["##..", "##..", "..##", "..##"]);
        let four = m.components(Connectivity::Four);
        assert_eq!(four.len(), 2);
        assert_eq!(four[0].rect, PixelRect::new(0, 0, 2, 2));
        assert_eq!(four[1].rect, PixelRect::new(2, 2, 2, 2));
        assert_eq!(four[1].mask, Mask::full(2, 2));
        assert_eq!(m.components(Connectivity::Eight).len(), 1);
    }

    #[test]
    fn components_come_largest_first_and_keep_only_their_pixels() {
        let m = Mask::from_rows(&["#.###", "#.#..", "..#.#"]);
        let c = m.components(Connectivity::Four);
        assert_eq!(c.iter().map(|c| c.area).collect::<Vec<_>>(), [5, 2, 1]);
        assert_eq!(c[0].mask, Mask::from_rows(&["###", "#..", "#.."]));
        // The lone pixel at (4, 2) is not in the big piece's crop.
        assert_eq!(c[2].rect, PixelRect::new(4, 2, 1, 1));
    }

    /// The run-based labels match a plain flood fill, both ways.
    #[test]
    fn components_match_a_flood_fill() {
        let mut rng = crate::Rng::new(3);
        for round in 0..40 {
            let (w, h) = (1 + rng.next_range(24) as u32, 1 + rng.next_range(24) as u32);
            let mut m = Mask::new(w, h);
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    m.set(x, y, rng.next_f32() < 0.55);
                }
            }
            for conn in [Connectivity::Four, Connectivity::Eight] {
                let got = m.components(conn);
                let total: u32 = got.iter().map(|c| c.area).sum();
                assert_eq!(total, m.area(), "round {round}");
                // Flood from each piece's first pixel covers exactly it.
                for c in &got {
                    let (sx, sy) = (0..c.rect.w * c.rect.h)
                        .map(|k| ((k % c.rect.w) as i32, (k / c.rect.w) as i32))
                        .find(|&(x, y)| c.mask.get(x, y))
                        .unwrap();
                    let mut seen = Mask::new(w, h);
                    let mut stack = vec![(sx + c.rect.x as i32, sy + c.rect.y as i32)];
                    while let Some((x, y)) = stack.pop() {
                        if !m.get(x, y) || seen.get(x, y) {
                            continue;
                        }
                        seen.set(x, y, true);
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                if (dx != 0 && dy != 0) && conn == Connectivity::Four {
                                    continue;
                                }
                                stack.push((x + dx, y + dy));
                            }
                        }
                    }
                    assert_eq!(seen.area(), c.area, "round {round} {conn:?}");
                    assert_eq!(seen.crop(c.rect), c.mask, "round {round} {conn:?}");
                }
            }
        }
    }

    #[test]
    fn rects_cover_exactly() {
        let m = Mask::from_rows(&["####", "####", "##..", "#..#"]);
        let rects = m.rects();
        let mut cover = Mask::new(4, 4);
        for r in &rects {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    assert!(!cover.get(x as i32, y as i32), "overlap at {x},{y}");
                    cover.set(x as i32, y as i32, true);
                }
            }
        }
        assert_eq!(cover, m);
        assert_eq!(rects.len(), 4, "{rects:?}");
        assert_eq!(rects[0], PixelRect::new(0, 0, 4, 2));
    }
}
