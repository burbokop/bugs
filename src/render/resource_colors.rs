use bugs_lib::resources::{Resource, ResourceMap};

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
        rgb.0 += cr as f64 * w;
        rgb.1 += cg as f64 * w;
        rgb.2 += cb as f64 * w;
    }
    Some((rgb.0 as u8, rgb.1 as u8, rgb.2 as u8))
}
