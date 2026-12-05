use bugs_lib::{
    color::Color,
    environment::Environment,
    species::{
        CorrespondenceBasis, Method, Speciation, SpeciesId, SpeciesRegistry, TreeFilter, TreeNode,
    },
    time_point::TimePoint,
    utils::{pretty_duration, Float},
};
use slint::{ModelRc, VecModel};

use crate::{
    app_utils::color_to_slint_rgba_f32_color, render::SpeciesReference, TreeBar, TreeInfo,
};

/// Species that never had this many members at once are hidden (unless they have shown descendants).
const MIN_PEAK_POPULATION: usize = 5;
/// The view can be zoomed, so it can afford quite a lot of rows.
const MAX_ROWS: usize = 400;
/// Bar thickness relative to row height: alive species are thick bars, extinct ones thin lines.
const ALIVE_THICKNESS: f32 = 0.7;
const EXTINCT_THICKNESS: f32 = 0.2;
const EXTINCT_ALPHA: Float = 0.6;
/// Longer ancestor chains are shortened in the summary.
const MAX_LISTED_ANCESTORS: usize = 12;

const HIGHLIGHT_NONE: i32 = 0;
const HIGHLIGHT_ANCESTOR: i32 = 1;
const HIGHLIGHT_SELECTED: i32 = 2;

pub(crate) struct Tree {
    pub info: TreeInfo,
    /// Species shown in each row, for mapping clicks to species.
    pub rows: Vec<SpeciesId>,
}

pub(crate) fn tree<T: TimePoint>(
    speciation: &Speciation<T>,
    method: Method,
    creation_time: &T,
    now: &T,
    filter: TreeFilter,
    selected_species: Option<SpeciesId>,
    // Extra line about the selection, e.g. how it corresponds to the other tree.
    selection_note: Option<String>,
) -> Tree {
    let registry = speciation.registry(method);
    let layout = registry.layout(creation_time, now, MIN_PEAK_POPULATION, MAX_ROWS, filter);

    let ancestors = ancestors(registry, selected_species);
    let highlight = |id: SpeciesId| {
        if Some(id) == selected_species {
            HIGHLIGHT_SELECTED
        } else if ancestors.contains(&id) {
            HIGHLIGHT_ANCESTOR
        } else {
            HIGHLIGHT_NONE
        }
    };

    let rows = layout.rows.max(1) as f32;
    let span = layout.time_span.max(1e-9) as f32;
    let x = |secs: Float| secs as f32 / span;

    let connectors = layout.nodes.iter().filter_map(|node| {
        let parent_row = node.parent_row?;
        // A connector is on the selected lineage if the child is (then its parent is too).
        let on_lineage = highlight(node.species) != HIGHLIGHT_NONE;
        Some(TreeBar {
            x: x(node.start),
            y: (parent_row as f32 + 0.5) / rows,
            w: 0.,
            h: (node.row - parent_row) as f32 / rows,
            color: if on_lineage {
                slint::Color::from_rgb_u8(0xff, 0x6a, 0x00)
            } else {
                slint::Color::from_rgb_u8(0x99, 0x99, 0x99)
            },
            highlight: if on_lineage {
                HIGHLIGHT_ANCESTOR
            } else {
                HIGHLIGHT_NONE
            },
            label: Default::default(),
            row_h: 1. / rows,
        })
    });
    let bars = layout.nodes.iter().map(|node| {
        let thickness = if node.alive {
            ALIVE_THICKNESS
        } else {
            EXTINCT_THICKNESS
        };
        TreeBar {
            x: x(node.start),
            y: (node.row as f32 + (1. - thickness) / 2.) / rows,
            w: x(node.end) - x(node.start),
            h: thickness / rows,
            color: color_to_slint_rgba_f32_color(&Color {
                a: if node.alive { 1. } else { EXTINCT_ALPHA },
                ..node.color.clone()
            })
            .into(),
            highlight: highlight(node.species),
            label: format!("#{}", node.species).into(),
            row_h: 1. / rows,
        }
    });
    // Connectors first so that bars are drawn over them.
    let bars: Vec<TreeBar> = connectors.chain(bars).collect();

    let mut summary = format!(
        "alive: {}, remembered: {}, ever existed: {}, shown: {} ({}peak population ≥ {})",
        registry.alive_count(),
        registry.len(),
        registry.ever_existed(),
        layout.rows,
        match filter {
            TreeFilter::All => "",
            TreeFilter::AliveOnly => "alive only, ",
        },
        layout.min_peak_population
    );
    if let Some(id) = selected_species {
        summary += "\n";
        summary += &describe_selected(
            registry,
            id,
            creation_time,
            &ancestors,
            &layout.nodes,
            filter,
        );
    }
    if let Some(note) = selection_note {
        summary += "\n";
        summary += &note;
    }

    Tree {
        info: TreeInfo {
            title: match method {
                Method::Incremental => "Incremental (classified at birth)",
                Method::Clustering => "Clustering (periodic splitting)",
            }
            .into(),
            summary: summary.into(),
            bars: ModelRc::new(VecModel::from(bars)),
        },
        rows: layout.nodes.iter().map(|n| n.species).collect(),
    }
}

/// Ancestors of `id`, closest first (not including `id` itself).
fn ancestors<T>(registry: &SpeciesRegistry<T>, id: Option<SpeciesId>) -> Vec<SpeciesId> {
    std::iter::successors(id, |id| registry.get(*id).and_then(|s| s.parent()))
        .skip(1)
        .collect()
}

fn describe_selected<T: TimePoint>(
    registry: &SpeciesRegistry<T>,
    id: SpeciesId,
    creation_time: &T,
    ancestors: &[SpeciesId],
    shown: &[TreeNode],
    filter: TreeFilter,
) -> String {
    let Some(s) = registry.get(id) else {
        return format!("selected: species #{id} (forgotten: it was tiny and is extinct)");
    };
    let since_start = |t: &T| pretty_duration(t.duration_since(creation_time));
    let mut text = format!(
        "selected: species #{} — population {}, peak {}, appeared at {}",
        id,
        s.population(),
        s.peak_population(),
        since_start(s.origin())
    );
    if let Some(extinction) = s.extinction() {
        text += &format!(", extinct at {}", since_start(extinction));
    }
    if !shown.iter().any(|n| n.species == id) {
        text += if s.is_extinct() && filter == TreeFilter::AliveOnly {
            " (hidden: extinct)"
        } else {
            " (hidden: too small)"
        };
    }

    text += "\nancestors: ";
    if ancestors.is_empty() {
        text += "none (root lineage)";
    } else {
        let shown_ancestors = ancestors.iter().take(MAX_LISTED_ANCESTORS);
        let mut chain: Vec<String> = shown_ancestors.map(|a| format!("#{a}")).collect();
        if ancestors.len() > MAX_LISTED_ANCESTORS {
            chain.push(format!(
                "… ({} more)",
                ancestors.len() - MAX_LISTED_ANCESTORS
            ));
        }
        text += &chain.join(" ← ");
    }
    text
}

fn method_name(method: Method) -> &'static str {
    match method {
        Method::Incremental => "incremental",
        Method::Clustering => "clustering",
    }
}

/// Species to select in the tree of `method` and a note about it.
/// A species picked in one tree is matched with the corresponding species of the other tree.
pub(crate) fn tree_selection<T>(
    environment: &Environment<T>,
    reference: Option<&SpeciesReference>,
    method: Method,
) -> (Option<SpeciesId>, Option<String>) {
    let (picked_method, picked) = match reference {
        None => return (None, None),
        Some(SpeciesReference::Bug { tags, .. }) => return (Some(tags.get(method)), None),
        Some(SpeciesReference::Species { method, id }) => (*method, *id),
    };
    let Some(c) = environment.corresponding_species(picked_method, picked) else {
        return if picked_method == method {
            (Some(picked), None)
        } else {
            (
                None,
                Some(format!(
                    "no {} species matches #{picked}",
                    method_name(method)
                )),
            )
        };
    };
    let basis = match c.basis {
        CorrespondenceBasis::LivingMembers { shared, total } => {
            format!("holds {shared} of the {total} living members of #{picked}")
        }
        CorrespondenceBasis::Founder => {
            format!("species of the founder of #{picked}, which has no living members")
        }
    };
    if picked_method == method {
        let note = format!(
            "matching {} species: #{} ({basis})",
            method_name(method.other()),
            c.species
        );
        (Some(picked), Some(note))
    } else {
        let note = format!(
            "selected as the match of {} species #{picked}: #{} {basis}",
            method_name(picked_method),
            c.species
        );
        (Some(c.species), Some(note))
    }
}
