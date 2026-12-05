use std::collections::HashMap;

use bugs_lib::{
    bug::Bug,
    color::Color,
    environment::Environment,
    species::{Method, Signature, SpeciesId, SpeciesTags},
};

const NEAREST: Color = Color {
    a: 1.,
    r: 1.,
    g: 0.,
    b: 0.,
};
const FARTHEST: Color = Color {
    a: 1.,
    r: 0.,
    g: 0.,
    b: 1.,
};
const NO_REFERENCE: Color = Color {
    a: 1.,
    r: 0.5,
    g: 0.5,
    b: 0.5,
};

/// Species everything is compared with.
#[derive(Debug, Clone)]
pub(crate) enum SpeciesReference {
    /// Species of the selected bug, under whichever method is displayed.
    /// Kept after the bug dies, so the view doesn't go blank.
    Bug {
        tags: SpeciesTags,
        /// Used as the species centroid when the species has no living members left.
        signature: Signature,
    },
    /// Species picked in a phylogenetic tree of the given method.
    Species { method: Method, id: SpeciesId },
}

impl SpeciesReference {
    pub(crate) fn of_bug<T>(bug: &Bug<T>) -> Self {
        Self::Bug {
            tags: bug.species(),
            signature: bug.signature().clone(),
        }
    }

    /// Id of the reference species in `method`, if it is defined there.
    pub(crate) fn species(&self, method: Method) -> Option<SpeciesId> {
        match self {
            Self::Bug { tags, .. } => Some(tags.get(method)),
            Self::Species { method: m, id } => (*m == method).then_some(*id),
        }
    }

    /// Whether `bug` belongs to the reference species. A bug reference is resolved in `method`,
    /// a species picked in a tree always in the method of that tree.
    pub(crate) fn contains<T>(&self, bug: &Bug<T>, method: Method) -> bool {
        match self {
            Self::Bug { tags, .. } => bug.species().get(method) == tags.get(method),
            Self::Species { method, id } => bug.species().get(*method) == *id,
        }
    }

    fn fallback_signature(&self) -> Option<&Signature> {
        match self {
            Self::Bug { signature, .. } => Some(signature),
            Self::Species { .. } => None,
        }
    }
}

/// Colors bugs by how much their species (in the displayed method) differs from the reference
/// species: the reference is red, the most different living species is blue, with a gradient in
/// between. The difference is the distance between centroids (average signatures of living members).
pub(crate) struct SpeciesColoring {
    method: Method,
    reference: Option<SpeciesReference>,
    colors: HashMap<SpeciesId, Color>,
}

impl SpeciesColoring {
    pub(crate) fn new<T>(
        environment: &Environment<T>,
        method: Method,
        reference: Option<&SpeciesReference>,
    ) -> Self {
        let none = || Self {
            method,
            reference: None,
            colors: Default::default(),
        };
        let Some(reference) = reference else {
            return none();
        };

        let bugs: Vec<_> = environment.bugs().collect();
        let reference_centroid = Signature::mean(
            bugs.iter()
                .filter(|b| reference.contains(b, method))
                .map(|b| b.signature()),
        )
        .or_else(|| reference.fallback_signature().cloned());
        let Some(reference_centroid) = reference_centroid else {
            // A picked species that has no living members left.
            return none();
        };
        let reference_id = reference.species(method);

        let mut groups: HashMap<SpeciesId, Vec<&Signature>> = HashMap::new();
        for bug in &bugs {
            groups
                .entry(bug.species().get(method))
                .or_default()
                .push(bug.signature());
        }
        let centroids: HashMap<SpeciesId, Signature> = groups
            .into_iter()
            .filter_map(|(id, signatures)| Some((id, Signature::mean(signatures)?)))
            .collect();

        let distances: HashMap<SpeciesId, bugs_lib::utils::Float> = centroids
            .iter()
            .map(|(id, c)| {
                let d = if Some(*id) == reference_id {
                    0.
                } else {
                    c.distance(&reference_centroid)
                };
                (*id, d)
            })
            .collect();
        let max = distances
            .values()
            .copied()
            .fold(0., bugs_lib::utils::Float::max);

        let colors = distances
            .into_iter()
            .map(|(id, d)| {
                let t = if max > 0. { d / max } else { 0. };
                (id, gradient(t))
            })
            .collect();

        Self {
            method,
            reference: Some(reference.clone()),
            colors,
        }
    }

    pub(crate) fn color<T>(&self, bug: &Bug<T>) -> Color {
        self.colors
            .get(&bug.species().get(self.method))
            .cloned()
            .unwrap_or(NO_REFERENCE)
    }

    pub(crate) fn is_reference<T>(&self, bug: &Bug<T>) -> bool {
        self.reference
            .as_ref()
            .is_some_and(|r| r.contains(bug, self.method))
    }
}

fn gradient(t: bugs_lib::utils::Float) -> Color {
    let t = t.clamp(0., 1.);
    Color {
        a: 1.,
        r: NEAREST.r + (FARTHEST.r - NEAREST.r) * t,
        g: NEAREST.g + (FARTHEST.g - NEAREST.g) * t,
        b: NEAREST.b + (FARTHEST.b - NEAREST.b) * t,
    }
}
