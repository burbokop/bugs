//! Geometry of bodies: rounded convex polygons and circles, their distances and escape vectors.
//!
//! Every body shape is a convex core polygon (1 to [`MAX_VERTICES`] vertices) inflated by a
//! rounding radius (the Minkowski sum with a circle). A capsule is a segment plus a radius, a
//! circle is a point plus a radius. One distance routine therefore covers every pair of shapes:
//! the signed distance between two cores minus the sum of their radii.

use std::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

use serde::{Deserialize, Serialize};

use crate::utils::Float;

/// Plain 2d vector used by the physics (cheaper to work with than the generic math types).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct V2 {
    pub x: Float,
    pub y: Float,
}

impl V2 {
    pub const ZERO: V2 = V2 { x: 0., y: 0. };

    #[inline]
    pub const fn new(x: Float, y: Float) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn dot(self, o: V2) -> Float {
        self.x * o.x + self.y * o.y
    }

    #[inline]
    pub fn cross(self, o: V2) -> Float {
        self.x * o.y - self.y * o.x
    }

    #[inline]
    pub fn len_sqr(self) -> Float {
        self.dot(self)
    }

    #[inline]
    pub fn len(self) -> Float {
        self.len_sqr().sqrt()
    }

    /// Unit vector of the same direction, or `fallback` for a (nearly) zero vector.
    #[inline]
    pub fn normalized_or(self, fallback: V2) -> V2 {
        let l = self.len();
        if l > 1e-12 {
            self * (1. / l)
        } else {
            fallback
        }
    }

    /// Rotated by the angle whose cosine and sine are given.
    #[inline]
    pub fn rotated(self, cos: Float, sin: Float) -> V2 {
        V2::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos)
    }

    /// Perpendicular pointing to the right of `self` (clockwise rotation by 90°).
    #[inline]
    pub fn perp_cw(self) -> V2 {
        V2::new(self.y, -self.x)
    }
}

impl Add for V2 {
    type Output = V2;
    #[inline]
    fn add(self, o: V2) -> V2 {
        V2::new(self.x + o.x, self.y + o.y)
    }
}

impl AddAssign for V2 {
    #[inline]
    fn add_assign(&mut self, o: V2) {
        self.x += o.x;
        self.y += o.y;
    }
}

impl Sub for V2 {
    type Output = V2;
    #[inline]
    fn sub(self, o: V2) -> V2 {
        V2::new(self.x - o.x, self.y - o.y)
    }
}

impl SubAssign for V2 {
    #[inline]
    fn sub_assign(&mut self, o: V2) {
        self.x -= o.x;
        self.y -= o.y;
    }
}

impl Mul<Float> for V2 {
    type Output = V2;
    #[inline]
    fn mul(self, k: Float) -> V2 {
        V2::new(self.x * k, self.y * k)
    }
}

impl Neg for V2 {
    type Output = V2;
    #[inline]
    fn neg(self) -> V2 {
        V2::new(-self.x, -self.y)
    }
}

impl From<crate::math::Point<Float>> for V2 {
    #[inline]
    fn from(p: crate::math::Point<Float>) -> Self {
        V2::new(*p.x(), *p.y())
    }
}

impl From<V2> for crate::math::Point<Float> {
    #[inline]
    fn from(v: V2) -> Self {
        (v.x, v.y).into()
    }
}

pub const MAX_VERTICES: usize = 6;

/// Convex polygon (counter clockwise, 1 to [`MAX_VERTICES`] vertices) inflated by `radius`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundedPolygon {
    vertices: [V2; MAX_VERTICES],
    len: u8,
    pub radius: Float,
}

impl RoundedPolygon {
    /// `vertices` must be convex and counter clockwise (y up). 1 vertex is a circle, 2 a capsule.
    pub fn new(vertices: &[V2], radius: Float) -> Self {
        assert!(!vertices.is_empty() && vertices.len() <= MAX_VERTICES);
        let mut v = [V2::ZERO; MAX_VERTICES];
        v[..vertices.len()].copy_from_slice(vertices);
        Self {
            vertices: v,
            len: vertices.len() as u8,
            radius,
        }
    }

    pub fn circle(center: V2, radius: Float) -> Self {
        Self::new(&[center], radius)
    }

    #[inline]
    pub fn vertices(&self) -> &[V2] {
        &self.vertices[..self.len as usize]
    }

    /// The same shape rotated (by the angle with the given cosine and sine) and moved by `offset`.
    #[inline]
    pub fn transformed(&self, offset: V2, cos: Float, sin: Float) -> Self {
        let mut r = *self;
        for v in &mut r.vertices[..self.len as usize] {
            *v = v.rotated(cos, sin) + offset;
        }
        r
    }

    /// The same core with another radius.
    #[inline]
    pub fn with_radius(&self, radius: Float) -> Self {
        Self { radius, ..*self }
    }

    /// The same shape scaled around the origin by `k`.
    pub fn scaled(&self, k: Float) -> Self {
        let mut r = *self;
        for v in &mut r.vertices[..self.len as usize] {
            *v = *v * k;
        }
        r.radius *= k;
        r
    }

    /// Distance from the origin to the farthest point of the shape.
    pub fn bounding_radius(&self) -> Float {
        self.vertices().iter().map(|v| v.len()).fold(0., Float::max) + self.radius
    }

    /// Squared radius of gyration around the origin: the polar second moment of the area divided
    /// by the area (computed from the outline with `arc_segments` segments per corner). The
    /// moment of inertia of a uniform body of this shape is its mass times this.
    pub fn gyration_radius_sqr(&self, arc_segments: usize) -> Float {
        let outline = self.outline(arc_segments);
        let (mut area, mut moment) = (0., 0.);
        for i in 0..outline.len() {
            let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
            let cross = a.cross(b);
            area += cross;
            moment += cross * (a.dot(a) + a.dot(b) + b.dot(b));
        }
        // area is half of the sum, the polar moment a twelfth of it
        (moment / 12.) / (area / 2.)
    }

    /// Points of the outline, counter clockwise, with `arc_segments` segments per rounded corner.
    pub fn outline(&self, arc_segments: usize) -> Vec<V2> {
        let vs = self.vertices();
        let n = vs.len();
        if n == 1 {
            let steps = arc_segments.max(2) * 4;
            return (0..steps)
                .map(|i| {
                    let a = crate::utils::float_consts::TAU * i as Float / steps as Float;
                    vs[0] + V2::new(a.cos(), a.sin()) * self.radius
                })
                .collect();
        }
        let mut result = Vec::with_capacity(n * (arc_segments + 1));
        for i in 0..n {
            let prev = vs[(i + n - 1) % n];
            let v = vs[i];
            let next = vs[(i + 1) % n];
            let n0 = (v - prev).perp_cw().normalized_or(V2::new(1., 0.));
            let n1 = (next - v).perp_cw().normalized_or(V2::new(1., 0.));
            let a0 = n0.y.atan2(n0.x);
            let mut a1 = n1.y.atan2(n1.x);
            if a1 < a0 {
                a1 += crate::utils::float_consts::TAU;
            }
            for k in 0..=arc_segments {
                let a = a0 + (a1 - a0) * k as Float / arc_segments as Float;
                result.push(v + V2::new(a.cos(), a.sin()) * self.radius);
            }
        }
        result
    }
}

/// Shapes of bug bodies, chosen by genes. All face +x.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BodyShape {
    Capsule,
    /// A capsule with a pointy front.
    PointyCapsule,
    /// A rectangle with smooth corners.
    RoundedRect,
    /// A prolonged hexagon with smooth corners.
    Hexagon,
    /// A diamond with smooth corners.
    Diamond,
}

impl BodyShape {
    pub const COUNT: usize = 5;

    pub const ALL: [BodyShape; Self::COUNT] = [
        BodyShape::Capsule,
        BodyShape::PointyCapsule,
        BodyShape::RoundedRect,
        BodyShape::Hexagon,
        BodyShape::Diamond,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    /// How much of its box (outline area × depth) a body fills: a rounded rectangle is a box, a
    /// capsule has a round cross-section, pointed bodies taper in depth too.
    pub const fn fullness(self) -> Float {
        match self {
            BodyShape::Capsule | BodyShape::PointyCapsule => crate::utils::float_consts::FRAC_PI_4,
            BodyShape::RoundedRect => 1.,
            BodyShape::Hexagon => 0.75,
            BodyShape::Diamond => 2. / 3.,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            BodyShape::Capsule => "capsule",
            BodyShape::PointyCapsule => "pointy capsule",
            BodyShape::RoundedRect => "rounded rectangle",
            BodyShape::Hexagon => "hexagon",
            BodyShape::Diamond => "diamond",
        }
    }

    /// Outline of a body which spans `-half_length..half_length` along x (the heading) and
    /// `-half_width..half_width` along y. Any proportions work: capsules and hexagons wider than
    /// long lie across the heading.
    pub fn polygon(self, half_length: Float, half_width: Float) -> RoundedPolygon {
        let (l, w) = (half_length, half_width);
        let short = l.min(w);
        match self {
            BodyShape::Capsule => {
                let r = short;
                if (l - w).abs() < 1e-9 * l.max(w) {
                    RoundedPolygon::circle(V2::ZERO, r)
                } else if w < l {
                    RoundedPolygon::new(&[V2::new(-(l - r), 0.), V2::new(l - r, 0.)], r)
                } else {
                    RoundedPolygon::new(&[V2::new(0., -(w - r)), V2::new(0., w - r)], r)
                }
            }
            BodyShape::PointyCapsule => {
                let r = 0.35 * short;
                let (a, b) = (l - r, w - r);
                RoundedPolygon::new(
                    &[
                        V2::new(a, 0.),
                        V2::new(0., b),
                        V2::new(-0.7 * a, 0.7 * b),
                        V2::new(-a, 0.),
                        V2::new(-0.7 * a, -0.7 * b),
                        V2::new(0., -b),
                    ],
                    r,
                )
            }
            BodyShape::RoundedRect => {
                let r = 0.4 * short;
                let (a, b) = (l - r, w - r);
                RoundedPolygon::new(
                    &[
                        V2::new(-a, -b),
                        V2::new(a, -b),
                        V2::new(a, b),
                        V2::new(-a, b),
                    ],
                    r,
                )
            }
            BodyShape::Hexagon => {
                let r = 0.3 * short;
                // pointed ends on the long axis
                let (a, b) = (l.max(w) - r, short - r);
                let c = a - 0.8 * b;
                let hexagon = [
                    V2::new(a, 0.),
                    V2::new(c, b),
                    V2::new(-c, b),
                    V2::new(-a, 0.),
                    V2::new(-c, -b),
                    V2::new(c, -b),
                ];
                if w <= l {
                    RoundedPolygon::new(&hexagon, r)
                } else {
                    // rotated by 90°, still counter clockwise
                    RoundedPolygon::new(&hexagon.map(|v| V2::new(-v.y, v.x)), r)
                }
            }
            BodyShape::Diamond => {
                let r = 0.3 * short;
                let (a, b) = (l - r, w - r);
                RoundedPolygon::new(
                    &[
                        V2::new(a, 0.),
                        V2::new(0., b),
                        V2::new(-a, 0.),
                        V2::new(0., -b),
                    ],
                    r,
                )
            }
        }
    }
}

/// Physical properties of a body shape with given proportions, for half length 1. They scale
/// with the half length `L`: area and squared radius of gyration with `L²`, volume with `L³`,
/// linear drags with `L`, rotational drag with `L³`.
///
/// Bodies are drawn and collide in 2d, but they have a depth: the shorter of their axes (a
/// square is a cube, a slender body a rod, a wide one a plank lying across). Their volume is the
/// outline area × depth × [`BodyShape::fullness`].
///
/// Drag comes from the outline. Every piece of the outline facing the motion pushes the medium
/// away: its drag grows with the square of how directly it faces the motion (a flat front
/// facing it pays fully, a slanted one much less). Every piece also has a little skin friction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyGeometry {
    pub area: Float,
    pub volume: Float,
    /// Depth (the shorter axis, `2 × min(1, aspect)`).
    pub depth: Float,
    pub gyration_radius_sqr: Float,
    /// Drag of moving forward (along the heading).
    pub forward_drag: Float,
    /// Drag of moving sideways.
    pub side_drag: Float,
    /// Drag of rotating.
    pub rotation_drag: Float,
}

/// Skin friction per unit of outline length, relative to the drag of a surface facing the
/// motion directly.
pub const SKIN_FRICTION: Float = 0.03;

impl BodyGeometry {
    /// `aspect` is the half width relative to the half length.
    pub fn new(shape: BodyShape, aspect: Float) -> Self {
        let outline = shape.polygon(1., aspect).outline(16);
        let n = outline.len();
        let (mut area2, mut moment12) = (0., 0.);
        let (mut forward, mut side, mut rotation) = (0., 0., 0.);
        for i in 0..n {
            let (a, b) = (outline[i], outline[(i + 1) % n]);
            let cross = a.cross(b);
            area2 += cross;
            moment12 += cross * (a.dot(a) + a.dot(b) + b.dot(b));

            let d = b - a;
            let len = d.len();
            if len <= 0. {
                continue;
            }
            let normal = d.perp_cw() * (1. / len);
            let mid = (a + b) * 0.5;
            // only the side facing the motion pushes the medium (the front when moving forward,
            // one side when moving sideways: the shape is symmetric across the heading)
            if normal.x > 0. {
                forward += normal.x * normal.x * len;
            }
            if normal.y > 0. {
                side += normal.y * normal.y * len;
            }
            // rotating: a point moves with `ω × p`, half of the outline faces the motion
            rotation += 0.5 * mid.cross(normal).powi(2) * len;
            forward += SKIN_FRICTION * len;
            side += SKIN_FRICTION * len;
            rotation += SKIN_FRICTION * mid.len_sqr() * len;
        }
        let area = area2 / 2.;
        let depth = 2. * aspect.min(1.);
        Self {
            area,
            volume: area * depth * shape.fullness(),
            depth,
            gyration_radius_sqr: (moment12 / 12.) / area,
            forward_drag: forward,
            side_drag: side,
            rotation_drag: rotation,
        }
    }
}

/// Decorations of bug bodies, chosen by genes. They are cosmetic, but other bugs see them
/// (they are part of the nearest bug input of the brain), so they can mark kin or foes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Decoration {
    None,
    /// Short hairs evenly distributed along the outline.
    Hairs,
    /// Long tentacles trailing behind (rope physics, simulated by the renderer).
    Tentacles,
    /// A whip-like tail.
    Flagellum,
}

impl Decoration {
    pub const COUNT: usize = 4;

    pub const ALL: [Decoration; Self::COUNT] = [
        Decoration::None,
        Decoration::Hairs,
        Decoration::Tentacles,
        Decoration::Flagellum,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            Decoration::None => "none",
            Decoration::Hairs => "hairs",
            Decoration::Tentacles => "tentacles",
            Decoration::Flagellum => "flagellum",
        }
    }
}

/// Result of a distance query between two shapes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Separation {
    /// Signed distance between the cores: negative when the cores overlap.
    pub core_distance: Float,
    /// Unit vector pointing from the first shape towards the second one: moving the second
    /// shape along it (or the first one against it) separates them.
    pub normal: V2,
}

impl Separation {
    /// Signed distance between the shapes inflated by `ra` and `rb` (negative: overlap depth).
    #[inline]
    pub fn distance(&self, ra: Float, rb: Float) -> Float {
        self.core_distance - ra - rb
    }

    fn flipped(self) -> Self {
        Self {
            core_distance: self.core_distance,
            normal: -self.normal,
        }
    }
}

/// Closest point to `p` on the segment `a..b`.
#[inline]
fn closest_on_segment(p: V2, a: V2, b: V2) -> V2 {
    let ab = b - a;
    let l = ab.len_sqr();
    if l <= 0. {
        return a;
    }
    let t = ((p - a).dot(ab) / l).clamp(0., 1.);
    a + ab * t
}

/// Separation of a point (zero radius core) from the core of `poly`. `fallback` is the normal
/// used when the point is exactly on a degenerate core.
pub fn point_separation(poly: &RoundedPolygon, p: V2, fallback: V2) -> Separation {
    let vs = poly.vertices();
    let n = vs.len();
    if n == 1 {
        let d = p - vs[0];
        return Separation {
            core_distance: d.len(),
            normal: d.normalized_or(fallback),
        };
    }
    // closest point on the boundary, and whether `p` is inside (on the inner side of every edge)
    let mut best = Float::INFINITY;
    let mut best_point = vs[0];
    let mut inside = n > 2;
    // for a point inside: the edge it is closest to (smallest depth)
    let mut min_depth = Float::INFINITY;
    let mut min_depth_normal = fallback;
    for i in 0..n {
        let a = vs[i];
        let b = vs[(i + 1) % n];
        if n == 2 && i == 1 {
            break;
        }
        let c = closest_on_segment(p, a, b);
        let d = (p - c).len_sqr();
        if d < best {
            best = d;
            best_point = c;
        }
        let normal = (b - a).perp_cw().normalized_or(fallback);
        let s = (p - a).dot(normal);
        if s > 0. {
            inside = false;
        } else if -s < min_depth {
            min_depth = -s;
            min_depth_normal = normal;
        }
    }
    if inside {
        Separation {
            core_distance: -min_depth,
            normal: min_depth_normal,
        }
    } else {
        let d = p - best_point;
        Separation {
            core_distance: best.sqrt(),
            normal: d.normalized_or(fallback),
        }
    }
}

/// Edge normals and edges of a core, as (start vertex, end vertex, outward normal).
/// A segment core has both of its sides, a single point has none.
#[inline]
fn edges(vs: &[V2]) -> impl Iterator<Item = (V2, V2, V2)> + '_ {
    let n = vs.len();
    let count = if n == 1 { 0 } else { n };
    (0..count).map(move |i| {
        let a = vs[i];
        let b = vs[(i + 1) % n];
        (a, b, (b - a).perp_cw().normalized_or(V2::new(1., 0.)))
    })
}

/// Largest separation of `b` from `a` along the edge normals of `a` (`b` beyond every
/// edge means positive). Returns the separation and the normal.
#[inline]
fn max_edge_separation(a: &[V2], b: &[V2]) -> (Float, V2) {
    let mut best = (Float::NEG_INFINITY, V2::new(1., 0.));
    for (start, _, normal) in edges(a) {
        let s = b
            .iter()
            .map(|v| (*v - start).dot(normal))
            .fold(Float::INFINITY, Float::min);
        if s > best.0 {
            best = (s, normal);
        }
    }
    best
}

/// Separation between the cores of `a` and `b` (radii are ignored). `fallback` is the normal
/// used for coinciding degenerate cores (e.g. two points at the same position).
pub fn separation(a: &RoundedPolygon, b: &RoundedPolygon, fallback: V2) -> Separation {
    let (av, bv) = (a.vertices(), b.vertices());
    if bv.len() == 1 {
        return point_separation(a, bv[0], fallback);
    }
    if av.len() == 1 {
        return point_separation(b, av[0], -fallback).flipped();
    }

    // SAT: overlapping cores have a negative separation along some edge normal of one of them
    let (sa, na) = max_edge_separation(av, bv);
    let (sb, nb) = max_edge_separation(bv, av);
    if sa <= 0. && sb <= 0. {
        // overlap: escape along the axis of least penetration
        return if sa >= sb {
            Separation {
                core_distance: sa,
                normal: na,
            }
        } else {
            Separation {
                core_distance: sb,
                normal: -nb,
            }
        };
    }

    // disjoint: the exact distance is between a vertex of one core and an edge of the other
    let mut best = Float::INFINITY;
    let mut normal = fallback;
    let mut test = |p: &V2, x: V2, y: V2, from_a: bool| {
        let c = closest_on_segment(*p, x, y);
        let d = (*p - c).len_sqr();
        if d < best {
            best = d;
            // pointing from a to b
            normal = if from_a { c - *p } else { *p - c };
        }
    };
    for p in av {
        for (x, y, _) in edges(bv).take(if bv.len() == 2 { 1 } else { bv.len() }) {
            test(p, x, y, true);
        }
    }
    for p in bv {
        for (x, y, _) in edges(av).take(if av.len() == 2 { 1 } else { av.len() }) {
            test(p, x, y, false);
        }
    }
    Separation {
        core_distance: best.sqrt(),
        normal: normal.normalized_or(fallback),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_abs_diff_eq;

    fn rect(w: Float, h: Float, at: V2) -> RoundedPolygon {
        RoundedPolygon::new(
            &[
                V2::new(-w, -h) + at,
                V2::new(w, -h) + at,
                V2::new(w, h) + at,
                V2::new(-w, h) + at,
            ],
            0.,
        )
    }

    const X: V2 = V2::new(1., 0.);

    #[test]
    fn circles() {
        let a = RoundedPolygon::circle(V2::ZERO, 1.);
        let b = RoundedPolygon::circle(V2::new(3., 4.), 2.);
        let s = separation(&a, &b, X);
        assert_abs_diff_eq!(s.core_distance, 5.);
        assert_abs_diff_eq!(s.distance(a.radius, b.radius), 2.);
        assert_abs_diff_eq!(s.normal.x, 0.6);
        assert_abs_diff_eq!(s.normal.y, 0.8);
        // coinciding centers use the fallback normal
        let s = separation(&a, &a, V2::new(0., 1.));
        assert_eq!(s.normal, V2::new(0., 1.));
    }

    #[test]
    fn capsule_and_point() {
        let capsule = RoundedPolygon::new(&[V2::new(-2., 0.), V2::new(2., 0.)], 1.);
        let s = point_separation(&capsule, V2::new(1., 3.), X);
        assert_abs_diff_eq!(s.core_distance, 3.);
        assert_eq!(s.normal, V2::new(0., 1.));
        let s = point_separation(&capsule, V2::new(1., -3.), X);
        assert_eq!(s.normal, V2::new(0., -1.));
        let s = point_separation(&capsule, V2::new(5., 4.), X);
        assert_abs_diff_eq!(s.core_distance, 5.);
    }

    #[test]
    fn point_inside_polygon_has_negative_distance() {
        let r = rect(2., 1., V2::ZERO);
        let s = point_separation(&r, V2::new(1.5, 0.2), X);
        assert_abs_diff_eq!(s.core_distance, -0.5);
        assert_eq!(s.normal, V2::new(1., 0.));
    }

    #[test]
    fn disjoint_rects() {
        let a = rect(1., 1., V2::ZERO);
        // corner to corner
        let b = rect(1., 1., V2::new(5., 6.));
        let s = separation(&a, &b, X);
        assert_abs_diff_eq!(s.core_distance, 5., epsilon = 1e-12);
        assert_abs_diff_eq!(s.normal.x, 0.6, epsilon = 1e-12);
        assert_abs_diff_eq!(s.normal.y, 0.8, epsilon = 1e-12);
        // face to face
        let b = rect(1., 1., V2::new(0., -4.));
        let s = separation(&a, &b, X);
        assert_abs_diff_eq!(s.core_distance, 2., epsilon = 1e-12);
        assert_abs_diff_eq!(s.normal.y, -1., epsilon = 1e-12);
    }

    #[test]
    fn overlapping_rects_escape_along_least_penetration() {
        let a = rect(2., 1., V2::ZERO);
        let b = rect(1., 1., V2::new(2.5, 0.5));
        let s = separation(&a, &b, X);
        // overlap is 0.5 along x and 1.5 along y
        assert_abs_diff_eq!(s.core_distance, -0.5, epsilon = 1e-12);
        assert_abs_diff_eq!(s.normal.x, 1., epsilon = 1e-12);
        let s = separation(&b, &a, X);
        assert_abs_diff_eq!(s.core_distance, -0.5, epsilon = 1e-12);
        assert_abs_diff_eq!(s.normal.x, -1., epsilon = 1e-12);
    }

    #[test]
    fn segments() {
        let a = RoundedPolygon::new(&[V2::new(-1., 0.), V2::new(1., 0.)], 0.5);
        let b = RoundedPolygon::new(&[V2::new(0., 2.), V2::new(0., 4.)], 0.5);
        let s = separation(&a, &b, X);
        assert_abs_diff_eq!(s.core_distance, 2.);
        assert_eq!(s.normal, V2::new(0., 1.));
        assert_abs_diff_eq!(s.distance(a.radius, b.radius), 1.);
        // crossing segments overlap
        let c = RoundedPolygon::new(&[V2::new(0., -1.), V2::new(0., 1.)], 0.5);
        assert!(separation(&a, &c, X).core_distance <= 0.);
    }

    #[test]
    fn symmetric() {
        let a = RoundedPolygon::new(
            &[
                V2::new(2., 0.),
                V2::new(0., 1.),
                V2::new(-2., 0.),
                V2::new(0., -1.),
            ],
            0.3,
        );
        for (cos, sin, offset) in [
            (1., 0., V2::new(3., 1.)),
            (0.6, 0.8, V2::new(-2., 2.5)),
            (0., 1., V2::new(1., 0.5)),
        ] {
            let b = a.transformed(offset, cos, sin);
            let ab = separation(&a, &b, X);
            let ba = separation(&b, &a, X);
            assert_abs_diff_eq!(ab.core_distance, ba.core_distance, epsilon = 1e-9);
            assert_abs_diff_eq!(ab.normal.x, -ba.normal.x, epsilon = 1e-9);
            assert_abs_diff_eq!(ab.normal.y, -ba.normal.y, epsilon = 1e-9);
        }
    }

    #[test]
    fn moving_along_normal_separates() {
        let a = rect(2., 1., V2::ZERO).with_radius(0.5);
        let b = RoundedPolygon::new(&[V2::new(1., 1.), V2::new(3., 2.)], 0.5);
        let s = separation(&a, &b, X);
        let depth = -s.distance(a.radius, b.radius);
        assert!(depth > 0.);
        let moved = b.transformed(s.normal * (depth + 1e-9), 1., 0.);
        assert!(separation(&a, &moved, X).distance(a.radius, b.radius) >= -1e-9);
    }

    #[test]
    fn body_shapes_are_convex_counter_clockwise_and_fit_their_box() {
        for (shape, (l, w)) in BodyShape::ALL
            .iter()
            .flat_map(|s| [(*s, (3., 1.)), (*s, (1., 3.)), (*s, (2., 2.))])
        {
            let p = shape.polygon(l, w);
            let vs = p.vertices();
            if vs.len() > 2 {
                for i in 0..vs.len() {
                    let (a, b, c) = (vs[i], vs[(i + 1) % vs.len()], vs[(i + 2) % vs.len()]);
                    assert!(
                        (b - a).cross(c - b) > 0.,
                        "{shape:?} is not convex ccw at {i}"
                    );
                }
            }
            // the outline is sampled, so extremes between samples are missed slightly
            let outline = p.outline(32);
            let max_x = outline.iter().map(|v| v.x.abs()).fold(0., Float::max);
            let max_y = outline.iter().map(|v| v.y.abs()).fold(0., Float::max);
            assert_abs_diff_eq!(max_x, l, epsilon = 1e-3);
            assert_abs_diff_eq!(max_y, w, epsilon = 1e-3);
        }
    }

    #[test]
    fn gyration_radius_of_simple_shapes() {
        // a circle of radius r: r² / 2
        let circle = RoundedPolygon::circle(V2::ZERO, 2.);
        assert_abs_diff_eq!(circle.gyration_radius_sqr(64), 2., epsilon = 1e-2);
        // a 2a x 2b rectangle: (a² + b²) / 3
        assert_abs_diff_eq!(
            rect(3., 1., V2::ZERO).gyration_radius_sqr(1),
            10. / 3.,
            epsilon = 1e-9
        );
        // a circle of radius 1: area π, r²/2
        let g = BodyGeometry::new(BodyShape::Capsule, 1.);
        assert_abs_diff_eq!(g.area, crate::utils::float_consts::PI, epsilon = 1e-2);
        assert_abs_diff_eq!(g.gyration_radius_sqr, 0.5, epsilon = 1e-2);
    }

    #[test]
    fn body_drag_follows_geometry() {
        let g = |shape, aspect| BodyGeometry::new(shape, aspect);
        // drags of bodies of equal area (lengths scale with the square root of area)
        let forward = |shape, aspect: Float| {
            let g = g(shape, aspect);
            g.forward_drag / g.area.sqrt()
        };
        // a pointed front slips through, a flat one pushes
        assert!(forward(BodyShape::Diamond, 0.5) < 0.8 * forward(BodyShape::RoundedRect, 0.5));
        assert!(forward(BodyShape::Capsule, 0.25) < 0.5 * forward(BodyShape::Capsule, 4.));
        // slender bodies have low forward and high side drag, wide ones the opposite
        let slender = g(BodyShape::Capsule, 0.25);
        let wide = g(BodyShape::Capsule, 4.);
        assert!(slender.forward_drag < slender.side_drag);
        assert!(wide.forward_drag > wide.side_drag);
        // at equal area, proportions far from 1 rotate harder
        let rotation_per_area = |aspect: Float| {
            let g = g(BodyShape::RoundedRect, aspect);
            g.gyration_radius_sqr / g.area
        };
        assert!(rotation_per_area(1.) < rotation_per_area(0.25));
        assert!(rotation_per_area(1.) < rotation_per_area(4.));
    }

    #[test]
    fn outline_is_at_radius_from_core() {
        let shape = RoundedPolygon::new(
            &[
                V2::new(2., 0.),
                V2::new(1., 1.),
                V2::new(-1., 1.),
                V2::new(-2., 0.),
            ],
            0.5,
        );
        let outline = shape.outline(4);
        assert_eq!(outline.len(), 4 * 5);
        for p in outline {
            let s = point_separation(&shape.with_radius(0.), p, X);
            assert_abs_diff_eq!(s.core_distance, 0.5, epsilon = 1e-5);
            assert!(p.len() <= shape.bounding_radius() + 1e-5);
        }
    }
}
