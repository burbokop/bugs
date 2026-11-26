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

/// Species everything is compared with: the selected bug's species.
/// Kept after the bug dies, so the view doesn't go blank.
#[derive(Debug, Clone)]
pub(crate) struct SpeciesReference {
    pub tags: SpeciesTags,
    /// Used as the species centroid when the species has no living members left.
    pub signature: Signature,
}

impl SpeciesReference {
    pub(crate) fn of<T>(bug: &Bug<T>) -> Self {
        Self {
            tags: bug.species(),
            signature: bug.signature().clone(),
        }
    }
}

/// Colors bugs by how much their species differs from the reference species:
/// the reference species is red, the most different living species is blue,
/// with a gradient in between. The difference is the distance between species centroids
/// (average signatures of their living members).
pub(crate) struct SpeciesColoring {
    method: Method,
    reference: Option<SpeciesId>,
    colors: HashMap<SpeciesId, Color>,
}

impl SpeciesColoring {
    pub(crate) fn new<T>(
        environment: &Environment<T>,
        method: Method,
        reference: Option<&SpeciesReference>,
    ) -> Self {
        let Some(reference) = reference else {
            return Self {
                method,
                reference: None,
                colors: Default::default(),
            };
        };
        let reference_id = reference.tags.get(method);

        let bugs: Vec<_> = environment.bugs().collect();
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

        let reference_centroid = centroids.get(&reference_id).unwrap_or(&reference.signature);
        let distances: HashMap<SpeciesId, f64> = centroids
            .iter()
            .map(|(id, c)| {
                let d = if *id == reference_id {
                    0.
                } else {
                    c.distance(reference_centroid)
                };
                (*id, d)
            })
            .collect();
        let max = distances.values().copied().fold(0., f64::max);

        let colors = distances
            .into_iter()
            .map(|(id, d)| {
                let t = if max > 0. { d / max } else { 0. };
                (id, gradient(t))
            })
            .collect();

        Self {
            method,
            reference: Some(reference_id),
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
        self.reference == Some(bug.species().get(self.method))
    }
}

fn gradient(t: f64) -> Color {
    let t = t.clamp(0., 1.);
    Color {
        a: 1.,
        r: NEAREST.r + (FARTHEST.r - NEAREST.r) * t,
        g: NEAREST.g + (FARTHEST.g - NEAREST.g) * t,
        b: NEAREST.b + (FARTHEST.b - NEAREST.b) * t,
    }
}
