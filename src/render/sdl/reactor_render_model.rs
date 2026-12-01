//! Bio reactor view: the recipe graph of the selected bug with animated resource flows.

use std::{collections::HashMap, time::Instant};

use bugs_lib::{
    bug::{physiology::PELLET_MIN, Bug},
    resources::{Resource, RECIPES, RECIPE_COUNT},
};
use font_loader::system_fonts;
use sdl2::{
    gfx::primitives::DrawRenderer as _,
    pixels::Color,
    rect::Rect,
    render::{Canvas, TextureQuery},
    rwops::RWops,
    surface::Surface,
    ttf::Font,
};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::render::{composition_rgb, resource_rgb, ViewZoom};

/// Layout is defined in these unscaled units and fitted into the canvas.
const LAYOUT_W: f32 = 690.;
const LAYOUT_H: f32 = 420.;
const NODE_RADIUS: f32 = 24.;
const HUB_HALF: f32 = 9.;
const DOTS_PER_SEGMENT: usize = 3;
/// Tooltip font size in layout units, and the minimum in pixels for small canvases.
const TOOLTIP_FONT_SIZE: f32 = 16.;
const MIN_TOOLTIP_FONT_PX: f32 = 14.;
/// Longest frame time the animation advances by, so dots don't jump after a pause.
const MAX_FRAME_TIME: f32 = 0.1;

/// Identifies a flow segment by its layout end points (stable between frames).
type SegmentKey = [i32; 4];

fn segment_key(from: (f32, f32), to: (f32, f32)) -> SegmentKey {
    [from.0, from.1, to.0, to.1].map(|x| (x * 10.).round() as i32)
}

const BACKGROUND: Color = Color::RGB(250, 246, 238);
/// Protein invested into embryo growth, darker than protein provisions to tell them apart.
const EMBRYO_GROWTH_COLOR: Color = Color::RGB(130, 30, 48);
const TEXT: Color = Color::RGB(47, 72, 88);
const IDLE: Color = Color::RGB(200, 200, 200);

fn resource_position(r: Resource) -> (f32, f32) {
    match r {
        Resource::Hydrocarbon => (120., 210.),
        Resource::Sugar => (250., 210.),
        Resource::Atp => (390., 80.),
        Resource::Acetate => (390., 340.),
        Resource::Protein => (510., 210.),
        Resource::Ammonia => (510., 350.),
    }
}

/// Position of a recipe hub, indexed by recipe id.
const HUB_POSITIONS: [(f32, f32); RECIPE_COUNT] = [
    (185., 210.), // digestion
    (320., 210.), // fermentation
    (430., 210.), // acetate oxidation
    (450., 130.), // protein synthesis
    (450., 285.), // catabolism
    (575., 290.), // ammonia assimilation
];

const SHORT_RECIPE_NAMES: [&str; RECIPE_COUNT] = ["Dg", "Fe", "Ox", "PS", "Ca", "AA"];

const FOOD_POSITION: (f32, f32) = (35., 210.);
const WASTE_POSITION: (f32, f32) = (250., 370.);
const WORK_POSITION: (f32, f32) = (250., 40.);
const GROWTH_POSITION: (f32, f32) = (620., 140.);
const EMBRYO_POSITION: (f32, f32) = (620., 230.);

#[derive(Clone, Copy)]
struct Transform {
    scale: f32,
    offset: (f32, f32),
}

impl Transform {
    fn fit(size: (u32, u32)) -> Self {
        let scale = f32::min(size.0 as f32 / LAYOUT_W, size.1 as f32 / LAYOUT_H);
        Self {
            scale,
            offset: (
                (size.0 as f32 - LAYOUT_W * scale) / 2.,
                (size.1 as f32 - LAYOUT_H * scale) / 2.,
            ),
        }
    }

    fn point(&self, p: (f32, f32)) -> (i16, i16) {
        (
            (p.0 * self.scale + self.offset.0).round() as i16,
            (p.1 * self.scale + self.offset.1).round() as i16,
        )
    }

    fn length(&self, l: f32) -> i16 {
        (l * self.scale).round().max(1.) as i16
    }

    fn zoomed(self, view: ViewZoom) -> Self {
        let (scale, offset) = view.apply(self.scale, self.offset);
        Self { scale, offset }
    }

    /// Canvas pixels into layout units.
    fn inverse(&self, p: (f32, f32)) -> (f32, f32) {
        (
            (p.0 - self.offset.0) / self.scale,
            (p.1 - self.offset.1) / self.scale,
        )
    }
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn rgb(c: (u8, u8, u8)) -> Color {
    Color::RGB(c.0, c.1, c.2)
}

fn lerp(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// Point on the border of a node of `radius` around `center`, towards `to`.
fn border(center: (f32, f32), to: (f32, f32), radius: f32) -> (f32, f32) {
    let d = (to.0 - center.0, to.1 - center.1);
    let len = (d.0 * d.0 + d.1 * d.1).sqrt();
    if len < 1e-3 {
        return center;
    }
    (center.0 + d.0 / len * radius, center.1 + d.1 / len * radius)
}

struct Painter<'a, 's, 'f, 'r> {
    canvas: &'a mut Canvas<Surface<'s>>,
    font: &'a Font<'f, 'r>,
    /// Font of tooltips, which keep their size regardless of zoom.
    tooltip_font: &'a Font<'f, 'r>,
    transform: Transform,
    /// Scale of the layout without zoom, for elements which don't zoom.
    unzoomed_scale: f32,
    /// Seconds since the previous frame, drives the animation.
    dt: f32,
    /// Animation phase (0..1) of each segment. Integrated over frames, so changes of a segment's
    /// speed change how fast its dots move, not where they are.
    phases: &'a mut HashMap<SegmentKey, f32>,
    /// Flow (per second) at which dots move at full speed. Scales with the bug size.
    reference_flow: f32,
}

impl Painter<'_, '_, '_, '_> {
    fn text(&mut self, text: &str, center: (f32, f32), color: Color) {
        if text.is_empty() {
            return;
        }
        let texture_creator = self.canvas.texture_creator();
        let surface = self.font.render(text).blended(color).unwrap();
        let texture = texture_creator
            .create_texture_from_surface(&surface)
            .unwrap();
        let TextureQuery { width, height, .. } = texture.query();
        let (x, y) = self.transform.point(center);
        self.canvas
            .copy(
                &texture,
                None,
                Rect::from_center((x as i32, y as i32), width, height),
            )
            .unwrap();
    }

    /// A segment with dots moving from `from` to `to` with speed depending on `flow`.
    fn flow(&mut self, from: (f32, f32), to: (f32, f32), flow: f32, color: Color, active: bool) {
        let (a, b) = (self.transform.point(from), self.transform.point(to));
        let line_color = if active { color } else { IDLE };
        self.canvas
            .thick_line(
                a.0,
                a.1,
                b.0,
                b.1,
                self.transform.length(2.) as u8,
                line_color,
            )
            .unwrap();
        if flow <= 1e-7 {
            return;
        }
        // cycles per second
        let speed = 0.25 + 1.25 * (flow / self.reference_flow).min(1.);
        let phase = self.phases.entry(segment_key(from, to)).or_insert(0.);
        *phase = (*phase + speed * self.dt).fract();
        let phase = *phase;
        let dot_radius = self.transform.length(3.5);
        for k in 0..DOTS_PER_SEGMENT {
            let t = (phase + k as f32 / DOTS_PER_SEGMENT as f32).fract();
            let p = self.transform.point(lerp(from, to, t));
            self.canvas
                .filled_circle(p.0, p.1, dot_radius, color)
                .unwrap();
            self.canvas
                .aa_circle(p.0, p.1, dot_radius, Color::RGB(255, 255, 255))
                .unwrap();
        }
    }

    /// A circle partially filled according to `fill` (0..=1).
    fn node(&mut self, center: (f32, f32), radius: f32, fill: f32, color: Color, label: &str) {
        let (x, y) = self.transform.point(center);
        let r = self.transform.length(radius);
        self.canvas
            .filled_circle(x, y, r, Color::RGB(255, 255, 255))
            .unwrap();
        if fill > 0. {
            // radius proportional to the fill, at least a visible dot
            let inner = (radius * fill.min(1.)).max(2.);
            self.canvas
                .filled_circle(x, y, self.transform.length(inner), color)
                .unwrap();
        }
        for i in 0..2 {
            self.canvas.aa_circle(x, y, r - i, color).unwrap();
        }
        self.text(label, (center.0, center.1 + radius + 10.), TEXT);
    }

    /// Hollow black circle inside a node of `radius`, at the same scale as the node's fill.
    fn threshold_ring(&mut self, center: (f32, f32), radius: f32, fraction: f32) {
        let (x, y) = self.transform.point(center);
        let r = self.transform.length((radius * fraction.min(1.)).max(2.));
        for i in 0..self.transform.length(1.5) {
            self.canvas
                .aa_circle(x, y, (r - i).max(1), Color::RGB(0, 0, 0))
                .unwrap();
        }
    }

    /// A circle split into slices proportional to `parts`, with a ring showing `progress` (0..=1).
    fn pie_node(
        &mut self,
        center: (f32, f32),
        radius: f32,
        parts: &[(f32, Color)],
        progress: f32,
        label: &str,
    ) {
        let (x, y) = self.transform.point(center);
        let r = self.transform.length(radius);
        self.canvas
            .filled_circle(x, y, r, Color::RGB(255, 255, 255))
            .unwrap();
        let total: f32 = parts.iter().map(|(a, _)| a).sum();
        if total > 0. {
            // Angles in degrees, clockwise from 12 o'clock. Boundaries are rounded cumulatively,
            // so slices never leave gaps.
            let mut cumulative = 0.;
            for (amount, color) in parts {
                let start = -90 + (cumulative / total * 360.).round() as i16;
                cumulative += amount;
                let end = -90 + (cumulative / total * 360.).round() as i16;
                if end > start {
                    self.canvas
                        .filled_pie(x, y, r - 1, start, end, *color)
                        .unwrap();
                }
            }
        }
        self.canvas.aa_circle(x, y, r, TEXT).unwrap();

        // progress ring
        let ring = self.transform.length(3.);
        let end = -90 + (progress.clamp(0., 1.) * 360.).round() as i16;
        for k in 1..=ring {
            self.canvas.circle(x, y, r + k, IDLE).unwrap();
            if end > -90 {
                self.canvas
                    .arc(x, y, r + k, -90, end, EMBRYO_GROWTH_COLOR)
                    .unwrap();
            }
        }
        self.text(label, (center.0, center.1 + radius + 12.), TEXT);
    }

    /// A box with lines of text to the left of the node at `node` with `node_radius`
    /// (so the node and its label stay visible), kept inside the canvas.
    /// Doesn't zoom: it stays readable and doesn't cover the zoomed in node.
    fn tooltip(&mut self, node: (f32, f32), node_radius: f32, lines: &[(String, Option<Color>)]) {
        let unzoomed = |l: f32| (l * self.unzoomed_scale).round().max(1.) as i32;
        let padding = unzoomed(6.);
        let sizes: Vec<(u32, u32)> = lines
            .iter()
            .map(|(text, _)| self.tooltip_font.size_of(text).unwrap())
            .collect();
        let line_height = sizes.iter().map(|s| s.1).max().unwrap_or(0) as i32;
        // color squares follow the text size
        let swatch = line_height * 3 / 5;
        let text_width = sizes.iter().map(|s| s.0).max().unwrap_or(0) as i32;
        let width = text_width + swatch + padding * 3;
        let height = line_height * lines.len() as i32 + padding * 2;

        let (canvas_w, canvas_h) = self.canvas.output_size().unwrap();
        let (nx, ny) = self.transform.point(node);
        let r = self.transform.length(node_radius) as i32;
        let x = (nx as i32 - r - unzoomed(10.) - width)
            .min(canvas_w as i32 - width - 1)
            .max(0);
        let y = (ny as i32 - r).min(canvas_h as i32 - height - 1).max(0);

        self.canvas
            .box_(
                x as i16,
                y as i16,
                (x + width) as i16,
                (y + height) as i16,
                Color::RGBA(255, 255, 255, 235),
            )
            .unwrap();
        self.canvas
            .rectangle(
                x as i16,
                y as i16,
                (x + width) as i16,
                (y + height) as i16,
                TEXT,
            )
            .unwrap();

        let texture_creator = self.canvas.texture_creator();
        for (i, ((text, color), (w, h))) in lines.iter().zip(&sizes).enumerate() {
            let line_y = y + padding + line_height * i as i32;
            if let Some(color) = color {
                let sy = line_y + (line_height - swatch) / 2;
                self.canvas
                    .box_(
                        (x + padding) as i16,
                        sy as i16,
                        (x + padding + swatch) as i16,
                        (sy + swatch) as i16,
                        *color,
                    )
                    .unwrap();
            }
            if text.is_empty() {
                continue;
            }
            let surface = self.tooltip_font.render(text).blended(TEXT).unwrap();
            let texture = texture_creator
                .create_texture_from_surface(&surface)
                .unwrap();
            self.canvas
                .copy(
                    &texture,
                    None,
                    Rect::new(x + padding * 2 + swatch, line_y, *w, *h),
                )
                .unwrap();
        }
    }

    fn hub(&mut self, center: (f32, f32), label: &str, active: bool) {
        let (x, y) = self.transform.point(center);
        let h = self.transform.length(HUB_HALF);
        let color = if active { Color::RGB(90, 90, 90) } else { IDLE };
        self.canvas
            .box_(x - h, y - h, x + h, y + h, Color::RGB(255, 255, 255))
            .unwrap();
        self.canvas
            .rectangle(x - h, y - h, x + h, y + h, color)
            .unwrap();
        self.text(label, center, color);
    }
}

pub(crate) struct SdlReactorRenderer {
    buffer: SharedPixelBuffer<Rgba8Pixel>,
    font_bytes: Vec<u8>,
    last_frame: Instant,
    phases: HashMap<SegmentKey, f32>,
}

impl Default for SdlReactorRenderer {
    fn default() -> Self {
        let mut property = system_fonts::FontPropertyBuilder::new().monospace().build();
        let sysfonts = system_fonts::query_specific(&mut property);
        let font_bytes = system_fonts::get(
            &system_fonts::FontPropertyBuilder::new()
                .family(sysfonts.first().unwrap())
                .build(),
        )
        .unwrap()
        .0;
        Self {
            buffer: SharedPixelBuffer::new(0, 0),
            font_bytes,
            last_frame: Instant::now(),
            phases: Default::default(),
        }
    }
}

impl SdlReactorRenderer {
    /// `hover` is the mouse position in canvas pixels, if the mouse is over the canvas.
    pub(crate) fn render<T>(
        &mut self,
        bug: &Bug<T>,
        width: u32,
        height: u32,
        hover: Option<(f32, f32)>,
        view: ViewZoom,
    ) -> Image {
        if self.buffer.width() != width || self.buffer.height() != height {
            self.buffer = SharedPixelBuffer::new(width, height);
        }
        let size = (self.buffer.width(), self.buffer.height());
        let unzoomed = Transform::fit(size);
        let transform = unzoomed.zoomed(view);
        let ttf_context = sdl2::ttf::init().unwrap();
        let load_font = |px: f32| {
            let rwops = RWops::from_bytes(&self.font_bytes[..]).unwrap();
            ttf_context
                .load_font_from_rwops(rwops, px.round().max(1.) as u16)
                .unwrap()
        };
        let font = load_font(11. * transform.scale);
        let tooltip_font = load_font((TOOLTIP_FONT_SIZE * unzoomed.scale).max(MIN_TOOLTIP_FONT_PX));

        let surface = Surface::from_data(
            self.buffer.make_mut_bytes(),
            size.0,
            size.1,
            size.0 * 4,
            sdl2::pixels::PixelFormatEnum::RGBA32,
        )
        .unwrap();
        let mut canvas = surface.into_canvas().unwrap();
        canvas.set_draw_color(BACKGROUND);
        canvas.clear();

        let log = bug.last_reactor_log();
        let capacity = bug.capacity().unwrap() as f32;
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(MAX_FRAME_TIME);
        self.last_frame = now;
        let mut painter = Painter {
            canvas: &mut canvas,
            font: &font,
            tooltip_font: &tooltip_font,
            transform,
            unzoomed_scale: unzoomed.scale,
            dt,
            phases: &mut self.phases,
            reference_flow: (bug.size().unwrap() as f32 * 0.1).max(1e-4),
        };

        // recipes
        for (i, recipe) in RECIPES.iter().enumerate() {
            let hub = HUB_POSITIONS[i];
            let units = log.recipe_units[i] as f32;
            let active = bug.enzyme_level(i).unwrap() > 0.;
            for (r, amount) in recipe.inputs {
                let from = border(resource_position(*r), hub, NODE_RADIUS);
                let to = border(hub, from, HUB_HALF);
                painter.flow(
                    from,
                    to,
                    units * *amount as f32,
                    rgb(resource_rgb(*r)),
                    active,
                );
            }
            for (r, amount) in recipe.outputs {
                let to = border(resource_position(*r), hub, NODE_RADIUS);
                let from = border(hub, to, HUB_HALF);
                painter.flow(
                    from,
                    to,
                    units * *amount as f32,
                    rgb(resource_rgb(*r)),
                    active,
                );
            }
        }

        // intake, waste and work
        for r in Resource::ALL {
            let p = resource_position(r);
            let color = rgb(resource_rgb(r));
            // Only active intake is drawn: lines from food to far resources would clutter the view
            if bug.consumes(r) && log.intake[r].unwrap() > 0. {
                let from = border(FOOD_POSITION, p, 16.);
                let to = border(p, FOOD_POSITION, NODE_RADIUS);
                painter.flow(from, to, log.intake[r].unwrap() as f32, color, true);
            }
            if bug.waste_threshold(r).unwrap() < 1. {
                let from = border(p, WASTE_POSITION, NODE_RADIUS);
                let to = border(WASTE_POSITION, p, 16.);
                painter.flow(from, to, log.expelled[r].unwrap() as f32, color, true);
            }
        }
        {
            let atp = resource_position(Resource::Atp);
            let from = border(atp, WORK_POSITION, NODE_RADIUS);
            let to = border(WORK_POSITION, atp, 16.);
            painter.flow(
                from,
                to,
                log.atp_spent as f32,
                rgb(resource_rgb(Resource::Atp)),
                true,
            );
        }

        // growth and embryo
        let protein = resource_position(Resource::Protein);
        let protein_color = rgb(resource_rgb(Resource::Protein));
        {
            let from = border(protein, GROWTH_POSITION, NODE_RADIUS);
            let to = border(GROWTH_POSITION, protein, NODE_RADIUS);
            painter.flow(from, to, log.growth as f32, protein_color, true);
            let protein_side = border(protein, EMBRYO_POSITION, NODE_RADIUS);
            let embryo_side = border(EMBRYO_POSITION, protein, NODE_RADIUS);
            if log.embryo_reabsorbed > 0. {
                // reabsorbing: dots flow back from the embryo
                painter.flow(
                    embryo_side,
                    protein_side,
                    log.embryo_reabsorbed as f32,
                    EMBRYO_GROWTH_COLOR,
                    true,
                );
            } else {
                painter.flow(
                    protein_side,
                    embryo_side,
                    log.embryo as f32,
                    protein_color,
                    true,
                );
            }
        }

        // nodes on top of edges
        for (i, _) in RECIPES.iter().enumerate() {
            painter.hub(
                HUB_POSITIONS[i],
                SHORT_RECIPE_NAMES[i],
                bug.enzyme_level(i).unwrap() > 0.,
            );
        }
        for (r, amount) in bug.resources().iter() {
            let amount = amount.unwrap() as f32;
            let fill = if capacity > 0. { amount / capacity } else { 0. };
            let threshold = bug.expel_threshold(r).map(|t| t.unwrap() as f32);
            painter.node(
                resource_position(r),
                NODE_RADIUS,
                fill,
                rgb(resource_rgb(r)),
                &match threshold {
                    Some(threshold) => format!("{} {:.2} / {:.2}", r.name(), amount, threshold),
                    None => format!("{} {:.2}", r.name(), amount),
                },
            );
            // where the fill starts being expelled as waste
            if let Some(threshold) = threshold {
                painter.threshold_ring(
                    resource_position(r),
                    NODE_RADIUS,
                    if capacity > 0. {
                        threshold / capacity
                    } else {
                        0.
                    },
                );
            }
        }
        painter.node(FOOD_POSITION, 16., 0., TEXT, "food");
        {
            // fills up towards the amount at which a pellet is dropped
            let pending = bug.pending_expelled();
            let drop_amount = PELLET_MIN.unwrap() as f32;
            painter.node(
                WASTE_POSITION,
                16.,
                pending.total().unwrap() as f32 / drop_amount,
                composition_rgb(pending).map(rgb).unwrap_or(TEXT),
                &format!("waste {:.2}/{:.2}", pending.total().unwrap(), drop_amount),
            );
        }
        painter.node(
            WORK_POSITION,
            16.,
            0.,
            TEXT,
            &format!("work {:.3}/s", log.atp_spent),
        );
        let growth = bug.body().growth.unwrap() as f32;
        let max_growth = bug.max_growth().unwrap() as f32;
        painter.node(
            GROWTH_POSITION,
            NODE_RADIUS,
            if max_growth > 0. {
                growth / max_growth
            } else {
                0.
            },
            protein_color,
            &format!("growth {:.1}/{:.1}", growth, max_growth),
        );
        match bug.embryo() {
            Some(embryo) => {
                let target = embryo.growth_target().unwrap() as f32;
                let growth = embryo.body().growth.unwrap() as f32;
                let mut parts = vec![(growth, EMBRYO_GROWTH_COLOR)];
                parts.extend(
                    embryo
                        .body()
                        .resources
                        .iter()
                        .map(|(r, a)| (a.unwrap() as f32, rgb(resource_rgb(r)))),
                );
                painter.pie_node(
                    EMBRYO_POSITION,
                    NODE_RADIUS,
                    &parts,
                    if target > 0. { growth / target } else { 0. },
                    &format!("embryo x{}", embryo.twins()),
                );
            }
            None => painter.node(EMBRYO_POSITION, NODE_RADIUS, 0., IDLE, "no embryo"),
        }

        painter.text(
            &format!(
                "capacity {:.1}/{:.1}   heat {:.4}/s   upkeep {:.4}/s{}",
                bug.resources().total().unwrap(),
                capacity,
                log.heat,
                log.upkeep,
                if log.starvation > 0. {
                    format!("   starving {:.4}/s", log.starvation)
                } else {
                    String::new()
                }
            ),
            (LAYOUT_W / 2., 12.),
            TEXT,
        );

        // tooltips go on top of everything
        let hovered = hover.map(|p| transform.inverse(p));
        if let Some(embryo) = bug.embryo() {
            if hovered.is_some_and(|p| distance(p, EMBRYO_POSITION) <= NODE_RADIUS + 4.) {
                let twins = embryo.twins() as f64;
                let body = embryo.body();
                let mut lines = vec![
                    (
                        format!(
                            "growth {:.3} / {:.3}",
                            body.growth.unwrap(),
                            embryo.growth_target().unwrap()
                        ),
                        Some(EMBRYO_GROWTH_COLOR),
                    ),
                    (
                        format!(
                            "provisions {:.3} / {:.3}",
                            body.resources.total().unwrap(),
                            body.capacity().unwrap()
                        ),
                        None,
                    ),
                ];
                lines.extend(body.resources.iter().filter(|(_, a)| a.unwrap() > 0.).map(
                    |(r, a)| {
                        (
                            format!("  {} {:.3}", r.name(), a.unwrap()),
                            Some(rgb(resource_rgb(r))),
                        )
                    },
                ));
                lines.push((
                    format!(
                        "twins {}, each: growth {:.3}, provisions {:.3}",
                        embryo.twins(),
                        body.growth.unwrap() / twins,
                        body.resources.total().unwrap() / twins
                    ),
                    None,
                ));
                painter.tooltip(EMBRYO_POSITION, NODE_RADIUS, &lines);
            }
        }

        canvas.present();
        drop(canvas);

        Image::from_rgba8(self.buffer.clone())
    }
}

#[cfg(test)]
mod snapshot {
    use super::*;
    use bugs_lib::{env_presets, time_point::StaticTimePoint};
    use std::time::Duration;

    /// Renders the bio reactor view of a bug from a simulated world into a BMP file, with the
    /// mouse hovering the embryo, to check the view without the UI:
    /// `SNAPSHOT=reactor.bmp cargo test --release --bin bugs render_reactor_snapshot -- --ignored`
    #[test]
    #[ignore]
    fn render_reactor_snapshot() {
        let out = std::env::var("SNAPSHOT").unwrap();
        let mut env =
            env_presets::less_food_further_from_center(StaticTimePoint::default(), [7; 32]);
        env.add_bug((10., 10.).into());
        for _ in 0..(30 * 60 * 6) {
            env.proceed(Duration::from_millis(1000 / 30));
        }
        // the bug carrying the most developed embryo, with the mouse over the embryo
        let embryo_total =
            |b: &Bug<StaticTimePoint>| b.embryo().map(|e| e.body().total().unwrap()).unwrap_or(0.);
        let bug = env
            .bugs()
            .max_by(|a, b| embryo_total(a).total_cmp(&embryo_total(b)))
            .unwrap();
        // optional zoom steps around the embryo, e.g. `SNAPSHOT_ZOOM=4`
        let mut view = ViewZoom::default();
        if let Ok(steps) = std::env::var("SNAPSHOT_ZOOM") {
            view.zoom_at(EMBRYO_POSITION, steps.parse().unwrap());
        }
        let mut renderer = SdlReactorRenderer::default();
        let _ = renderer.render(&bug, 690, 420, Some(EMBRYO_POSITION), view);
        let mut bytes = renderer.buffer.as_bytes().to_vec();
        let s = Surface::from_data(
            &mut bytes,
            690,
            420,
            690 * 4,
            sdl2::pixels::PixelFormatEnum::RGBA32,
        )
        .unwrap();
        s.save_bmp(out).unwrap();
    }
}
