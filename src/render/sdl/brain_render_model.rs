use bugs_lib::{
    brain::{self, Brain},
    bug::BrainLog,
    utils::Float,
};
use font_loader::system_fonts;
use sdl2::{
    gfx::primitives::DrawRenderer as _,
    pixels::Color,
    rect::{Point, Rect},
    render::{Canvas, TextureQuery},
    rwops::RWops,
    surface::Surface,
    ttf::Font,
};
use simple_neural_net::PerceptronLayer;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::render::{BrainRenderModel, ViewZoom};

/// Maps layout coordinates (defined in unscaled units) into buffer pixels. Scaling the geometry
/// itself, instead of using `Canvas::set_scale` (which just enlarges pixels), keeps lines,
/// circles and text crisp at any canvas size.
#[derive(Clone, Copy)]
struct Transform {
    scale: f32,
    offset: (f32, f32),
}

impl Transform {
    /// Largest scale at which the layout rect `min..max` fits into `size`, centered.
    fn fit(min: (f32, f32), max: (f32, f32), size: (u32, u32)) -> Self {
        let content_size = (max.0 - min.0, max.1 - min.1);
        let scale = f32::min(
            size.0 as f32 / content_size.0,
            size.1 as f32 / content_size.1,
        );
        let offset = (
            (size.0 as f32 - content_size.0 * scale) / 2. - min.0 * scale,
            (size.1 as f32 - content_size.1 * scale) / 2. - min.1 * scale,
        );
        Self { scale, offset }
    }

    fn zoomed(self, view: ViewZoom) -> Self {
        let (scale, offset) = view.apply(self.scale, self.offset);
        Self { scale, offset }
    }

    fn point(&self, p: (i32, i32)) -> (i32, i32) {
        (
            (p.0 as f32 * self.scale + self.offset.0).round() as i32,
            (p.1 as f32 * self.scale + self.offset.1).round() as i32,
        )
    }

    fn length(&self, l: f32) -> f32 {
        l * self.scale
    }

    /// Canvas pixels into layout units.
    fn inverse(&self, p: (f32, f32)) -> (f32, f32) {
        (
            (p.0 - self.offset.0) / self.scale,
            (p.1 - self.offset.1) / self.scale,
        )
    }
}

/// Layout x of the columns of input labels, input nodes, output nodes and output labels.
const INPUT_LABEL_X: i32 = 20;
const INPUT_NODE_X: i32 = 20 + 40;
const OUTPUT_NODE_X: i32 = 20 + 40 + 200;
const OUTPUT_LABEL_X: i32 = 20 + 40 + 200 + 40;
/// Tooltip font size in layout units, and the minimum in pixels for small canvases.
const TOOLTIP_FONT_SIZE: f32 = 18.;
const MIN_TOOLTIP_FONT_PX: f32 = 14.;
/// Distance from a node center (layout units) within which it counts as hovered.
const HOVER_RADIUS: f32 = 16.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum HoveredNode {
    Input(usize),
    Output(usize),
}

/// Layout y of a node: layers are centered vertically within the widest one.
fn node_row(node: HoveredNode, max_width: usize) -> i32 {
    let (i, layer_len) = match node {
        HoveredNode::Input(i) => (i, brain::INPUT_SIZE),
        HoveredNode::Output(i) => (i, brain::OUTPUT_SIZE),
    };
    (40 + 40 * ((max_width - layer_len) / 2 + i)) as i32
}

/// Input or output node (or its label) at layout point `p`.
fn hovered_node(p: (f32, f32), max_width: usize) -> Option<HoveredNode> {
    let near = |x: i32| (p.0 - x as f32).abs() <= HOVER_RADIUS;
    let candidates: Vec<HoveredNode> = if near(INPUT_LABEL_X) || near(INPUT_NODE_X) {
        (0..brain::INPUT_SIZE).map(HoveredNode::Input).collect()
    } else if near(OUTPUT_NODE_X) || near(OUTPUT_LABEL_X) {
        (0..brain::OUTPUT_SIZE).map(HoveredNode::Output).collect()
    } else {
        return None;
    };
    candidates
        .into_iter()
        .find(|n| (p.1 - node_row(*n, max_width) as f32).abs() <= HOVER_RADIUS)
}

/// Box with lines of text, vertically centered on `anchor`, extending to the right of it if
/// `rightwards`, otherwise to the left. Kept inside the canvas.
fn draw_tooltip(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    anchor: (i32, i32),
    rightwards: bool,
    lines: &[String],
    padding: i32,
) {
    let text = Color::RGB(47, 72, 88);
    let sizes: Vec<(u32, u32)> = lines.iter().map(|l| font.size_of(l).unwrap()).collect();
    let line_height = sizes.iter().map(|s| s.1).max().unwrap_or(0) as i32;
    let width = sizes.iter().map(|s| s.0).max().unwrap_or(0) as i32 + padding * 2;
    let height = line_height * lines.len() as i32 + padding * 2;
    let (canvas_w, canvas_h) = canvas.output_size().unwrap();
    let x = if rightwards {
        anchor.0
    } else {
        anchor.0 - width
    };
    let x = x.min(canvas_w as i32 - width - 1).max(0);
    let y = (anchor.1 - height / 2)
        .min(canvas_h as i32 - height - 1)
        .max(0);

    canvas
        .box_(
            x as i16,
            y as i16,
            (x + width) as i16,
            (y + height) as i16,
            Color::RGBA(255, 255, 255, 235),
        )
        .unwrap();
    canvas
        .rectangle(
            x as i16,
            y as i16,
            (x + width) as i16,
            (y + height) as i16,
            text,
        )
        .unwrap();
    let texture_creator = canvas.texture_creator();
    for (i, (line, (w, h))) in lines.iter().zip(&sizes).enumerate() {
        let surface = font.render(line).blended(text).unwrap();
        let texture = texture_creator
            .create_texture_from_surface(&surface)
            .unwrap();
        canvas
            .copy(
                &texture,
                None,
                Rect::new(x + padding, y + padding + line_height * i as i32, *w, *h),
            )
            .unwrap();
    }
}

fn draw_node(
    canvas: &mut Canvas<Surface>,
    point: (i32, i32),
    radius: f32,
    filled: bool,
    color: Color,
) {
    let radius = radius.round().max(1.) as i16;
    if filled {
        canvas
            .filled_circle(point.0 as i16, point.1 as i16, radius, color)
            .unwrap();
    }
    // Anti-aliased outline smooths the edge of the filled circle too
    canvas
        .aa_circle(point.0 as i16, point.1 as i16, radius, color)
        .unwrap();
}

fn draw_layer_activations<const SIZE: usize>(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    layer: [Float; SIZE],
    max_width: usize,
    selected_node: Option<(usize, usize)>,
    layer_index: isize,
    x: i32,
    transform: Transform,
) {
    for (i, a) in layer.iter().enumerate() {
        let off = (max_width - layer.len()) / 2;
        let point = transform.point((x, (40 + 40 * (off + i)) as i32));

        let selected = selected_node
            .map(|s| s.0 as isize == layer_index && s.1 == i)
            .unwrap_or(true);

        let node_color = Color::RGB(165, 136, 171);
        let text_color = Color::RGB(47, 72, 88);
        let node_radius = transform.length(16.);

        draw_node(canvas, point, node_radius, selected, node_color);

        let texture_creator = canvas.texture_creator();
        let surface = font
            .render(&format!("{:.2}", a))
            .blended(text_color)
            .map_err(|e| e.to_string())
            .unwrap();
        let texture = texture_creator
            .create_texture_from_surface(&surface)
            .map_err(|e| e.to_string())
            .unwrap();

        let TextureQuery { width, height, .. } = texture.query();
        canvas
            .copy(&texture, None, Rect::from_center(point, width, height))
            .unwrap();
    }
}

fn draw_layer_text<const SIZE: usize>(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    layer: [&str; SIZE],
    max_width: usize,
    selected_node: Option<(usize, usize)>,
    layer_index: isize,
    x: i32,
    transform: Transform,
) {
    for (i, a) in layer.iter().enumerate() {
        let off = (max_width - layer.len()) / 2;
        let point = transform.point((x, (40 + 40 * (off + i)) as i32));

        let selected = selected_node
            .map(|s| s.0 as isize == layer_index && s.1 == i)
            .unwrap_or(true);

        let node_color = if selected {
            Color::RGB(255, 183, 3)
        } else {
            Color::RGB(0, 0, 0)
        };
        let text_color = Color::RGB(47, 72, 88);
        let node_radius = transform.length(12.);

        draw_node(canvas, point, node_radius, selected, node_color);

        let texture_creator = canvas.texture_creator();
        let surface = font
            .render(a)
            .blended(text_color)
            .map_err(|e| e.to_string())
            .unwrap();
        let texture = texture_creator
            .create_texture_from_surface(&surface)
            .map_err(|e| e.to_string())
            .unwrap();

        let TextureQuery { width, height, .. } = texture.query();
        canvas
            .copy(&texture, None, Rect::from_center(point, width, height))
            .unwrap();
    }
}

fn draw_connections<const INPUT_SIZE: usize, const OUTPUT_SIZE: usize>(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    layer: &PerceptronLayer<Float, INPUT_SIZE, OUTPUT_SIZE>,
    max_width: usize,
    selected_node: Option<(usize, usize)>,
    layer_index: usize,
    x0: i32,
    x1: i32,
    transform: Transform,
) {
    let max_weight = layer
        .perceptrons()
        .iter()
        .map(|p| p.weights().iter())
        .flatten()
        .cloned()
        .reduce(|a, b| a.abs().max(b.abs()))
        .unwrap()
        .abs();

    let connection_color = Color::RGB(165, 136, 171);
    let negative_connection_color = Color::RGB(227, 10, 125);
    let text_color = Color::RGB(47, 72, 88);
    let bias_text_color = Color::RGB(249, 248, 113);

    for j in 0..OUTPUT_SIZE {
        let selected = selected_node
            .map(|s| s.0 == layer_index && s.1 == j)
            .unwrap_or(true);

        if !selected {
            continue;
        }

        for i in 0..INPUT_SIZE {
            let w = layer.perceptrons()[j].weights()[i];

            let off_i = (max_width - INPUT_SIZE) / 2;
            let off_j = (max_width - OUTPUT_SIZE) / 2;
            let point0 = transform.point((x0, (40 + 40 * (off_i + i)) as i32));
            let point1 = transform.point((x1, (40 + 40 * (off_j + j)) as i32));

            canvas
                .aa_line(
                    point0.0 as i16,
                    point0.1 as i16,
                    point1.0 as i16,
                    point1.1 as i16,
                    if w >= 0. {
                        Color::RGBA(
                            connection_color.r,
                            connection_color.g,
                            connection_color.b,
                            (w.abs() / max_weight * 255.) as u8,
                        )
                    } else {
                        Color::RGBA(
                            negative_connection_color.r,
                            negative_connection_color.g,
                            negative_connection_color.b,
                            (w.abs() / max_weight * 255.) as u8,
                        )
                    },
                )
                .unwrap();

            if selected_node.is_some() {
                let center = (Point::from(point0) + Point::from(point1)) / 2;

                let texture_creator = canvas.texture_creator();
                let surface = font
                    .render(&format!("{:.2}", w))
                    .blended(text_color)
                    .map_err(|e| e.to_string())
                    .unwrap();
                let texture = texture_creator
                    .create_texture_from_surface(&surface)
                    .map_err(|e| e.to_string())
                    .unwrap();

                let TextureQuery { width, height, .. } = texture.query();
                canvas
                    .copy(&texture, None, Rect::from_center(center, width, height))
                    .unwrap();
            }
        }

        if selected_node.is_some() {
            let off_i = (max_width - INPUT_SIZE) / 2;
            let off_j = (max_width - OUTPUT_SIZE) / 2;
            let point0 = transform.point((x0, (40 + 40 * (off_i + INPUT_SIZE)) as i32));
            let point1 = transform.point((x1, (40 + 40 * (off_j + j)) as i32));
            let center = (Point::from(point0) + Point::from(point1)) / 2;

            let texture_creator = canvas.texture_creator();
            let surface = font
                .render(&format!("{:.2}", layer.perceptrons()[j].bias()))
                .blended(bias_text_color)
                .map_err(|e| e.to_string())
                .unwrap();
            let texture = texture_creator
                .create_texture_from_surface(&surface)
                .map_err(|e| e.to_string())
                .unwrap();

            let TextureQuery { width, height, .. } = texture.query();
            canvas
                .copy(&texture, None, Rect::from_center(center, width, height))
                .unwrap();
        }
    }
}

pub struct SdlBrainRenderModel {}

impl Default for SdlBrainRenderModel {
    fn default() -> Self {
        Self {}
    }
}

impl BrainRenderModel for SdlBrainRenderModel {
    fn render(
        &self,
        buffer: &mut SharedPixelBuffer<Rgba8Pixel>,
        brain: &Brain,
        log: &BrainLog,
        selected_node: Option<(usize, usize)>,
        view: ViewZoom,
        hover: Option<(f32, f32)>,
    ) {
        let mut property = system_fonts::FontPropertyBuilder::new().monospace().build();
        let sysfonts = system_fonts::query_specific(&mut property);
        let font_bytes = system_fonts::get(
            &system_fonts::FontPropertyBuilder::new()
                .family(sysfonts.first().unwrap())
                .build(),
        )
        .unwrap();
        let rwops = RWops::from_bytes(&font_bytes.0[..]).unwrap();

        let ttf_context = sdl2::ttf::init().map_err(|e| e.to_string()).unwrap();

        let buffer_size = (buffer.width(), buffer.height());

        let (a0, a1, a2) = log.activations;
        let max_width = a0.len().max(a1.len()).max(a2.len());

        // Bounding box of the layout in unscaled units: node columns span x = 20..300 with
        // node radius up to 16 (text columns at the edges use radius 12), node rows are at
        // y = 40 + 40 * i for i in 0..max_width.
        const PADDING: f32 = 8.;
        let unzoomed = Transform::fit(
            (20. - 12. - PADDING, 40. - 16. - PADDING),
            (300. + 12. + PADDING, 40. * max_width as f32 + 16. + PADDING),
            buffer_size,
        );
        let transform = unzoomed.zoomed(view);

        // Rasterize the font at the final size instead of stretching 12pt glyphs
        let font_size = transform.length(12.).round().max(1.) as u16;
        let font = ttf_context.load_font_from_rwops(rwops, font_size).unwrap();
        // tooltips keep their size regardless of zoom
        let tooltip_font = ttf_context
            .load_font_from_rwops(
                RWops::from_bytes(&font_bytes.0[..]).unwrap(),
                unzoomed
                    .length(TOOLTIP_FONT_SIZE)
                    .max(MIN_TOOLTIP_FONT_PX)
                    .round() as u16,
            )
            .unwrap();
        assert_eq!(
            buffer.as_bytes().len(),
            buffer.width() as usize * buffer.height() as usize * 4
        );

        {
            let surface = Surface::from_data(
                buffer.make_mut_bytes(),
                buffer_size.0,
                buffer_size.1,
                buffer_size.0 * 4,
                sdl2::pixels::PixelFormatEnum::RGBA32,
            )
            .unwrap();

            let mut canvas = surface.into_canvas().unwrap();

            canvas.set_draw_color(Color::RGB(255, 183, 195));
            canvas.clear();

            draw_connections::<{ brain::INPUT_SIZE }, { brain::HIDDEN_SIZE }>(
                &mut canvas,
                &font,
                &brain.layers().0,
                max_width,
                selected_node,
                0,
                20 + 40,
                20 + 40 + 100,
                transform,
            );

            draw_connections::<{ brain::HIDDEN_SIZE }, { brain::OUTPUT_SIZE }>(
                &mut canvas,
                &font,
                &brain.layers().1,
                max_width,
                selected_node,
                1,
                20 + 40 + 100,
                20 + 40 + 200,
                transform,
            );

            draw_layer_activations(
                &mut canvas,
                &font,
                a0,
                max_width,
                selected_node,
                -1,
                20 + 40,
                transform,
            );

            draw_layer_activations(
                &mut canvas,
                &font,
                a1,
                max_width,
                selected_node,
                0,
                20 + 40 + 100,
                transform,
            );

            draw_layer_activations(
                &mut canvas,
                &font,
                a2,
                max_width,
                selected_node,
                1,
                20 + 40 + 200,
                transform,
            );

            draw_layer_text(
                &mut canvas,
                &font,
                brain::input::LABELS,
                max_width,
                selected_node,
                -1,
                20,
                transform,
            );

            draw_layer_text(
                &mut canvas,
                &font,
                brain::output::LABELS,
                max_width,
                selected_node,
                1,
                20 + 40 + 200 + 40,
                transform,
            );

            if let Some(node) = hover.and_then(|p| hovered_node(transform.inverse(p), max_width)) {
                // next to the activation node (not the label), so the node stays visible
                let (name, activation, column) = match node {
                    HoveredNode::Input(i) => (brain::input::NAMES[i], a0[i], INPUT_NODE_X),
                    HoveredNode::Output(i) => (brain::output::NAMES[i], a2[i], OUTPUT_NODE_X),
                };
                let row = node_row(node, max_width);
                let center = transform.point((column, row));
                // clear of the node (radius up to 16) with a small margin
                let gap = transform.length(22.) as i32;
                let anchor = match node {
                    // to the right of inputs and to the left of outputs, so it stays in view
                    HoveredNode::Input(_) => (center.0 + gap, center.1),
                    HoveredNode::Output(_) => (center.0 - gap, center.1),
                };
                draw_tooltip(
                    &mut canvas,
                    &tooltip_font,
                    anchor,
                    matches!(node, HoveredNode::Input(_)),
                    &[name.to_string(), format!("activation {:.3}", activation)],
                    unzoomed.length(6.) as i32,
                );
            }

            canvas.present();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hovered_node_finds_inputs_outputs_and_labels() {
        let w = brain::INPUT_SIZE;
        let at = |x: i32, n: HoveredNode| (x as f32 + 3., node_row(n, w) as f32 - 5.);
        for i in [0, 7, brain::INPUT_SIZE - 1] {
            let n = HoveredNode::Input(i);
            assert_eq!(hovered_node(at(INPUT_NODE_X, n), w), Some(n));
            assert_eq!(hovered_node(at(INPUT_LABEL_X, n), w), Some(n));
        }
        for i in [0, brain::OUTPUT_SIZE - 1] {
            let n = HoveredNode::Output(i);
            assert_eq!(hovered_node(at(OUTPUT_NODE_X, n), w), Some(n));
            assert_eq!(hovered_node(at(OUTPUT_LABEL_X, n), w), Some(n));
        }
        // hidden layer and gaps between rows
        assert_eq!(hovered_node((160., 40.), w), None);
        assert_eq!(hovered_node((INPUT_NODE_X as f32, 60.), w), None);
        // outputs are centered: no output at the first input row
        assert_eq!(hovered_node((OUTPUT_NODE_X as f32, 40.), w), None);
    }
}
