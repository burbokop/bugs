use bugs_lib::{
    bug::Bug,
    color::Color,
    resources::{Resource, ResourceMap},
    utils::Float,
};

/// Color used for a resource everywhere in the UI.
pub(crate) fn resource_rgb(resource: Resource) -> (u8, u8, u8) {
    match resource {
        Resource::Hydrocarbon => (122, 88, 58),
        Resource::Sugar => (222, 176, 30),
        Resource::Atp => (40, 170, 220),
        Resource::Protein => (210, 64, 84),
        Resource::Acetate => (96, 168, 72),
        Resource::Ammonia => (140, 96, 210),
    }
}

/// Color of a bug that can't consume anything.
const NO_DIET_RGB: (u8, u8, u8) = (128, 128, 128);

/// Consumption genes of a bug as a map (resource -> consumption rate).
pub(crate) fn diet<T>(bug: &Bug<T>) -> ResourceMap {
    Resource::ALL
        .into_iter()
        .map(|r| (r, bug.consumption_rate(r)))
        .collect()
}

/// Colors of the resources in `diet` (see [`diet`]) with their shares (summing to 1), in
/// resource order. A single gray part for an empty diet.
pub(crate) fn diet_parts(diet: &ResourceMap) -> Vec<(Color, Float)> {
    let total = diet.total().unwrap();
    let color = |(r, g, b): (u8, u8, u8)| Color {
        a: 1.,
        r: r as Float / 255.,
        g: g as Float / 255.,
        b: b as Float / 255.,
    };
    if total <= 0. {
        return vec![(color(NO_DIET_RGB), 1.)];
    }
    diet.iter()
        .filter(|(_, a)| a.unwrap() > 0.)
        .map(|(r, a)| (color(resource_rgb(r)), a.unwrap() / total))
        .collect()
}

/// Splits `cells` between parts proportionally to their shares (largest remainder method).
/// Returns the part index of each cell.
pub(crate) fn allocate_cells(shares: &[Float], cells: usize) -> Vec<usize> {
    let exact: Vec<Float> = shares.iter().map(|s| s * cells as Float).collect();
    let mut counts: Vec<usize> = exact.iter().map(|x| x.floor() as usize).collect();
    let mut by_remainder: Vec<usize> = (0..shares.len()).collect();
    by_remainder.sort_by(|a, b| {
        (exact[*b] - exact[*b].floor()).total_cmp(&(exact[*a] - exact[*a].floor()))
    });
    let assigned: usize = counts.iter().sum();
    for i in by_remainder.into_iter().take(cells - assigned) {
        counts[i] += 1;
    }
    counts
        .iter()
        .enumerate()
        .flat_map(|(i, n)| std::iter::repeat_n(i, *n))
        .collect()
}

/// Average of resource colors weighted by amount. `None` for an empty map.
pub(crate) fn composition_rgb(resources: &ResourceMap) -> Option<(u8, u8, u8)> {
    let total = resources.total().unwrap();
    if total <= 0. {
        return None;
    }
    let mut rgb = (0., 0., 0.);
    for (r, amount) in resources.iter() {
        let w = amount.unwrap() / total;
        let (cr, cg, cb) = resource_rgb(r);
        rgb.0 += cr as Float * w;
        rgb.1 += cg as Float * w;
        rgb.2 += cb as Float * w;
    }
    Some((rgb.0 as u8, rgb.1 as u8, rgb.2 as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_allocated_proportionally() {
        assert_eq!(allocate_cells(&[0.5, 0.5], 4), vec![0, 0, 1, 1]);
        let cells = allocate_cells(&[0.7, 0.2, 0.1], 16);
        assert_eq!(cells.len(), 16);
        let count = |i| cells.iter().filter(|c| **c == i).count();
        assert_eq!((count(0), count(1), count(2)), (11, 3, 2));
        assert_eq!(allocate_cells(&[1.], 4), vec![0; 4]);
    }
}
