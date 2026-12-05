//! Drawing bug bodies (their hit box shapes) and their decorations.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use bugs_lib::{
    bug::Bug,
    color::Color as BugColor,
    math::{Matrix, Point},
    shape::{point_separation, Decoration, RoundedPolygon, V2},
    utils::Float,
};
use sdl2::{gfx::primitives::DrawRenderer, pixels::Color, render::Canvas, surface::Surface};

use crate::render::sdl::color_to_sdl2_rgba_color;

/// Segments of a tentacle.
const TENTACLE_SEGMENTS: usize = 8;
/// Tentacle length relative to the body's size (square root of its area).
const TENTACLE_LENGTH: Float = 1.35;
/// Fraction of velocity a tentacle point keeps per frame.
const TENTACLE_DAMPING: Float = 0.85;

/// A rope simulated with verlet integration, its first point pinned to the body.
struct Rope {
    points: [V2; TENTACLE_SEGMENTS + 1],
    previous: [V2; TENTACLE_SEGMENTS + 1],
}

impl Rope {
    fn new(anchor: V2, direction: V2, segment: Float) -> Self {
        let points = std::array::from_fn(|i| anchor + direction * (segment * i as Float));
        Self {
            points,
            previous: points,
        }
    }

    /// One frame: points keep their velocity (damped), then sway a little and are pulled back
    /// to their segment length, following the anchor.
    fn step(&mut self, anchor: V2, segment: Float, sway: V2) {
        for i in 1..self.points.len() {
            let velocity = (self.points[i] - self.previous[i]) * TENTACLE_DAMPING;
            self.previous[i] = self.points[i];
            self.points[i] += velocity + sway * (i as Float / TENTACLE_SEGMENTS as Float);
        }
        self.points[0] = anchor;
        self.previous[0] = anchor;
        for i in 1..self.points.len() {
            let d = self.points[i] - self.points[i - 1];
            let len = d.len();
            if len > 1e-9 {
                self.points[i] = self.points[i - 1] + d * (segment / len);
            }
        }
    }
}

struct Tentacles {
    ropes: Vec<Rope>,
    /// Frame in which these tentacles were drawn last.
    frame: u64,
}

/// State of decorations which persists between frames (rope physics of tentacles).
/// Only bugs that are drawn are simulated.
#[derive(Default)]
pub(crate) struct DecorationState {
    tentacles: RefCell<HashMap<usize, Tentacles>>,
    frame: Cell<u64>,
}

impl DecorationState {
    /// Call once per frame after drawing: forgets tentacles of bugs that weren't drawn.
    pub(crate) fn end_frame(&self) {
        let frame = self.frame.get();
        self.tentacles.borrow_mut().retain(|_, t| t.frame == frame);
        self.frame.set(frame + 1);
    }
}

fn to_screen(transformation: &Matrix<Float>, p: V2) -> V2 {
    (transformation * &Point::from((p.x, p.y))).into()
}

fn line(canvas: &mut Canvas<Surface>, a: V2, b: V2, width: Float, color: Color) {
    if width <= 1.5 {
        let _ = canvas.line(a.x as i16, a.y as i16, b.x as i16, b.y as i16, color);
    } else {
        let _ = canvas.thick_line(
            a.x as i16,
            a.y as i16,
            b.x as i16,
            b.y as i16,
            width.min(255.) as u8,
            color,
        );
    }
}

fn polygon(
    canvas: &mut Canvas<Surface>,
    points: &[V2],
    fill: Option<Color>,
    outline: Option<Color>,
) {
    let vx: Vec<i16> = points.iter().map(|p| p.x as i16).collect();
    let vy: Vec<i16> = points.iter().map(|p| p.y as i16).collect();
    if let Some(color) = fill {
        let _ = canvas.filled_polygon(&vx, &vy, color);
    }
    if let Some(color) = outline {
        let _ = canvas.polygon(&vx, &vy, color);
    }
}

/// How a bug body is filled.
pub(crate) enum BodyFill {
    Color(BugColor),
    /// Sectors of the given colors and shares (summing to 1).
    Parts(Vec<(BugColor, Float)>),
}

/// Draws the body of `bug` (its hit box) with an outline extending inwards (in a color
/// contrasting with the fill), and its decoration. `reference` adds a thick outline (bug of the
/// selected species).
pub(crate) fn draw_bug<T>(
    canvas: &mut Canvas<Surface>,
    state: &DecorationState,
    bug: &Bug<T>,
    transformation: &Matrix<Float>,
    scale: Float,
    fill: BodyFill,
    reference: bool,
) {
    let center = to_screen(transformation, bug.position().into());
    let average_fill = match &fill {
        BodyFill::Color(c) => color_to_sdl2_rgba_color(c),
        BodyFill::Parts(parts) => {
            let (mut r, mut g, mut b) = (0., 0., 0.);
            for (c, share) in parts {
                let c = color_to_sdl2_rgba_color(c);
                r += c.r as Float * share;
                g += c.g as Float * share;
                b += c.b as Float * share;
            }
            Color::RGB(r as u8, g as u8, b as u8)
        }
    };
    let pixels = bug.bounding_radius() * scale;
    if pixels < 1.5 {
        let _ = canvas.pixel(center.x as i16, center.y as i16, average_fill);
        return;
    }

    let shape = bug.hit_shape();
    draw_decoration(canvas, state, bug, &shape, transformation, scale);

    let arc_segments = ((pixels / 6.) as usize).clamp(1, 6);
    let outline_points: Vec<V2> = shape
        .outline(arc_segments)
        .into_iter()
        .map(|p| to_screen(transformation, p))
        .collect();

    if reference {
        // thick black outline around bugs of the selected species
        for k in 1..=4 {
            let grow = 1. + 0.06 * k as Float;
            let scaled: Vec<V2> = outline_points
                .iter()
                .map(|p| center + (*p - center) * grow)
                .collect();
            polygon(canvas, &scaled, None, Some(Color::RGB(0, 0, 0)));
        }
    }

    match fill {
        BodyFill::Color(color) => polygon(
            canvas,
            &outline_points,
            Some(color_to_sdl2_rgba_color(&color)),
            None,
        ),
        BodyFill::Parts(parts) => {
            // sectors from the center, each over a run of outline points proportional to its share
            let n = outline_points.len();
            let mut start = 0.;
            for (color, share) in parts {
                let end = start + share;
                let (a, b) = (
                    (start * n as Float).round() as usize,
                    ((end * n as Float).round() as usize).min(n),
                );
                if b > a {
                    let mut sector = Vec::with_capacity(b - a + 2);
                    sector.push(center);
                    sector.extend((a..=b).map(|i| outline_points[i % n]));
                    polygon(
                        canvas,
                        &sector,
                        Some(color_to_sdl2_rgba_color(&color)),
                        None,
                    );
                }
                start = end;
            }
        }
    }
    // the outline extends inwards from the body's edge
    let width = BODY_OUTLINE_PER_SIZE * bug.area().sqrt();
    draw_thick_outline(
        canvas,
        bug,
        -width / 2.,
        width,
        transformation,
        scale,
        outline_color(average_fill),
    );
}

/// Selection marker: the bug's outline drawn just outside its body, thicker for bigger bugs (at
/// least a pixel).
pub(crate) fn draw_selection_outline<T>(
    canvas: &mut Canvas<Surface>,
    bug: &Bug<T>,
    transformation: &Matrix<Float>,
    scale: Float,
    color: Color,
) {
    let width = SELECTION_OUTLINE_PER_SIZE * bug.area().sqrt();
    // the middle of the line is half its width outside the body
    draw_thick_outline(canvas, bug, width / 2., width, transformation, scale, color);
}

/// Thickness of the selection outline per unit of the square root of the body area (the same for
/// every proportion; a founder's is ~1).
const SELECTION_OUTLINE_PER_SIZE: Float = 0.12;
/// Thickness of the body outline (half of the selection's).
const BODY_OUTLINE_PER_SIZE: Float = SELECTION_OUTLINE_PER_SIZE / 2.;

/// Draws the outline of `bug`'s body grown by `offset` (negative: shrunk) as a line `width` thick
/// (world units, at least a pixel).
fn draw_thick_outline<T>(
    canvas: &mut Canvas<Surface>,
    bug: &Bug<T>,
    offset: Float,
    width: Float,
    transformation: &Matrix<Float>,
    scale: Float,
    color: Color,
) {
    let shape = bug.hit_shape();
    let outline: Vec<V2> = shape
        .with_radius((shape.radius + offset).max(0.))
        .outline(((bug.bounding_radius() * scale / 6.) as usize).clamp(1, 8))
        .into_iter()
        .map(|p| to_screen(transformation, p))
        .collect();
    let pixels = (width * scale).max(1.);
    if pixels <= 1.5 {
        polygon(canvas, &outline, None, Some(color));
        return;
    }
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        line(canvas, a, b, pixels, color);
        if pixels > 2. {
            // round joints, so segments of a thick outline don't leave gaps
            let _ = canvas.filled_circle(a.x as i16, a.y as i16, (pixels / 2.) as i16, color);
        }
    }
}

/// A body outline color: slightly darker than a light fill, slightly lighter than a dark one.
/// Contrasting color for the outline of a body filled with `fill`: the opposite hue, dark on
/// light bodies and light on dark ones.
fn outline_color(fill: Color) -> Color {
    let (r, g, b) = (
        fill.r as Float / 255.,
        fill.g as Float / 255.,
        fill.b as Float / 255.,
    );
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let chroma = max - min;
    let hue = if chroma == 0. {
        0.
    } else if max == r {
        ((g - b) / chroma).rem_euclid(6.)
    } else if max == g {
        (b - r) / chroma + 2.
    } else {
        (r - g) / chroma + 4.
    };
    let lightness = (max + min) / 2.;
    let saturation = if chroma == 0. {
        0.
    } else {
        chroma / (1. - (2. * lightness - 1.).abs())
    };
    let luminance = 0.299 * r + 0.587 * g + 0.114 * b;
    hsl_to_rgb(
        (hue + 3.).rem_euclid(6.),
        saturation,
        if luminance > 0.5 { 0.15 } else { 0.85 },
    )
}

/// Hue in sixths of the circle, saturation and lightness in [0, 1].
fn hsl_to_rgb(hue: Float, saturation: Float, lightness: Float) -> Color {
    let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
    let x = chroma * (1. - (hue.rem_euclid(2.) - 1.).abs());
    let (r, g, b) = match hue as u8 {
        0 => (chroma, x, 0.),
        1 => (x, chroma, 0.),
        2 => (0., chroma, x),
        3 => (0., x, chroma),
        4 => (x, 0., chroma),
        _ => (chroma, 0., x),
    };
    let m = lightness - chroma / 2.;
    let channel = |c: Float| ((c + m) * 255.).round().clamp(0., 255.) as u8;
    Color::RGB(channel(r), channel(g), channel(b))
}

fn draw_decoration<T>(
    canvas: &mut Canvas<Surface>,
    state: &DecorationState,
    bug: &Bug<T>,
    shape: &RoundedPolygon,
    transformation: &Matrix<Float>,
    scale: Float,
) {
    let color = color_to_sdl2_rgba_color(bug.color());
    let dark = Color::RGB(color.r / 2, color.g / 2, color.b / 2);
    let frame = state.frame.get();
    let phase = frame as Float * 0.15 + bug.id() as Float;
    let heading = bug.heading();
    let side = V2::new(-heading.y, heading.x);
    let position: V2 = bug.position().into();
    let (l, w) = (bug.half_length(), bug.half_width());
    // decorations are sized by the body's size, whatever its proportions (a founder's is ~16)
    let size = bug.area().sqrt();
    let px = |p: V2| to_screen(transformation, p);

    match bug.decoration() {
        Decoration::None => {}
        Decoration::Hairs => {
            // short hairs evenly spaced along the outline (by length), swaying a little
            let core = shape.with_radius(0.);
            let outline = shape.outline(3);
            let n = outline.len();
            let perimeter: Float = (0..n)
                .map(|i| (outline[(i + 1) % n] - outline[i]).len())
                .sum();
            let spacing = 0.3 * size;
            let count = ((perimeter / spacing) as usize).max(4);
            let step = perimeter / count as Float;
            let mut hairs = Vec::with_capacity(count);
            let (mut walked, mut next) = (0., step / 2.);
            for i in 0..n {
                let (a, b) = (outline[i], outline[(i + 1) % n]);
                let len = (b - a).len();
                while next <= walked + len && hairs.len() < count {
                    hairs.push(a + (b - a) * ((next - walked) / len));
                    next += step;
                }
                walked += len;
            }
            for (i, p) in hairs.iter().enumerate() {
                let normal = point_separation(&core, *p, heading).normal;
                let sway = side * ((phase + i as Float).sin() * 0.25);
                let tip = *p + (normal + sway) * (0.13 * size);
                line(canvas, px(*p), px(tip), 1., dark);
            }
        }
        Decoration::Flagellum => {
            // a whip behind the body, waving
            let base = position - heading * l;
            let length = 0.9 * size;
            let segments = 12;
            let width = (0.056 * size * scale).max(1.);
            let mut previous = base;
            for i in 1..=segments {
                let t = i as Float / segments as Float;
                let wave = (phase * 2. - t * 7.).sin() * 0.13 * size * t;
                let p = base - heading * (length * t) + side * wave;
                line(canvas, px(previous), px(p), width * (1. - 0.6 * t), dark);
                previous = p;
            }
        }
        Decoration::Tentacles => {
            // long tentacles hanging from the back, simulated as ropes
            let anchors = [
                position - heading * (0.8 * l) + side * (0.5 * w),
                position - heading * l,
                position - heading * (0.8 * l) - side * (0.5 * w),
            ];
            let segment = size * TENTACLE_LENGTH / TENTACLE_SEGMENTS as Float;
            let mut all = state.tentacles.borrow_mut();
            let tentacles = all.entry(bug.id()).or_insert_with(|| Tentacles {
                ropes: anchors
                    .iter()
                    .map(|a| Rope::new(*a, -heading, segment))
                    .collect(),
                frame,
            });
            tentacles.frame = frame;
            let width = (0.045 * size * scale).max(1.);
            for (k, (rope, anchor)) in tentacles.ropes.iter_mut().zip(anchors).enumerate() {
                let sway = side * ((phase + k as Float * 2.).sin() * 0.0075 * size);
                rope.step(anchor, segment, sway);
                for (i, pair) in rope.points.windows(2).enumerate() {
                    let t = i as Float / TENTACLE_SEGMENTS as Float;
                    line(
                        canvas,
                        px(pair[0]),
                        px(pair[1]),
                        width * (1. - 0.7 * t),
                        dark,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color) -> Float {
        0.299 * c.r as Float + 0.587 * c.g as Float + 0.114 * c.b as Float
    }

    #[test]
    fn outline_contrasts_with_the_fill() {
        // opposite hue, opposite brightness
        let outline = outline_color(Color::RGB(255, 80, 80));
        assert!(
            outline.b > outline.r && outline.g > outline.r,
            "{outline:?}"
        );
        assert!(luminance(outline) < 64., "{outline:?}");
        let outline = outline_color(Color::RGB(0, 0, 160));
        assert!(
            outline.r > outline.b && outline.g > outline.b,
            "{outline:?}"
        );
        assert!(luminance(outline) > 190., "{outline:?}");
        // gray: no hue, still far in brightness
        for v in [0, 100, 128, 200, 255] {
            let fill = Color::RGB(v, v, v);
            assert!(
                (luminance(outline_color(fill)) - luminance(fill)).abs() > 80.,
                "{v}"
            );
        }
    }
}
