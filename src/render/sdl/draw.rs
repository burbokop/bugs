use bugs_lib::{
    chunk::RawChunkIndex,
    color::Color,
    environment::{Environment, BUG_CHUNK_SIZE, FOOD_CHUNK_SIZE},
    math::{map_into_range, Matrix, Point, Rect},
    utils::Float,
};
use sdl2::{
    render::{Canvas, TextureQuery},
    surface::Surface,
    ttf::Font,
};

use super::{color_to_sdl2_rgba_color, point_to_sdl2_point, rect_to_sdl2_rect};
use crate::render::{allocate_cells, diet, diet_parts};

/// Outline of a circle with `center` and `radius` in canvas pixels, which may be far outside
/// the canvas and larger than SDL's 16 bit coordinates.
///
/// SDL_gfx walks every point of a circle and clips pixel by pixel, so a huge circle (e.g. a food
/// source of the "circle" preset) costs a lot even when almost nothing of it is visible. So:
/// - nothing is drawn if the outline can't touch the canvas (the canvas is entirely inside the
///   circle, or the circle entirely outside the canvas),
/// - small circles with coordinates within 16 bit range are drawn by SDL as before,
/// - others are drawn as short segments clipped to the canvas.
pub(crate) fn draw_circle_outline(
    canvas: &mut Canvas<Surface>,
    center: (Float, Float),
    radius: Float,
    color: sdl2::pixels::Color,
) {
    use sdl2::gfx::primitives::DrawRenderer as _;
    if !(radius > 0.) {
        return;
    }
    let (w, h) = canvas.output_size().unwrap();
    let (w, h) = (w as Float, h as Float);
    let corners = [(0., 0.), (w, 0.), (0., h), (w, h)];
    let distance =
        |(x, y): (Float, Float)| ((x - center.0).powi(2) + (y - center.1).powi(2)).sqrt();
    let farthest = corners.into_iter().map(distance).fold(0., Float::max);
    let nearest = distance((center.0.clamp(0., w), center.1.clamp(0., h)));
    if farthest < radius || nearest > radius {
        return;
    }

    const SDL_SAFE: Float = 8192.;
    if radius < 2048. && center.0.abs() < SDL_SAFE && center.1.abs() < SDL_SAFE {
        canvas
            .circle(center.0 as i16, center.1 as i16, radius as i16, color)
            .unwrap();
        return;
    }

    // Segments short enough that the outline deviates from the true circle by under a pixel
    // (sagitta r * (1 - cos(pi / n)) < 0.5), capped for very large circles.
    let segments = ((bugs_lib::utils::float_consts::PI / (1. - 0.5 / radius).acos()).ceil()
        as usize)
        .clamp(64, 8192);
    let point = |k: usize| {
        let a = k as Float / segments as Float * bugs_lib::utils::float_consts::TAU;
        (center.0 + radius * a.cos(), center.1 + radius * a.sin())
    };
    let mut previous = point(0);
    for k in 1..=segments {
        let next = point(k);
        if let Some((a, b)) = clip_segment(previous, next, (w, h)) {
            canvas
                .line(a.0 as i16, a.1 as i16, b.0 as i16, b.1 as i16, color)
                .unwrap();
        }
        previous = next;
    }
}

/// Filled circle with `center` and `radius` in canvas pixels, which may be far outside the
/// canvas and larger than SDL's 16 bit coordinates.
///
/// SDL_gfx computes circle spans in 16 bit integers: with a large radius (e.g. food when zoomed
/// far in) they overflow and the circle disappears or garbage spans fill the screen. So small
/// circles are drawn by SDL as before, large ones as horizontal spans computed in floating point
/// and clipped to the canvas (at most one per row).
pub(crate) fn draw_filled_circle(
    canvas: &mut Canvas<Surface>,
    center: (Float, Float),
    radius: Float,
    color: sdl2::pixels::Color,
) {
    use sdl2::gfx::primitives::DrawRenderer as _;
    if !(radius > 0.) {
        return;
    }
    let (w, h) = canvas.output_size().unwrap();
    let (w, h) = (w as Float, h as Float);
    let nearest = ((center.0.clamp(0., w) - center.0).powi(2)
        + (center.1.clamp(0., h) - center.1).powi(2))
    .sqrt();
    if nearest > radius {
        return;
    }

    const SDL_SAFE: Float = 8192.;
    if radius < 512. && center.0.abs() < SDL_SAFE && center.1.abs() < SDL_SAFE {
        canvas
            .filled_circle(center.0 as i16, center.1 as i16, radius as i16, color)
            .unwrap();
        return;
    }

    let first_row = (center.1 - radius).floor().max(0.) as i32;
    let last_row = (center.1 + radius).ceil().min(h - 1.) as i32;
    for y in first_row..=last_row {
        let dy = y as Float + 0.5 - center.1;
        if dy.abs() > radius {
            continue;
        }
        let dx = (radius * radius - dy * dy).sqrt();
        let x0 = (center.0 - dx).round().max(0.);
        let x1 = (center.0 + dx).round().min(w - 1.);
        if x0 <= x1 {
            canvas.hline(x0 as i16, x1 as i16, y as i16, color).unwrap();
        }
    }
}

/// Part of the segment `a`..`b` inside the canvas enlarged by `margin` on every side, if any.
pub(crate) fn clip_segment_to_canvas(
    canvas: &Canvas<Surface>,
    a: (Float, Float),
    b: (Float, Float),
    margin: Float,
) -> Option<((Float, Float), (Float, Float))> {
    let (w, h) = canvas.output_size().unwrap();
    let shift = |p: (Float, Float), by: Float| (p.0 + by, p.1 + by);
    clip_segment(
        shift(a, margin),
        shift(b, margin),
        (w as Float + 2. * margin, h as Float + 2. * margin),
    )
    .map(|(a, b)| (shift(a, -margin), shift(b, -margin)))
}

/// Part of the segment `a`..`b` inside `0..size` (Liang-Barsky), if any.
fn clip_segment(
    a: (Float, Float),
    b: (Float, Float),
    size: (Float, Float),
) -> Option<((Float, Float), (Float, Float))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1): (Float, Float) = (0., 1.);
    for (p, q) in [
        (-dx, a.0),
        (dx, size.0 - a.0),
        (-dy, a.1),
        (dy, size.1 - a.1),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0. {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((
        (a.0 + t0 * dx, a.1 + t0 * dy),
        (a.0 + t1 * dx, a.1 + t1 * dy),
    ))
}

fn draw_centered_text(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    text: &str,
    center: Point<Float>,
    color: Color,
) {
    if text.len() > 0 {
        let texture_creator = canvas.texture_creator();
        let surface = font
            .render(text)
            .blended(color_to_sdl2_rgba_color(&color))
            .map_err(|e| e.to_string())
            .unwrap();
        let texture = texture_creator
            .create_texture_from_surface(&surface)
            .map_err(|e| e.to_string())
            .unwrap();

        let TextureQuery { width, height, .. } = texture.query();
        canvas
            .copy(
                &texture,
                None,
                sdl2::rect::Rect::from_center(point_to_sdl2_point(&center), width, height),
            )
            .unwrap();
    }
}

fn draw_chunk(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    rect: &Rect<Float>,
    ocupants_count: usize,
    color: Color,
) {
    let sdl_color = color_to_sdl2_rgba_color(&color);
    let size_of_x = font.size_of_char('X').unwrap();
    if size_of_x.0 as Float > *rect.w() || size_of_x.1 as Float > *rect.h() {
        let max_ocupants_count = 8;
        canvas.set_blend_mode(sdl2::render::BlendMode::Blend);
        canvas.set_draw_color(if ocupants_count >= max_ocupants_count {
            sdl_color
        } else {
            sdl2::pixels::Color::RGBA(
                sdl_color.r,
                sdl_color.g,
                sdl_color.b,
                map_into_range(
                    ocupants_count as Float,
                    0. ..max_ocupants_count as Float,
                    (sdl_color.a as Float / 16.)..sdl_color.a as Float,
                ) as u8,
            )
        });

        canvas
            .fill_rect(rect_to_sdl2_rect(&rect.clone().extended((1., 1.).into())))
            .unwrap();
    } else {
        canvas.set_blend_mode(sdl2::render::BlendMode::Blend);
        canvas.set_draw_color(if ocupants_count > 0 {
            sdl_color
        } else {
            sdl2::pixels::Color::RGBA(sdl_color.r, sdl_color.g, sdl_color.b, sdl_color.a / 4)
        });
        canvas
            .draw_rect(rect_to_sdl2_rect(&rect.clone().extended((1., 1.).into())))
            .unwrap();
        if ocupants_count > 0 {
            draw_centered_text(
                canvas,
                &font,
                &format!("{}", ocupants_count),
                rect.center(),
                color,
            );
        }
    }
}

fn draw_chunk_simplified(
    canvas: &mut Canvas<Surface>,
    rect: &Rect<Float>,
    ocupants_count: usize,
    color: Color,
) {
    let sdl_color = color_to_sdl2_rgba_color(&color);
    if ocupants_count > 0 {
        let max_ocupants_count = 8;
        canvas.set_blend_mode(sdl2::render::BlendMode::None);
        canvas.set_draw_color(if ocupants_count >= max_ocupants_count {
            sdl_color
        } else {
            sdl2::pixels::Color::RGBA(
                sdl_color.r,
                sdl_color.g,
                sdl_color.b,
                map_into_range(
                    ocupants_count as Float,
                    0. ..max_ocupants_count as Float,
                    (sdl_color.a as Float / 16.)..sdl_color.a as Float,
                ) as u8,
            )
        });

        canvas
            .fill_rect(rect_to_sdl2_rect(&rect.clone().extended((1., 1.).into())))
            .unwrap();
    }
}

pub(crate) fn draw_food_chunks<T>(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    environment: &Environment<T>,
    view_port_rect_in_world_space: Rect<Float>,
    transformation: &Matrix<Float>,
) {
    for (index, ocupants) in environment.food_chunks_in_area(view_port_rect_in_world_space) {
        let index: RawChunkIndex = index.into();
        let rect = transformation
            * &Rect::from((
                index.x() as Float * FOOD_CHUNK_SIZE as Float,
                index.y() as Float * FOOD_CHUNK_SIZE as Float,
                FOOD_CHUNK_SIZE as Float,
                FOOD_CHUNK_SIZE as Float,
            ));
        draw_chunk(
            canvas,
            font,
            &rect,
            ocupants.len(),
            Color {
                a: 1.,
                r: 1.,
                g: 0.4296875,
                b: 0.6328125,
            },
        )
    }
}

pub(crate) fn draw_bug_chunks<T>(
    canvas: &mut Canvas<Surface>,
    font: &Font,
    environment: &Environment<T>,
    view_port_rect_in_world_space: Rect<Float>,
    transformation: &Matrix<Float>,
) {
    for (index, ocupants) in environment.bug_chunks_in_area(view_port_rect_in_world_space) {
        let index: RawChunkIndex = index.into();
        let rect = transformation
            * &Rect::from((
                index.x() as Float * BUG_CHUNK_SIZE as Float,
                index.y() as Float * BUG_CHUNK_SIZE as Float,
                BUG_CHUNK_SIZE as Float,
                BUG_CHUNK_SIZE as Float,
            ));
        draw_chunk(
            canvas,
            font,
            &rect,
            ocupants.len(),
            Color {
                a: 1.,
                r: 0.,
                g: 0.,
                b: 1.,
            },
        )
    }
}

pub(crate) fn draw_food_chunks_simplified<T>(
    canvas: &mut Canvas<Surface>,
    environment: &Environment<T>,
    view_port_rect_in_world_space: Rect<Float>,
    transformation: &Matrix<Float>,
) {
    for (index, ocupants) in environment.food_chunks_in_area(view_port_rect_in_world_space) {
        let index: RawChunkIndex = index.into();
        let rect = transformation
            * &Rect::from((
                index.x() as Float * FOOD_CHUNK_SIZE as Float,
                index.y() as Float * FOOD_CHUNK_SIZE as Float,
                FOOD_CHUNK_SIZE as Float,
                FOOD_CHUNK_SIZE as Float,
            ));
        draw_chunk_simplified(
            canvas,
            &rect,
            ocupants.len(),
            Color {
                a: 1.,
                r: 1.,
                g: 0.4296875,
                b: 0.6328125,
            },
        )
    }
}

pub(crate) fn draw_bug_chunks_simplified<T>(
    canvas: &mut Canvas<Surface>,
    environment: &Environment<T>,
    view_port_rect_in_world_space: Rect<Float>,
    transformation: &Matrix<Float>,
) {
    for (index, ocupants) in environment.bug_chunks_in_area(view_port_rect_in_world_space) {
        let index: RawChunkIndex = index.into();
        let rect = transformation
            * &Rect::from((
                index.x() as Float * BUG_CHUNK_SIZE as Float,
                index.y() as Float * BUG_CHUNK_SIZE as Float,
                BUG_CHUNK_SIZE as Float,
                BUG_CHUNK_SIZE as Float,
            ));
        draw_chunk_simplified(
            canvas,
            &rect,
            ocupants.len(),
            Color {
                a: 1.,
                r: 0.,
                g: 0.,
                b: 1.,
            },
        )
    }
}

/// Ordered dither (Bayer) matrices, row-major: the rank in which cells are filled.
const BAYER_2X2: [usize; 4] = [0, 2, 3, 1];
const BAYER_4X4: [usize; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/// Bug chunks colored by the average diet of their bugs (see [`diet_parts`]).
pub(crate) fn draw_diet_chunks_simplified<T>(
    canvas: &mut Canvas<Surface>,
    environment: &Environment<T>,
    view_port_rect_in_world_space: Rect<Float>,
    transformation: &Matrix<Float>,
) {
    for (index, ocupants) in environment.bug_chunks_in_area(view_port_rect_in_world_space) {
        if ocupants.is_empty() {
            continue;
        }
        let index: RawChunkIndex = index.into();
        let rect = transformation
            * &Rect::from((
                index.x() as Float * BUG_CHUNK_SIZE as Float,
                index.y() as Float * BUG_CHUNK_SIZE as Float,
                BUG_CHUNK_SIZE as Float,
                BUG_CHUNK_SIZE as Float,
            ));
        // Summed diets give the average after normalization. Resources get cells in proportion
        // to their share, placed in ordered dither order, so each color is spread over the chunk
        // (two equal shares form a chess pattern).
        let mut sum = bugs_lib::resources::ResourceMap::default();
        for bug in ocupants {
            sum.add_map(&diet(&bug.borrow()));
        }
        let parts = diet_parts(&sum);
        let shares: Vec<Float> = parts.iter().map(|(_, s)| *s).collect();
        // finer grid when the chunk is big enough on screen
        let (grid, dither): (usize, &[usize]) = if *rect.w() >= 16. {
            (4, &BAYER_4X4)
        } else {
            (2, &BAYER_2X2)
        };
        let cell_parts = allocate_cells(&shares, grid * grid);
        let cell = (*rect.w() / grid as Float, *rect.h() / grid as Float);
        for (position, rank) in dither.iter().enumerate() {
            let (cx, cy) = (position % grid, position / grid);
            let cell_rect = Rect::from((
                *rect.x() + cell.0 * cx as Float,
                *rect.y() + cell.1 * cy as Float,
                cell.0,
                cell.1,
            ));
            draw_chunk_simplified(
                canvas,
                &cell_rect,
                ocupants.len(),
                parts[cell_parts[*rank]].0.clone(),
            );
        }
    }
}

pub(crate) fn draw_crc_chunks_simplified<T>(
    canvas: &mut Canvas<Surface>,
    environment: &Environment<T>,
    view_port_rect_in_world_space: Rect<Float>,
    transformation: &Matrix<Float>,
) {
    let x0 = environment.bug_chunks().filter_map(|(_, ocupants)| {
        if ocupants.len() > 0 {
            Some(
                ocupants.iter().map(|x| x.borrow().crc()).sum::<Float>()
                    / (ocupants.len() as Float),
            )
        } else {
            None
        }
    });

    let x1 = environment.bug_chunks().filter_map(|(_, ocupants)| {
        if ocupants.len() > 0 {
            Some(
                ocupants.iter().map(|x| x.borrow().crc()).sum::<Float>()
                    / (ocupants.len() as Float),
            )
        } else {
            None
        }
    });

    if let (Some(min), Some(max)) = (
        x0.min_by(|a, b| a.partial_cmp(b).unwrap()),
        x1.max_by(|a, b| a.partial_cmp(b).unwrap()),
    ) {
        for (index, ocupants) in environment.bug_chunks_in_area(view_port_rect_in_world_space) {
            let index: RawChunkIndex = index.into();
            let rect = transformation
                * &Rect::from((
                    index.x() as Float * BUG_CHUNK_SIZE as Float,
                    index.y() as Float * BUG_CHUNK_SIZE as Float,
                    BUG_CHUNK_SIZE as Float,
                    BUG_CHUNK_SIZE as Float,
                ));

            if ocupants.len() > 0 {
                let average_crc = ocupants.iter().map(|x| x.borrow().crc()).sum::<Float>()
                    / (ocupants.len() as Float);
                let coef = map_into_range(average_crc, min..max, 0. ..1.);

                let color = Color::from_hsv(1., coef * (2. / 3.), 1., 1.);

                canvas.set_blend_mode(sdl2::render::BlendMode::None);
                canvas.set_draw_color(color_to_sdl2_rgba_color(&color));

                canvas
                    .fill_rect(rect_to_sdl2_rect(&rect.clone().extended((1., 1.).into())))
                    .unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clip_segment;

    #[test]
    fn clip_segment_cases() {
        let size = (100., 50.);
        // fully inside: unchanged
        assert_eq!(
            clip_segment((10., 10.), (20., 30.), size),
            Some(((10., 10.), (20., 30.)))
        );
        // crossing the left and right edges
        let ((ax, ay), (bx, by)) = clip_segment((-50., 25.), (150., 25.), size).unwrap();
        assert_eq!((ax, ay, bx, by), (0., 25., 100., 25.));
        // entirely outside
        assert_eq!(clip_segment((-50., -10.), (150., -10.), size), None);
        assert_eq!(clip_segment((200., 0.), (300., 50.), size), None);
    }
}
