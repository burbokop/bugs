//! Items bucketed into square chunks by position, for spatial queries.
//!
//! Only chunks that ever got an item are stored (in a hash map), so the world can be huge and
//! sparse. Iteration goes through chunks in sorted order, which keeps simulations deterministic
//! regardless of the history of the map (e.g. after loading a save).

use crate::{
    math::{NoNeg, Point, Rect},
    utils::Float,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

pub(crate) trait Position {
    fn position(&self) -> Point<Float>;

    /// How far the item reaches from its position (e.g. a radius). Chunks keep the largest
    /// extent of their items, so area queries find items whose centers lie outside the area.
    fn extent(&self) -> Float {
        0.
    }

    /// Kinds of the item as bits (e.g. the resource of food). Chunks keep the union of the kinds
    /// of their items, so searches skip chunks with no item of the kinds they look for.
    fn kinds(&self) -> u32 {
        u32::MAX
    }
}

pub(crate) struct Chunk<T> {
    items: Vec<T>,
    /// Upper bound of the extent of the items.
    extent: Float,
    /// Union of the kinds of the items (may hold kinds of removed items).
    kinds: u32,
}

impl<T> Default for Chunk<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            extent: 0.,
            kinds: 0,
        }
    }
}

impl<T> Chunk<T> {
    #[inline]
    fn add(&mut self, item: T)
    where
        T: Position,
    {
        self.extent = self.extent.max(item.extent());
        self.kinds |= item.kinds();
        self.items.push(item);
    }
}

/// `v.floor() as isize` without calling `floor`: the baseline x86-64 target has no rounding
/// instruction, so `floor` is a library call, and chunk keys are computed all the time.
#[inline(always)]
fn floor_to_isize(v: Float) -> isize {
    let t = v as isize;
    if (t as Float) > v {
        t - 1
    } else {
        t
    }
}

/// Coordinates of a chunk: the chunk `(x, y)` covers `x * W..(x + 1) * W` and
/// `y * H..(y + 1) * H`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RawChunkIndex {
    y: isize,
    x: isize,
}

/// Kept as a separate name for the public API.
pub type ChunkIndex = RawChunkIndex;

impl RawChunkIndex {
    pub fn new(x: isize, y: isize) -> Self {
        Self { x, y }
    }

    pub fn x(&self) -> isize {
        self.x
    }

    pub fn y(&self) -> isize {
        self.y
    }

    fn from_position<const W: usize, const H: usize>(position: Point<Float>) -> Self {
        Self {
            x: floor_to_isize(position.x() / W as Float),
            y: floor_to_isize(position.y() / H as Float),
        }
    }

    /// Distance from `p` to the closest point of this chunk (0 if `p` is inside).
    fn distance_sqr<const W: usize, const H: usize>(&self, p: Point<Float>) -> Float {
        self.distance_sqr_sized(W as Float, H as Float, p)
    }

    /// [`Self::distance_sqr`] for a grid of cells `w` by `h`.
    #[inline]
    fn distance_sqr_sized(&self, w: Float, h: Float, p: Point<Float>) -> Float {
        // comparisons instead of `max` (which also handles NaN, at a cost): searches call this
        // for every chunk and coarse cell they consider
        #[inline(always)]
        fn gap(v: Float, start: Float, size: Float) -> Float {
            if v < start {
                start - v
            } else if v > start + size {
                v - (start + size)
            } else {
                0.
            }
        }
        let dx = gap(*p.x(), self.x as Float * w, w);
        let dy = gap(*p.y(), self.y as Float * h, h);
        dx * dx + dy * dy
    }

    /// The bit of this chunk in [`CoarseCell::occupied`] of its coarse cell.
    #[inline]
    fn bit(&self) -> u64 {
        1 << (self.y.rem_euclid(COARSE) * COARSE + self.x.rem_euclid(COARSE))
    }

    /// The coarse cell (see [`COARSE`]) of this chunk.
    #[inline]
    fn coarse(&self) -> RawChunkIndex {
        RawChunkIndex::new(self.x.div_euclid(COARSE), self.y.div_euclid(COARSE))
    }
}

/// FxHash: a fast non cryptographic hash with no random state.
#[derive(Default)]
pub(crate) struct FxHasher(u64);

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }

    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.write_u64(i as u64);
    }
}

type FxBuildHasher = BuildHasherDefault<FxHasher>;

/// Position of an item: its chunk and its index in that chunk. Valid until the chunk changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Index {
    pub(crate) chunk_index: RawChunkIndex,
    pub(crate) item_index: usize,
}

/// Chunks are grouped `COARSE × COARSE` into coarse cells, which know how many items they hold,
/// so searches skip empty regions without looking up their chunks one by one.
const COARSE: isize = 8;

#[derive(Default)]
struct CoarseCell {
    items: usize,
    /// Upper bound of the extent of the items.
    extent: Float,
    /// Union of the kinds of the items (may hold kinds of removed items).
    kinds: u32,
    /// Bit [`RawChunkIndex::bit`] is set for every chunk of the cell holding items, so searches
    /// skip empty chunks without looking them up.
    occupied: u64,
}

pub(crate) struct ChunkedVec<T, const W: usize, const H: usize> {
    chunks: HashMap<RawChunkIndex, Chunk<T>, FxBuildHasher>,
    /// Keys of all chunks in sorted order (kept up to date, so iterating doesn't sort).
    order: Vec<RawChunkIndex>,
    coarse: HashMap<RawChunkIndex, CoarseCell, FxBuildHasher>,
    len: usize,
    /// Upper bound of the extent of all items.
    max_extent: Float,
    /// Coarse cells whose extent exceeds [`Self::GIANT_EXTENT`]: they hold items reaching far
    /// out of them (e.g. a big blob of merged food). Searches check them on their own, so a few
    /// giant items don't widen every search in the world.
    giants: Vec<RawChunkIndex>,
    /// Upper bound of the extent of the coarse cells that aren't giants.
    ring_extent: Float,
}

impl<T, const W: usize, const H: usize> ChunkedVec<T, W, H> {
    /// Coarse cells with a larger extent are giants (see [`Self::giants`]).
    const GIANT_EXTENT: Float = (if W < H { W } else { H }) as Float * COARSE as Float / 4.;

    /// Keeps [`Self::giants`] and [`Self::ring_extent`] up to date when the extent of coarse
    /// cell `ck` becomes `extent`.
    #[inline]
    fn note_cell_extent(&mut self, ck: RawChunkIndex, extent: Float) {
        if extent > Self::GIANT_EXTENT {
            if !self.giants.contains(&ck) {
                self.giants.push(ck);
            }
        } else if extent > self.ring_extent {
            self.ring_extent = extent;
        }
    }

    pub(crate) fn chunks<'a>(&'a self) -> impl Iterator<Item = (ChunkIndex, &'a [T])> + 'a {
        self.order
            .iter()
            .map(move |k| (*k, self.chunks[k].items.as_slice()))
    }

    /// The chunk `key`, created (and put in order) if needed.
    fn chunk_or_insert(&mut self, key: RawChunkIndex) -> &mut Chunk<T> {
        if !self.chunks.contains_key(&key) {
            let at = self.order.partition_point(|k| *k < key);
            self.order.insert(at, key);
        }
        self.chunks.entry(key).or_default()
    }

    /// Items added to (`delta > 0`) or removed from chunk `key`, which `occupied` tells whether
    /// it holds items now.
    #[inline]
    fn count(
        &mut self,
        key: RawChunkIndex,
        delta: isize,
        extent: Float,
        kinds: u32,
        occupied: bool,
    ) {
        let cell = self.coarse.entry(key.coarse()).or_default();
        cell.items = (cell.items as isize + delta) as usize;
        cell.extent = cell.extent.max(extent);
        cell.kinds |= kinds;
        if occupied {
            cell.occupied |= key.bit();
        } else {
            cell.occupied &= !key.bit();
        }
        let cell_extent = cell.extent;
        self.note_cell_extent(key.coarse(), cell_extent);
    }

    /// Chunks (including empty ones) overlapping `rect`, in sorted order.
    pub(crate) fn chunks_in_area<'a>(
        &'a self,
        rect: Rect<Float>,
    ) -> impl Iterator<Item = (ChunkIndex, &'a [T])> + 'a {
        let (min, max) = Self::key_range(
            (rect.left(), rect.top()).into(),
            (rect.right(), rect.bottom()).into(),
        );
        let result: Vec<_> = self
            .keys_in_range(min, max)
            .into_iter()
            .filter_map(|k| self.chunks.get(&k).map(|c| (k, c.items.as_slice())))
            .collect();
        result.into_iter()
    }

    /// Range of chunk keys (inclusive) covering the rectangle from `min` to `max`.
    fn key_range(min: Point<Float>, max: Point<Float>) -> (RawChunkIndex, RawChunkIndex) {
        let a = RawChunkIndex::from_position::<W, H>(min);
        let b = RawChunkIndex::from_position::<W, H>(max);
        (
            RawChunkIndex::new(a.x.min(b.x), a.y.min(b.y)),
            RawChunkIndex::new(a.x.max(b.x), a.y.max(b.y)),
        )
    }

    /// Keys of existing chunks within the inclusive range, in sorted order. Walks either the
    /// range or the stored chunks, whichever is smaller.
    fn keys_in_range(&self, min: RawChunkIndex, max: RawChunkIndex) -> Vec<RawChunkIndex> {
        let w = (max.x - min.x + 1) as usize;
        let h = (max.y - min.y + 1) as usize;
        if w.saturating_mul(h) <= self.chunks.len() * 2 {
            let mut result = Vec::new();
            for y in min.y..=max.y {
                for x in min.x..=max.x {
                    let k = RawChunkIndex::new(x, y);
                    if self.chunks.contains_key(&k) {
                        result.push(k);
                    }
                }
            }
            result
        } else {
            let mut result: Vec<_> = self
                .chunks
                .keys()
                .filter(|k| k.x >= min.x && k.x <= max.x && k.y >= min.y && k.y <= max.y)
                .copied()
                .collect();
            result.sort_unstable();
            result
        }
    }

    /// Calls `f` for every item which may reach into the rectangle from `min` to `max` (its
    /// chunk, extended by the extent of its items, overlaps the rectangle).
    #[inline]
    pub(crate) fn for_each_in_rect<F>(&self, min: Point<Float>, max: Point<Float>, f: F)
    where
        F: FnMut(Index, &T),
    {
        self.for_each_in_rect_scaled(min, max, 1., f)
    }

    /// [`Self::for_each_in_rect`] with item extents multiplied by `extent_scale` (items which
    /// act further than their extent, in proportion to it).
    #[inline]
    pub(crate) fn for_each_in_rect_scaled<F>(
        &self,
        min: Point<Float>,
        max: Point<Float>,
        extent_scale: Float,
        mut f: F,
    ) where
        F: FnMut(Index, &T),
    {
        let (min_x, min_y, max_x, max_y) = (*min.x(), *min.y(), *max.x(), *max.y());
        let (cw, ch) = (
            (W as isize * COARSE) as Float,
            (H as isize * COARSE) as Float,
        );
        // the occupied chunks of coarse cell `ck` in the key range `a..=b` whose items may
        // reach into the rectangle
        let mut visit_cell = |ck: RawChunkIndex,
                              cell: &CoarseCell,
                              a: RawChunkIndex,
                              b: RawChunkIndex,
                              f: &mut F| {
            let (x0, y0) = (ck.x as Float * cw, ck.y as Float * ch);
            let ce = cell.extent * extent_scale;
            if x0 - ce > max_x || x0 + cw + ce < min_x || y0 - ce > max_y || y0 + ch + ce < min_y {
                return;
            }
            let ys = a.y.max(ck.y * COARSE)..=b.y.min(ck.y * COARSE + COARSE - 1);
            let xs = a.x.max(ck.x * COARSE)..=b.x.min(ck.x * COARSE + COARSE - 1);
            for y in ys {
                for x in xs.clone() {
                    // empty chunks aren't looked up
                    if cell.occupied & RawChunkIndex::new(x, y).bit() != 0 {
                        self.visit_chunk_in_rect(
                            x,
                            y,
                            min_x,
                            min_y,
                            max_x,
                            max_y,
                            extent_scale,
                            &mut *f,
                        );
                    }
                }
            }
        };
        let key_range = |e: Float| {
            Self::key_range((min_x - e, min_y - e).into(), (max_x + e, max_y + e).into())
        };

        // giant cells on their own (see [`Self::giants`]), with their own extent
        for ck in &self.giants {
            if let Some(cell) = self.coarse.get(ck).filter(|c| c.occupied != 0) {
                let (a, b) = key_range(cell.extent * extent_scale);
                visit_cell(*ck, cell, a, b, &mut f);
            }
        }
        // the other cells: the range only grows by their extents
        let (a, b) = key_range(self.ring_extent * extent_scale);
        let (ca, cb) = (a.coarse(), b.coarse());
        for cy in ca.y..=cb.y {
            for cx in ca.x..=cb.x {
                // whole empty regions are skipped
                let ck = RawChunkIndex::new(cx, cy);
                let Some(cell) = self
                    .coarse
                    .get(&ck)
                    .filter(|c| c.occupied != 0 && c.extent <= Self::GIANT_EXTENT)
                else {
                    continue;
                };
                visit_cell(ck, cell, a, b, &mut f);
            }
        }
    }

    /// Calls `f` for the items of chunk `(x, y)` if it may reach into the rectangle.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn visit_chunk_in_rect<F>(
        &self,
        x: isize,
        y: isize,
        min_x: Float,
        min_y: Float,
        max_x: Float,
        max_y: Float,
        extent_scale: Float,
        f: &mut F,
    ) where
        F: FnMut(Index, &T),
    {
        let k = RawChunkIndex::new(x, y);
        let Some(chunk) = self.chunks.get(&k) else {
            return;
        };
        let (x0, x1) = (x as Float * W as Float, (x + 1) as Float * W as Float);
        let (y0, y1) = (y as Float * H as Float, (y + 1) as Float * H as Float);
        let ce = chunk.extent * extent_scale;
        if x0 - ce > max_x || x1 + ce < min_x || y0 - ce > max_y || y1 + ce < min_y {
            return;
        }
        for (i, item) in chunk.items.iter().enumerate() {
            f(
                Index {
                    chunk_index: k,
                    item_index: i,
                },
                item,
            );
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn chunk(&self, key: RawChunkIndex) -> Option<&[T]> {
        self.chunks.get(&key).map(|c| c.items.as_slice())
    }

    /// Items of chunk `key`. If an item's extent grows, call [`Self::grow_extent`].
    pub(crate) fn chunk_mut(&mut self, key: RawChunkIndex) -> Option<&mut [T]> {
        self.chunks.get_mut(&key).map(|c| c.items.as_mut_slice())
    }

    /// Must be called when an item of chunk `key` grows to `extent`.
    pub(crate) fn grow_extent(&mut self, key: RawChunkIndex, extent: Float) {
        if let Some(c) = self.chunks.get_mut(&key) {
            c.extent = c.extent.max(extent);
        }
        if let Some(cell) = self.coarse.get_mut(&key.coarse()) {
            cell.extent = cell.extent.max(extent);
            let cell_extent = cell.extent;
            self.note_cell_extent(key.coarse(), cell_extent);
        }
        self.max_extent = self.max_extent.max(extent);
    }

    /// Recomputes extents and kinds (they only grow otherwise) and coarse cells from scratch.
    pub(crate) fn refresh_extents(&mut self)
    where
        T: Position,
    {
        self.max_extent = 0.;
        self.coarse.clear();
        for (k, c) in self.chunks.iter_mut() {
            c.extent = c.items.iter().map(|i| i.extent()).fold(0., Float::max);
            c.kinds = c.items.iter().fold(0, |kinds, i| kinds | i.kinds());
            self.max_extent = self.max_extent.max(c.extent);
            let cell = self.coarse.entry(k.coarse()).or_default();
            cell.items += c.items.len();
            cell.extent = cell.extent.max(c.extent);
            cell.kinds |= c.kinds;
            if !c.items.is_empty() {
                cell.occupied |= k.bit();
            }
        }
        self.giants.clear();
        self.ring_extent = 0.;
        let extents: Vec<_> = self.coarse.iter().map(|(k, c)| (*k, c.extent)).collect();
        for (k, extent) in extents {
            self.note_cell_extent(k, extent);
        }
        // a stable order, so searches visit giant cells in the same order every time
        self.giants.sort_unstable();
    }

    /// Removes the first item in the chunk of `position` for which `f` returns false.
    /// Returns true if an item was removed.
    pub(crate) fn retain_by_position<F>(&mut self, position: Point<Float>, mut f: F) -> bool
    where
        F: FnMut(&T) -> bool,
    {
        let key = RawChunkIndex::from_position::<W, H>(position);
        if let Some(c) = self.chunks.get_mut(&key) {
            if let Some(i) = c.items.iter().position(|x| !f(x)) {
                c.items.remove(i);
                let occupied = !c.items.is_empty();
                self.len -= 1;
                self.count(key, -1, 0., 0, occupied);
                return true;
            }
        }
        false
    }

    /// Removes every item of chunk `key` for which `f` returns false.
    pub(crate) fn retain_in_chunk<F>(&mut self, key: RawChunkIndex, f: F)
    where
        F: FnMut(&T) -> bool,
    {
        if let Some(c) = self.chunks.get_mut(&key) {
            let before = c.items.len();
            c.items.retain(f);
            let removed = before - c.items.len();
            let occupied = !c.items.is_empty();
            self.len -= removed;
            self.count(key, -(removed as isize), 0., 0, occupied);
        }
    }

    /// Adds `v` to the chunk of its position. Returns the chunk.
    pub(crate) fn push(&mut self, v: T) -> RawChunkIndex
    where
        T: Position,
    {
        let key = RawChunkIndex::from_position::<W, H>(v.position());
        let (extent, kinds) = (v.extent(), v.kinds());
        self.max_extent = self.max_extent.max(extent);
        self.chunk_or_insert(key).add(v);
        self.count(key, 1, extent, kinds, true);
        self.len += 1;
        key
    }

    #[cfg(test)]
    pub(crate) fn remove(&mut self, index: Index) -> T {
        self.len -= 1;
        let items = &mut self.chunks.get_mut(&index.chunk_index).unwrap().items;
        let item = items.remove(index.item_index);
        let occupied = !items.is_empty();
        self.count(index.chunk_index, -1, 0., 0, occupied);
        item
    }

    /// Chunks intersecting the circle, ring by ring outwards from the chunk of `position`.
    pub(crate) fn circular_traverse_iter(
        position: Point<Float>,
        range: NoNeg<Float>,
    ) -> impl Iterator<Item = RawChunkIndex> {
        let center = RawChunkIndex::from_position::<W, H>(position);
        let r_sqr = range.unwrap() * range.unwrap();
        let rings = (range.unwrap() / W.min(H) as Float).ceil() as isize + 1;
        (0..=rings)
            .flat_map(move |ring| ring_keys(center, ring))
            .filter(move |k| k.distance_sqr::<W, H>(position) <= r_sqr)
    }

    /// The item whose edge is nearest to `position` (closer than `range`) among those `f` maps
    /// to `Some`, with the distance to its edge (0 if `position` is inside it). `pos` gives the
    /// center and the radius of an item (`None` skips it); it is checked first, so `f` (which may
    /// be expensive) only runs for items closer than the best one found so far. Items must not
    /// be larger than their [`Position::extent`]. Only items of one of `kinds` (see
    /// [`Position::kinds`]) can be found: chunks with none of them are skipped.
    /// Exact: chunks are searched ring by ring until no closer item can exist.
    pub(crate) fn find_nearest_filter_map<'a, B, P, F>(
        &'a self,
        position: Point<Float>,
        range: NoNeg<Float>,
        kinds: u32,
        mut pos: P,
        mut f: F,
    ) -> Option<(B, NoNeg<Float>)>
    where
        P: FnMut(&'a T) -> Option<(Point<Float>, Float)>,
        F: FnMut(&'a T) -> Option<B>,
    {
        let range = range.unwrap();
        let mut best: Option<(B, Float)> = None;
        // distance to the edge of the best item so far
        let mut best_distance = range;
        let mut visit =
            |items: &'a [T], best: &mut Option<(B, Float)>, best_distance: &mut Float| {
                for item in items {
                    let Some((p, radius)) = pos(item) else {
                        continue;
                    };
                    // cheap check without a square root first
                    let reach = *best_distance + radius;
                    let d_sqr = (position - p).len_sqr();
                    if d_sqr < reach * reach {
                        let d = (d_sqr.sqrt() - radius).max(0.);
                        if d < *best_distance {
                            if let Some(other) = f(item) {
                                *best_distance = d;
                                *best = Some((other, d));
                            }
                        }
                    }
                }
            };
        // a chunk can hold items reaching `extent` out of it
        let chunk_may_be_closer = |k: &RawChunkIndex, extent: Float, best_distance: Float| {
            let reach = best_distance + extent;
            k.distance_sqr::<W, H>(position) < reach * reach
        };

        // coarse cells ring by ring (empty ones are skipped as a whole), then their chunks
        let (cw, ch) = (
            (W as isize * COARSE) as Float,
            (H as isize * COARSE) as Float,
        );
        let coarse_may_be_closer = |k: &RawChunkIndex, extent: Float, best_distance: Float| {
            let reach = best_distance + extent;
            k.distance_sqr_sized(cw, ch, position) < reach * reach
        };
        // the chunks of coarse cell `ck` which may hold a closer item
        let mut visit_cell = |ck: RawChunkIndex,
                              cell: &'a CoarseCell,
                              best: &mut Option<(B, Float)>,
                              best_distance: &mut Float| {
            // only chunks of the cell within reach
            let reach = *best_distance + cell.extent;
            let (a, b) = Self::key_range(
                (position.x() - reach, position.y() - reach).into(),
                (position.x() + reach, position.y() + reach).into(),
            );
            let (x0, y0) = (ck.x * COARSE, ck.y * COARSE);
            let in_reach = cell_mask(
                (a.x - x0).max(0),
                (b.x - x0).min(COARSE - 1),
                (a.y - y0).max(0),
                (b.y - y0).min(COARSE - 1),
            );
            // occupied chunks within reach only, row by row, left to right (empty chunks
            // aren't looked up, nor even looped over)
            let mut bits = cell.occupied & in_reach;
            while bits != 0 {
                let bit = bits.trailing_zeros() as isize;
                bits &= bits - 1;
                let k = RawChunkIndex::new(x0 + bit % COARSE, y0 + bit / COARSE);
                if chunk_may_be_closer(&k, cell.extent, *best_distance) {
                    if let Some(c) = self.chunks.get(&k).filter(|c| c.kinds & kinds != 0) {
                        if chunk_may_be_closer(&k, c.extent, *best_distance) {
                            visit(&c.items, best, best_distance);
                        }
                    }
                }
            }
        };
        let cell_of_kinds = |ck: &RawChunkIndex| {
            self.coarse
                .get(ck)
                .filter(|c| c.occupied != 0 && c.kinds & kinds != 0)
        };

        // giant cells first, on their own: the ring search below only covers the extents of
        // the other cells
        for ck in &self.giants {
            if let Some(cell) = cell_of_kinds(ck) {
                if coarse_may_be_closer(ck, cell.extent, best_distance) {
                    visit_cell(*ck, cell, &mut best, &mut best_distance);
                }
            }
        }

        let center = RawChunkIndex::from_position::<W, H>(position).coarse();
        let side = cw.min(ch);
        let extent = self.ring_extent;
        let rings = ((range + extent) / side).ceil() as isize + 1;
        for ring in 0..=rings {
            // every point of ring `ring` is at least `ring - 1` coarse cells away
            let bound = (ring - 1).max(0) as Float * side - extent;
            if bound >= best_distance {
                break;
            }
            for i in 0..ring_len(ring) {
                let ck = ring_key(center, ring, i);
                if !coarse_may_be_closer(&ck, extent, best_distance) {
                    continue;
                }
                let Some(cell) = cell_of_kinds(&ck) else {
                    continue;
                };
                // giant cells were searched above
                if cell.extent > Self::GIANT_EXTENT
                    || !coarse_may_be_closer(&ck, cell.extent, best_distance)
                {
                    continue;
                }
                visit_cell(ck, cell, &mut best, &mut best_distance);
            }
        }
        best.map(|(b, d)| (b, NoNeg::wrap(d).unwrap()))
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.chunks().flat_map(|(_, items)| items.iter())
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let mut chunks: Vec<_> = self.chunks.iter_mut().collect();
        chunks.sort_unstable_by_key(|(k, _)| **k);
        chunks.into_iter().flat_map(|(_, c)| c.items.iter_mut())
    }

    /// The chunk of `position`.
    pub(crate) fn key_of(position: Point<Float>) -> RawChunkIndex {
        RawChunkIndex::from_position::<W, H>(position)
    }

    /// Moves the first item of chunk `from` satisfying `is_it` into chunk `to`. Returns false if
    /// there is no such item.
    pub(crate) fn relocate<P>(&mut self, from: RawChunkIndex, to: RawChunkIndex, is_it: P) -> bool
    where
        T: Position,
        P: FnMut(&T) -> bool,
    {
        let Some(c) = self.chunks.get_mut(&from) else {
            return false;
        };
        let Some(i) = c.items.iter().position(is_it) else {
            return false;
        };
        let item = c.items.remove(i);
        let occupied = !c.items.is_empty();
        self.count(from, -1, 0., 0, occupied);
        let (extent, kinds) = (item.extent(), item.kinds());
        self.max_extent = self.max_extent.max(extent);
        self.chunk_or_insert(to).add(item);
        self.count(to, 1, extent, kinds, true);
        true
    }

    /// Moves items of chunk `key` that left it into the chunks of their positions.
    /// Calls `moved_to` with every chunk that received an item.
    #[cfg(test)]
    pub(crate) fn rechunk<F>(&mut self, key: RawChunkIndex, moved_to: F)
    where
        T: Position,
        F: FnMut(RawChunkIndex),
    {
        self.rechunk_where(key, |_| true, moved_to)
    }

    /// Like [`Self::rechunk`], but only items for which `may_have_moved` is true are checked.
    pub(crate) fn rechunk_where<P, F>(
        &mut self,
        key: RawChunkIndex,
        mut may_have_moved: P,
        mut moved_to: F,
    ) where
        T: Position,
        P: FnMut(&T) -> bool,
        F: FnMut(RawChunkIndex),
    {
        let Some(c) = self.chunks.get_mut(&key) else {
            return;
        };
        let items = &mut c.items;
        let mut moved = Vec::new();
        let mut i = 0;
        while i < items.len() {
            if !may_have_moved(&items[i]) {
                i += 1;
                continue;
            }
            let new_key = RawChunkIndex::from_position::<W, H>(items[i].position());
            if new_key != key {
                moved.push((items.remove(i), new_key));
            } else {
                i += 1;
            }
        }
        let occupied = !items.is_empty();
        self.count(key, -(moved.len() as isize), 0., 0, occupied);
        for (item, new_key) in moved {
            let (extent, kinds) = (item.extent(), item.kinds());
            self.chunk_or_insert(new_key).add(item);
            self.count(new_key, 1, extent, kinds, true);
            moved_to(new_key);
        }
    }

    pub(crate) fn collect_unused_chunks(&mut self) {
        self.chunks.retain(|_, c| !c.items.is_empty());
        let chunks = &self.chunks;
        self.order.retain(|k| chunks.contains_key(k));
        self.coarse.retain(|_, c| c.items > 0);
        let coarse = &self.coarse;
        self.giants.retain(|k| coarse.contains_key(k));
    }
}

/// Bits (see [`RawChunkIndex::bit`]) of the chunks of a coarse cell with local coordinates
/// `x0..=x1`, `y0..=y1` (empty if a range is empty).
#[inline]
fn cell_mask(x0: isize, x1: isize, y0: isize, y1: isize) -> u64 {
    if x0 > x1 || y0 > y1 {
        return 0;
    }
    const _: () = assert!(COARSE == 8, "one byte per row of chunks");
    let row = ((1u64 << (x1 - x0 + 1)) - 1) << x0;
    // the lowest bit of rows y0..=y1; multiplying copies `row` (a byte) into each of them
    let rows = (0x0101_0101_0101_0101u64 >> (8 * (7 - (y1 - y0)))) << (8 * y0);
    row * rows
}

/// Number of keys in the square ring of chunks at Chebyshev distance `ring` (see [`ring_key`]).
#[inline]
fn ring_len(ring: isize) -> isize {
    if ring == 0 {
        1
    } else {
        8 * ring
    }
}

/// Key `i` (`0..ring_len(ring)`) of the square ring of chunks at Chebyshev distance `ring` from
/// `center`: the top and bottom rows (interleaved, left to right), then the left and right
/// columns without corners (interleaved, top to bottom). Computed by index, so searches loop
/// over a ring without an iterator chain.
#[inline]
fn ring_key(center: RawChunkIndex, ring: isize, i: isize) -> RawChunkIndex {
    if ring == 0 {
        return center;
    }
    let row_keys = 2 * (2 * ring + 1);
    if i < row_keys {
        let x = center.x - ring + i / 2;
        let y = if i % 2 == 0 {
            center.y - ring
        } else {
            center.y + ring
        };
        RawChunkIndex::new(x, y)
    } else {
        let j = i - row_keys;
        let y = center.y - ring + 1 + j / 2;
        let x = if j % 2 == 0 {
            center.x - ring
        } else {
            center.x + ring
        };
        RawChunkIndex::new(x, y)
    }
}

/// Keys of the square ring of chunks at Chebyshev distance `ring` from `center` (see
/// [`ring_key`] for the order).
fn ring_keys(center: RawChunkIndex, ring: isize) -> impl Iterator<Item = RawChunkIndex> {
    (0..ring_len(ring)).map(move |i| ring_key(center, ring, i))
}

impl<T, const W: usize, const H: usize> std::ops::Index<Index> for ChunkedVec<T, W, H> {
    type Output = T;
    fn index(&self, i: Index) -> &T {
        &self.chunks[&i.chunk_index].items[i.item_index]
    }
}

/// If an item's extent grows, call [`ChunkedVec::grow_extent`].
impl<T, const W: usize, const H: usize> std::ops::IndexMut<Index> for ChunkedVec<T, W, H> {
    fn index_mut(&mut self, i: Index) -> &mut T {
        &mut self.chunks.get_mut(&i.chunk_index).unwrap().items[i.item_index]
    }
}

impl<T: Position, const W: usize, const H: usize> FromIterator<T> for ChunkedVec<T, W, H> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut result = Self::default();
        for v in iter {
            // as `push` does, but the chunk order is sorted once at the end (items in random
            // order would insert most new chunks into the middle of it)
            let key = RawChunkIndex::from_position::<W, H>(v.position());
            let (extent, kinds) = (v.extent(), v.kinds());
            result.max_extent = result.max_extent.max(extent);
            result.chunks.entry(key).or_default().add(v);
            result.count(key, 1, extent, kinds, true);
            result.len += 1;
        }
        result.order = result.chunks.keys().copied().collect();
        result.order.sort_unstable();
        result
    }
}

impl<T, const W: usize, const H: usize> Default for ChunkedVec<T, W, H> {
    fn default() -> Self {
        Self {
            chunks: Default::default(),
            order: Vec::new(),
            coarse: Default::default(),
            len: 0,
            max_extent: 0.,
            giants: Vec::new(),
            ring_extent: 0.,
        }
    }
}

/// Serialized as the list of non empty chunks in sorted order, so a save round trip preserves
/// the order of items.
impl<T: Serialize, const W: usize, const H: usize> Serialize for ChunkedVec<T, W, H> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let chunks: Vec<(RawChunkIndex, &Vec<T>)> = self
            .order
            .iter()
            .map(|k| (*k, &self.chunks[k].items))
            .filter(|(_, items)| !items.is_empty())
            .collect();
        chunks.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de> + Position, const W: usize, const H: usize> Deserialize<'de>
    for ChunkedVec<T, W, H>
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let chunks: Vec<(RawChunkIndex, Vec<T>)> = Vec::deserialize(deserializer)?;
        let len = chunks.iter().map(|(_, items)| items.len()).sum();
        let mut order: Vec<_> = chunks.iter().map(|(k, _)| *k).collect();
        order.sort_unstable();
        let mut result = Self {
            chunks: chunks
                .into_iter()
                .map(|(k, items)| {
                    (
                        k,
                        Chunk {
                            items,
                            extent: 0.,
                            kinds: 0,
                        },
                    )
                })
                .collect(),
            order,
            coarse: Default::default(),
            len,
            max_extent: 0.,
            giants: Vec::new(),
            ring_extent: 0.,
        };
        result.refresh_extents();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, SeedableRng};
    use rand_pcg::Pcg64;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Item(Float, Float);

    impl Item {
        fn new(p: Point<Float>) -> Self {
            Self(*p.x(), *p.y())
        }
    }

    impl Position for Item {
        fn position(&self) -> Point<Float> {
            (self.0, self.1).into()
        }
    }

    impl Position for &Item {
        fn position(&self) -> Point<Float> {
            (self.0, self.1).into()
        }
    }

    #[test]
    fn collecting_builds_the_same_index_as_pushing() {
        let mut rng = Pcg64::seed_from_u64(7);
        let items: Vec<Item> = (0..2000)
            .map(|_| {
                Item(
                    rng.random_range(-2000. ..2000.),
                    rng.random_range(-2000. ..2000.),
                )
            })
            .collect();
        let collected: ChunkedVec<Item, 64, 64> = items.iter().cloned().collect();
        let mut pushed = ChunkedVec::<Item, 64, 64>::default();
        for item in items {
            pushed.push(item);
        }
        assert_eq!(collected.order, pushed.order);
        assert!(collected.order.is_sorted());
        assert_eq!(collected.len(), pushed.len());
        assert_eq!(collected.coarse.len(), pushed.coarse.len());
        for (k, cell) in &pushed.coarse {
            assert_eq!(collected.coarse[k].occupied, cell.occupied);
            assert_eq!(collected.coarse[k].items, cell.items);
        }
    }

    /// The order of ring keys decides which of equally distant items a search finds: it must
    /// not change (this is the order of the original iterator implementation).
    #[test]
    fn ring_key_order_is_stable() {
        fn reference(center: RawChunkIndex, ring: isize) -> Vec<RawChunkIndex> {
            let (cx, cy) = (center.x, center.y);
            let side = if ring == 0 { 1 } else { 2 * ring + 1 };
            let mut keys = Vec::new();
            for i in 0..side {
                keys.push(RawChunkIndex::new(cx - ring + i, cy - ring));
                if ring > 0 {
                    keys.push(RawChunkIndex::new(cx - ring + i, cy + ring));
                }
            }
            if ring > 0 {
                for i in 1..side - 1 {
                    keys.push(RawChunkIndex::new(cx - ring, cy - ring + i));
                    keys.push(RawChunkIndex::new(cx + ring, cy - ring + i));
                }
            }
            keys
        }
        let c = RawChunkIndex::new(-5, 7);
        for ring in 0..6 {
            assert_eq!(
                ring_keys(c, ring).collect::<Vec<_>>(),
                reference(c, ring),
                "{ring}"
            );
        }
    }

    #[test]
    fn cell_mask_selects_the_range() {
        for (x0, x1, y0, y1) in [
            (0, 7, 0, 7),
            (2, 5, 1, 3),
            (3, 3, 6, 6),
            (5, 4, 0, 7),
            (0, 7, 7, 6),
        ] {
            let mut expected = 0u64;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    expected |= RawChunkIndex::new(x, y).bit();
                }
            }
            assert_eq!(cell_mask(x0, x1, y0, y1), expected, "{x0} {x1} {y0} {y1}");
        }
    }

    #[test]
    fn floor_to_isize_matches_floor() {
        let mut v: Vec<Float> = vec![0., -0., 0.5, -0.5, 1., -1., 1.5, -1.5, 255.99, -255.99];
        v.extend((-2000..2000).map(|i| i as Float * 0.37));
        v.extend([1e7, -1e7, 3.4e9, -3.4e9, Float::NAN]);
        for x in v {
            assert_eq!(floor_to_isize(x), x.floor() as isize, "{x}");
        }
    }

    #[test]
    fn rings_cover_squares_once() {
        let c = RawChunkIndex::new(3, -2);
        assert_eq!(ring_keys(c, 0).collect::<Vec<_>>(), vec![c]);
        for ring in 1..4 {
            let keys: Vec<_> = ring_keys(c, ring).collect();
            assert_eq!(keys.len() as isize, 8 * ring);
            let mut dedup = keys.clone();
            dedup.sort();
            dedup.dedup();
            assert_eq!(dedup.len(), keys.len());
            for k in keys {
                assert_eq!((k.x - c.x).abs().max((k.y - c.y).abs()), ring);
            }
        }
    }

    #[test]
    fn nearest_is_exact_across_chunk_borders() {
        let mut rng = Pcg64::seed_from_u64(3);
        let items: Vec<Item> = (0..3000)
            .map(|_| {
                Item(
                    rng.random_range(-500. ..500.),
                    rng.random_range(-500. ..500.),
                )
            })
            .collect();
        let v: ChunkedVec<Item, 64, 64> = items.iter().cloned().collect();
        assert_eq!(v.len(), items.len());
        for _ in 0..200 {
            let p: Point<Float> = (
                rng.random_range(-600. ..600.),
                rng.random_range(-600. ..600.),
            )
                .into();
            let range = NoNeg::wrap(rng.random_range(1. ..300.)).unwrap();
            let expected = items
                .iter()
                .map(|i| (i, (p - i.position()).len()))
                .filter(|(_, d)| *d < range.unwrap())
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let found =
                v.find_nearest_filter_map(p, range, u32::MAX, |i| Some((i.position(), 0.)), Some);
            assert_eq!(found.map(|(i, _)| i), expected.map(|(i, _)| i));
        }
    }

    #[derive(Debug, Clone, PartialEq)]
    struct Disk(Float, Float, Float);

    impl Position for Disk {
        fn position(&self) -> Point<Float> {
            (self.0, self.1).into()
        }

        fn extent(&self) -> Float {
            self.2
        }
    }

    #[test]
    fn nearest_by_edge_finds_big_items_whose_centers_are_far() {
        let mut rng = Pcg64::seed_from_u64(5);
        let items: Vec<Disk> = (0..2000)
            .map(|_| {
                let radius = if rng.random_bool(0.05) {
                    rng.random_range(20. ..150.)
                } else {
                    rng.random_range(0. ..3.)
                };
                Disk(
                    rng.random_range(-800. ..800.),
                    rng.random_range(-800. ..800.),
                    radius,
                )
            })
            .collect();
        let v: ChunkedVec<Disk, 64, 64> = items.iter().cloned().collect();
        let edge = |d: &Disk, p: Point<Float>| ((p - d.position()).len() - d.2).max(0.);
        for _ in 0..300 {
            let p: Point<Float> = (
                rng.random_range(-900. ..900.),
                rng.random_range(-900. ..900.),
            )
                .into();
            let range = NoNeg::wrap(rng.random_range(1. ..200.)).unwrap();
            let expected = items
                .iter()
                .map(|d| edge(d, p))
                .filter(|d| *d < range.unwrap())
                .fold(None, |best: Option<Float>, d| {
                    Some(best.map_or(d, |b| b.min(d)))
                });
            let found =
                v.find_nearest_filter_map(p, range, u32::MAX, |d| Some((d.position(), d.2)), Some);
            assert_eq!(found.map(|(_, d)| d.unwrap()), expected);
        }
    }

    /// A few giant items (far wider than a coarse cell) are searched on their own: searches
    /// stay exact, whether the index was built by pushing or from scratch.
    #[test]
    fn searches_stay_exact_with_giant_items() {
        let mut rng = Pcg64::seed_from_u64(11);
        let mut items: Vec<Disk> = (0..3000)
            .map(|_| {
                Disk(
                    rng.random_range(-2000. ..2000.),
                    rng.random_range(-2000. ..2000.),
                    rng.random_range(0. ..4.),
                )
            })
            .collect();
        for _ in 0..3 {
            items.push(Disk(
                rng.random_range(-2000. ..2000.),
                rng.random_range(-2000. ..2000.),
                rng.random_range(300. ..700.),
            ));
        }
        let mut pushed: ChunkedVec<Disk, 64, 64> = Default::default();
        for d in &items {
            pushed.push(d.clone());
        }
        let mut collected: ChunkedVec<Disk, 64, 64> = items.iter().cloned().collect();
        collected.refresh_extents();
        assert_eq!(collected.giants.len(), 3);
        assert!(collected.ring_extent < 4.);
        let edge = |d: &Disk, p: Point<Float>| ((p - d.position()).len() - d.2).max(0.);
        for _ in 0..500 {
            let p: Point<Float> = (
                rng.random_range(-2500. ..2500.),
                rng.random_range(-2500. ..2500.),
            )
                .into();
            let range = NoNeg::wrap(rng.random_range(1. ..400.)).unwrap();
            let expected = items
                .iter()
                .map(|d| edge(d, p))
                .filter(|d| *d < range.unwrap())
                .fold(None, |best: Option<Float>, d| {
                    Some(best.map_or(d, |b| b.min(d)))
                });
            for v in [&pushed, &collected] {
                let found = v.find_nearest_filter_map(
                    p,
                    range,
                    u32::MAX,
                    |d| Some((d.position(), d.2)),
                    Some,
                );
                assert_eq!(found.map(|(_, d)| d.unwrap()), expected);
            }
        }
    }

    /// Area queries find every item reaching into the rectangle, once, also with giant items.
    #[test]
    fn rect_queries_find_giant_items() {
        let mut rng = Pcg64::seed_from_u64(12);
        let mut items: Vec<Disk> = (0..3000)
            .map(|_| {
                Disk(
                    rng.random_range(-2000. ..2000.),
                    rng.random_range(-2000. ..2000.),
                    rng.random_range(0. ..4.),
                )
            })
            .collect();
        for _ in 0..3 {
            items.push(Disk(
                rng.random_range(-2000. ..2000.),
                rng.random_range(-2000. ..2000.),
                rng.random_range(300. ..700.),
            ));
        }
        let v: ChunkedVec<Disk, 64, 64> = items.iter().cloned().collect();
        assert_eq!(v.giants.len(), 3);
        for _ in 0..500 {
            let c: Point<Float> = (
                rng.random_range(-2500. ..2500.),
                rng.random_range(-2500. ..2500.),
            )
                .into();
            let r = rng.random_range(1. ..50.);
            let scale = rng.random_range(1. ..2.);
            let (min, max) = (
                Point::from((c.x() - r, c.y() - r)),
                Point::from((c.x() + r, c.y() + r)),
            );
            let mut seen = Vec::new();
            v.for_each_in_rect_scaled(min, max, scale, |_, d| seen.push(d.clone()));
            for d in &items {
                let e = d.2 * scale;
                let reaches = d.0 + e >= *min.x()
                    && d.0 - e <= *max.x()
                    && d.1 + e >= *min.y()
                    && d.1 - e <= *max.y();
                let count = seen.iter().filter(|s| *s == d).count();
                assert!(count <= 1, "{d:?} visited {count} times");
                if reaches {
                    assert_eq!(count, 1, "{d:?} reaches {min:?}..{max:?} (scale {scale})");
                }
            }
        }
    }

    #[test]
    fn coarse_cells_stay_in_sync_and_searches_stay_exact() {
        let mut rng = Pcg64::seed_from_u64(9);
        let mut v: ChunkedVec<Disk, 64, 64> = Default::default();
        for _ in 0..3000 {
            v.push(Disk(
                rng.random_range(-3000. ..3000.),
                rng.random_range(-3000. ..3000.),
                rng.random_range(0. ..5.),
            ));
        }
        // remove, move and rechunk some items
        for _ in 0..500 {
            let key = v.order[rng.random_range(0..v.order.len())];
            match rng.random_range(0..3) {
                0 => v.retain_in_chunk(key, |d| d.2 > 1.),
                1 => {
                    if let Some(items) = v.chunk_mut(key) {
                        for d in items.iter_mut() {
                            d.0 += rng.random_range(-300. ..300.);
                        }
                    }
                    v.rechunk(key, |_| {});
                }
                _ => {
                    if v.chunk(key).is_some_and(|c| !c.is_empty()) {
                        v.remove(Index {
                            chunk_index: key,
                            item_index: 0,
                        });
                    }
                }
            }
        }
        let counted: HashMap<RawChunkIndex, usize> =
            v.chunks().fold(HashMap::new(), |mut m, (k, items)| {
                *m.entry(k.coarse()).or_default() += items.len();
                m
            });
        for (k, cell) in &v.coarse {
            assert_eq!(cell.items, counted.get(k).copied().unwrap_or(0), "{k:?}");
        }
        // occupancy bits are exact: set for chunks holding items only
        let mut occupied: HashMap<RawChunkIndex, u64> = HashMap::new();
        for (k, items) in v.chunks() {
            if !items.is_empty() {
                *occupied.entry(k.coarse()).or_default() |= k.bit();
            }
        }
        for (k, cell) in &v.coarse {
            assert_eq!(
                cell.occupied,
                occupied.get(k).copied().unwrap_or(0),
                "{k:?}"
            );
        }
        assert_eq!(v.iter().count(), v.len());
        let items: Vec<Disk> = v.iter().cloned().collect();
        let edge = |d: &Disk, p: Point<Float>| ((p - d.position()).len() - d.2).max(0.);
        for _ in 0..200 {
            let p: Point<Float> = (
                rng.random_range(-3500. ..3500.),
                rng.random_range(-3500. ..3500.),
            )
                .into();
            let range = NoNeg::wrap(rng.random_range(1. ..2000.)).unwrap();
            let expected = items
                .iter()
                .map(|d| edge(d, p))
                .filter(|d| *d < range.unwrap())
                .fold(None, |best: Option<Float>, d| {
                    Some(best.map_or(d, |b| b.min(d)))
                });
            let found =
                v.find_nearest_filter_map(p, range, u32::MAX, |d| Some((d.position(), d.2)), Some);
            assert_eq!(found.map(|(_, d)| d.unwrap()), expected);
        }
        // the kept order is the sorted order
        let mut sorted = v.order.clone();
        sorted.sort();
        assert_eq!(sorted, v.order);
    }

    #[test]
    fn serialization_round_trip_keeps_order_and_rechunk_moves_items() {
        let mut v: ChunkedVec<Item, 64, 64> = Default::default();
        for i in 0..10 {
            v.push(Item::new((i as Float * 30., -(i as Float) * 20.).into()));
        }
        let json = serde_json::to_string(&v).unwrap();
        let w: ChunkedVec<Item, 64, 64> = serde_json::from_str(&json).unwrap();
        assert_eq!(v.iter().collect::<Vec<_>>(), w.iter().collect::<Vec<_>>());

        let key = RawChunkIndex::from_position::<64, 64>((0., 0.).into());
        v.chunk_mut(key).unwrap()[0] = Item(100., 100.);
        let mut moved = vec![];
        v.rechunk(key, |k| moved.push(k));
        assert_eq!(moved, vec![RawChunkIndex::new(1, 1)]);
        assert_eq!(v.len(), 10);
        assert!(v.chunk(RawChunkIndex::new(1, 1)).unwrap().len() == 1);
    }
}
