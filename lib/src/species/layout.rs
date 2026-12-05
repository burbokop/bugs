//! Renderer independent layout of a phylogenetic tree over time.
//!
//! Each shown species is a horizontal bar from its origin to its extinction (or now),
//! one row per species, rows in depth-first order so that every subtree occupies a block of
//! consecutive rows. A child is connected to its parent's row at the child's origin time.

use std::collections::{BTreeMap, BTreeSet};

use super::{Species, SpeciesId, SpeciesRegistry};
use crate::{color::Color, time_point::TimePoint, utils::Float};

#[derive(Debug, Clone)]
pub struct TreeNode {
    pub species: SpeciesId,
    pub row: usize,
    /// Row of the closest shown ancestor.
    pub parent_row: Option<usize>,
    /// Seconds since the environment was created.
    pub start: Float,
    pub end: Float,
    pub alive: bool,
    pub color: Color,
    pub population: usize,
    pub peak_population: usize,
}

#[derive(Debug, Clone, Default)]
pub struct TreeLayout {
    pub nodes: Vec<TreeNode>,
    pub rows: usize,
    /// Seconds since the environment was created.
    pub time_span: Float,
    /// Species whose peak population was below this were hidden (unless they have shown descendants).
    pub min_peak_population: usize,
}

/// Which species a tree shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeFilter {
    /// Species that reached the minimum peak population, together with all their ancestors.
    #[default]
    All,
    /// Only living species that reached the minimum peak population. Each one is connected to
    /// its closest shown ancestor.
    AliveOnly,
}

impl<T: TimePoint> SpeciesRegistry<T> {
    /// Lays out species selected by `filter` among those that reached at least
    /// `min_peak_population` individuals. If that is more than `max_rows`, the population bar is
    /// raised until it fits.
    pub fn layout(
        &self,
        creation_time: &T,
        now: &T,
        mut min_peak_population: usize,
        max_rows: usize,
        filter: TreeFilter,
    ) -> TreeLayout {
        min_peak_population = min_peak_population.max(1);
        let shown = loop {
            let shown = self.shown(min_peak_population, filter);
            if shown.len() <= max_rows || min_peak_population > 1 << 20 {
                break shown;
            }
            min_peak_population *= 2;
        };

        // Shown children of every shown species (and of `None` for roots), in order of appearance.
        let mut children: BTreeMap<Option<SpeciesId>, Vec<SpeciesId>> = Default::default();
        for &id in &shown {
            children
                .entry(self.closest_shown_ancestor(id, &shown))
                .or_default()
                .push(id);
        }

        let secs = |t: &T| t.duration_since(creation_time).as_secs_f64() as Float;
        let mut nodes = Vec::with_capacity(shown.len());
        let mut stack: Vec<(SpeciesId, Option<usize>)> = children
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|id| (*id, None))
            .collect();

        while let Some((id, parent_row)) = stack.pop() {
            let s = self.get(id).unwrap();
            let row = nodes.len();
            nodes.push(TreeNode {
                species: id,
                row,
                parent_row,
                start: secs(s.origin()),
                end: s.extinction().map(secs).unwrap_or_else(|| secs(now)),
                alive: !s.is_extinct(),
                color: s.color().clone(),
                population: s.population(),
                peak_population: s.peak_population(),
            });
            stack.extend(
                children
                    .get(&Some(id))
                    .into_iter()
                    .flatten()
                    .rev()
                    .map(|c| (*c, Some(row))),
            );
        }

        TreeLayout {
            rows: nodes.len(),
            nodes,
            time_span: secs(now),
            min_peak_population,
        }
    }

    fn shown(&self, min_peak_population: usize, filter: TreeFilter) -> BTreeSet<SpeciesId> {
        let big_enough = |s: &Species<T>| s.peak_population() >= min_peak_population;
        match filter {
            TreeFilter::All => {
                let mut shown = BTreeSet::new();
                // Children always have bigger ids than parents, so walking backwards visits
                // every child before its parent.
                for s in self.iter().rev() {
                    if big_enough(s) || s.children().iter().any(|c| shown.contains(c)) {
                        shown.insert(s.id());
                    }
                }
                shown
            }
            TreeFilter::AliveOnly => self
                .alive()
                .filter(|s| big_enough(s))
                .map(|s| s.id())
                .collect(),
        }
    }

    fn closest_shown_ancestor(
        &self,
        id: SpeciesId,
        shown: &BTreeSet<SpeciesId>,
    ) -> Option<SpeciesId> {
        std::iter::successors(self.get(id).and_then(|s| s.parent()), |a| {
            self.get(*a).and_then(|s| s.parent())
        })
        .find(|a| shown.contains(a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time_point::StaticTimePoint;
    use std::time::Duration;

    fn at(secs: u64) -> StaticTimePoint {
        let mut t = StaticTimePoint::default();
        t += Duration::from_secs(secs);
        t
    }

    fn color() -> Color {
        Color {
            a: 1.,
            r: 0.,
            g: 0.,
            b: 0.,
        }
    }

    #[test]
    fn depth_first_rows_and_hidden_small_species() {
        let mut r = SpeciesRegistry::default();
        let root = r.found(None, color(), at(0));
        for _ in 0..5 {
            r.register_birth(root);
        }
        let a = r.found(Some(root), color(), at(10));
        r.transfer(root, a, 2, at(10));
        let small = r.found(Some(root), color(), at(12));
        r.register_birth(small);
        let a1 = r.found(Some(a), color(), at(20));
        r.transfer(a, a1, 1, at(20));
        r.register_birth(a1);

        let layout = r.layout(&at(0), &at(30), 2, 100, TreeFilter::All);
        let order: Vec<_> = layout.nodes.iter().map(|n| n.species).collect();
        assert_eq!(order, vec![root, a, a1]);
        assert_eq!(layout.nodes[2].parent_row, Some(1));
        assert_eq!(layout.nodes[1].start, 10.);
        assert_eq!(layout.nodes[1].end, 30.);
        assert_eq!(layout.time_span, 30.);

        let limited = r.layout(&at(0), &at(30), 1, 2, TreeFilter::All);
        assert!(limited.rows <= 2);
        assert!(limited.min_peak_population > 1);
    }

    #[test]
    fn alive_only_connects_to_closest_alive_ancestor() {
        let mut r = SpeciesRegistry::default();
        let root = r.found(None, color(), at(0));
        for _ in 0..5 {
            r.register_birth(root);
        }
        let middle = r.found(Some(root), color(), at(10));
        r.transfer(root, middle, 3, at(10));
        let leaf = r.found(Some(middle), color(), at(20));
        r.transfer(middle, leaf, 3, at(20));
        let dead = r.found(Some(root), color(), at(21));
        for _ in 0..3 {
            r.register_birth(dead);
        }
        for _ in 0..3 {
            r.register_death(dead, at(25));
        }
        assert!(r.get(middle).unwrap().is_extinct());

        let layout = r.layout(&at(0), &at(30), 1, 100, TreeFilter::AliveOnly);
        let order: Vec<_> = layout.nodes.iter().map(|n| n.species).collect();
        assert_eq!(order, vec![root, leaf]);
        assert_eq!(layout.nodes[1].parent_row, Some(0));
        assert!(layout.nodes.iter().all(|n| n.alive));

        let all = r.layout(&at(0), &at(30), 1, 100, TreeFilter::All);
        assert_eq!(all.rows, 4);
    }
}
