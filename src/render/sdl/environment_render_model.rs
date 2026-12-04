use crate::render::sdl::monospace_font_bytes;
use crate::{
    render::{
        diet, diet_parts, resource_rgb,
        sdl::{
            clip_segment_to_canvas, color_to_sdl2_rgba_color, draw_bug_chunks,
            draw_bug_chunks_simplified, draw_circle_outline, draw_crc_chunks_simplified,
            draw_diet_chunks_simplified, draw_filled_circle, draw_food_chunks,
            draw_food_chunks_simplified, rect_to_sdl2_rect,
        },
        Camera, EnvironmentRenderModel, SpeciesColoring,
    },
    EnvironmentDisplayMode, Tool, NUKE_RADIUS,
};
use bugs_lib::{
    environment::{Environment, BUG_CHUNK_SIZE, FOOD_CHUNK_SIZE},
    food_source::FoodSourceShape,
    math::{noneg_float, Complex, DeltaAngle, Matrix, Point, Rect, Size},
    range::Range,
    utils::Float,
};
use sdl2::{
    gfx::primitives::DrawRenderer, pixels::Color, render::TextureQuery, rwops::RWops,
    surface::Surface,
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::f64::consts::PI;

/// Line from each drained bug to its drainer with dots flowing towards the drainer.
///
/// Only links near the view are considered, and lines are clipped to the canvas before SDL
/// gets them: SDL_gfx rasterizes thick lines fully and clips pixel by pixel, and coordinates
/// far outside the canvas overflow its 16 bit integers.
fn draw_drain_links<T>(
    canvas: &mut sdl2::render::Canvas<Surface>,
    environment: &Environment<T>,
    view_port_rect_in_world_space: &Rect<Float>,
    transformation: &Matrix<Float>,
    scale: Float,
) {
    // more than the longest possible link (drain reaches within the eat range)
    const MAX_LINK_LENGTH: Float = 128.;
    const DOTS: usize = 4;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let line_color = Color::RGBA(140, 20, 40, 160);
    let dot_color = Color::RGB(210, 64, 84);
    let dot_radius = (3. * scale).clamp(1., 6.);
    let line_width = (2. * scale).clamp(1., 4.);
    let (canvas_w, canvas_h) = canvas.output_size().unwrap();
    let area = view_port_rect_in_world_space
        .clone()
        .extended((MAX_LINK_LENGTH, MAX_LINK_LENGTH).into());
    for bug in environment
        .bug_chunks_in_area(area)
        .flat_map(|(_, chunk)| chunk)
        .filter_map(|bug| bug.try_borrow().ok())
    {
        let Some(link) = bug.drain_link() else {
            continue;
        };
        let from = transformation * &link.target_position;
        let to = transformation * &bug.position();
        let (from, to) = ((*from.x(), *from.y()), (*to.x(), *to.y()));
        let Some((a, b)) = clip_segment_to_canvas(canvas, from, to, line_width) else {
            continue;
        };
        canvas
            .thick_line(
                a.0 as i16,
                a.1 as i16,
                b.0 as i16,
                b.1 as i16,
                line_width as u8,
                line_color,
            )
            .unwrap();
        for k in 0..DOTS {
            let t = (time * 1.5 + k as f64 / DOTS as f64).fract();
            let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            let on_canvas = x > -dot_radius
                && y > -dot_radius
                && x < canvas_w as Float + dot_radius
                && y < canvas_h as Float + dot_radius;
            if on_canvas {
                canvas
                    .filled_circle(x as i16, y as i16, dot_radius as i16, dot_color)
                    .unwrap();
            }
        }
    }
}

pub struct SdlEnvironmentRenderModel {
    font_bytes: Vec<u8>,
}

impl Default for SdlEnvironmentRenderModel {
    fn default() -> Self {
        Self {
            font_bytes: monospace_font_bytes(),
        }
    }
}

impl<T> EnvironmentRenderModel<T> for SdlEnvironmentRenderModel {
    fn init(&mut self, _: Size<u32>) {}

    fn render(
        &self,
        buffer: &mut SharedPixelBuffer<Rgba8Pixel>,
        view_port_rect: Rect<Float>,
        environment: &Environment<T>,
        camera: &Camera,
        selected_bug_id: &Option<usize>,
        active_tool: Tool,
        tool_action_point: Option<Point<Float>>,
        tool_action_active: bool,
        environment_display_mode: EnvironmentDisplayMode,
        species_coloring: Option<&SpeciesColoring>,
    ) {
        assert_eq!(
            buffer.as_bytes().len(),
            buffer.width() as usize * buffer.height() as usize * 4
        );
        let buffer_size: Size<u32> = (buffer.width(), buffer.height()).into();

        {
            let surface = Surface::from_data(
                buffer.make_mut_bytes(),
                *buffer_size.w(),
                *buffer_size.h(),
                *buffer_size.w() * 4,
                sdl2::pixels::PixelFormatEnum::RGBA32,
            )
            .unwrap();

            let mut canvas = surface.into_canvas().unwrap();

            let rwops = RWops::from_bytes(&self.font_bytes[..]).unwrap();

            let ttf_context = sdl2::ttf::init().map_err(|e| e.to_string()).unwrap();

            let font = ttf_context.load_font_from_rwops(rwops, 16).unwrap();

            let view_port_adjustment_matrix = Matrix::scale(
                *buffer_size.w() as Float / view_port_rect.w(),
                *buffer_size.h() as Float / view_port_rect.h(),
            );

            let transformation = &view_port_adjustment_matrix * &camera.transformation();

            let view_port_rect_in_world_space = &(!&transformation).unwrap() * &view_port_rect;

            canvas.set_draw_color(Color::RGB(211, 250, 199));
            canvas.clear();
            let scale = transformation.average_scale();

            canvas.set_draw_color(Color::RGB(0, 255, 87));
            for source in environment.food_sources() {
                let position = &transformation * &source.position();

                match source.shape() {
                    FoodSourceShape::Rect { size } => {
                        let size = &transformation * size;
                        canvas
                            .draw_rect(sdl2::rect::Rect::from_center(
                                (*position.x() as i32, *position.y() as i32),
                                *size.w() as u32,
                                *size.h() as u32,
                            ))
                            .unwrap();
                    }
                    FoodSourceShape::Circle { radius } => draw_circle_outline(
                        &mut canvas,
                        (*position.x(), *position.y()),
                        radius.unwrap() * scale,
                        Color::RGB(0, 255, 87),
                    ),
                }
            }

            if camera.transformation().average_scale() < 0.05
                && (environment_display_mode == EnvironmentDisplayMode::Optic
                    || environment_display_mode == EnvironmentDisplayMode::Crc
                    || environment_display_mode == EnvironmentDisplayMode::Diet)
            {
                // food would hide the diet pattern
                if environment_display_mode != EnvironmentDisplayMode::Diet {
                    draw_food_chunks_simplified(
                        &mut canvas,
                        environment,
                        view_port_rect_in_world_space,
                        &transformation,
                    );
                }
                if environment_display_mode == EnvironmentDisplayMode::Diet {
                    draw_diet_chunks_simplified(
                        &mut canvas,
                        environment,
                        view_port_rect_in_world_space,
                        &transformation,
                    );
                } else if environment_display_mode == EnvironmentDisplayMode::Optic {
                    draw_bug_chunks_simplified(
                        &mut canvas,
                        environment,
                        view_port_rect_in_world_space,
                        &transformation,
                    );
                } else {
                    draw_crc_chunks_simplified(
                        &mut canvas,
                        environment,
                        view_port_rect_in_world_space,
                        &transformation,
                    );
                }
            } else {
                // Only food in chunks overlapping the view, instead of all food in the world. Food
                // is chunked by its center, so the area is widened by the radius of the largest
                // food expected (radius 64 needs over 500 units of resources).
                const MAX_FOOD_RADIUS: Float = 64.;
                let visible_food_area = view_port_rect_in_world_space
                    .clone()
                    .extended((MAX_FOOD_RADIUS, MAX_FOOD_RADIUS).into());
                for food in environment
                    .food_chunks_in_area(visible_food_area)
                    .flat_map(|(_, chunk)| chunk)
                {
                    let position = &transformation * &food.position();
                    let size = &transformation
                        * &Size::from((food.radius().unwrap() * 2., food.radius().unwrap() * 2.));

                    let aabb = Rect::from_center(position, size);

                    if view_port_rect.contains(&aabb) || view_port_rect.instersects(&aabb) {
                        let (r, g, b) = resource_rgb(food.resource());
                        draw_filled_circle(
                            &mut canvas,
                            (*position.x(), *position.y()),
                            size.w().max(*size.h()) / 2.,
                            Color::RGB(r, g, b),
                        );
                    }
                }

                match environment_display_mode {
                    EnvironmentDisplayMode::FoodChunks => draw_food_chunks(
                        &mut canvas,
                        &font,
                        environment,
                        view_port_rect_in_world_space,
                        &transformation,
                    ),
                    EnvironmentDisplayMode::BugChunks => draw_bug_chunks(
                        &mut canvas,
                        &font,
                        environment,
                        view_port_rect_in_world_space,
                        &transformation,
                    ),
                    EnvironmentDisplayMode::FoodAndBugChunks => {
                        draw_food_chunks(
                            &mut canvas,
                            &font,
                            environment,
                            view_port_rect_in_world_space,
                            &transformation,
                        );
                        draw_bug_chunks(
                            &mut canvas,
                            &font,
                            environment,
                            view_port_rect_in_world_space,
                            &transformation,
                        );
                    }
                    EnvironmentDisplayMode::Crc => {}
                    EnvironmentDisplayMode::CrcChunks => {}
                    EnvironmentDisplayMode::Optic => {}
                    EnvironmentDisplayMode::SpeciesIncremental => {}
                    EnvironmentDisplayMode::SpeciesClustering => {}
                    EnvironmentDisplayMode::Diet => {}
                }

                draw_drain_links(
                    &mut canvas,
                    environment,
                    &view_port_rect_in_world_space,
                    &transformation,
                    scale,
                );

                canvas.set_draw_color(Color::RGB(255, 183, 195));
                for bug in environment.bugs() {
                    let position = &transformation * &bug.position();

                    let rotation = complexible::complex_numbers::ComplexNumber::from_polar(
                        1.,
                        complexible::complex_numbers::Angle::from_radians(bug.rotation().radians()),
                    );
                    let pos = complexible::complex_numbers::ComplexNumber::from_cartesian(
                        *position.x(),
                        *position.y(),
                    );

                    let radius = bug.eat_range().unwrap() * scale;

                    let size = 5. * scale * bug.size().unwrap();

                    let aabb = Rect::from_center(position, (radius * 2., radius * 2.).into());

                    if view_port_rect.contains(&aabb)
                        || view_port_rect.instersects(&aabb)
                        || Some(bug.id()) == *selected_bug_id
                    {
                        let p0 = complexible::complex_numbers::ComplexNumber::from_cartesian(
                            4. * size,
                            0. * size,
                        );
                        let p1 = complexible::complex_numbers::ComplexNumber::from_cartesian(
                            -1. * size,
                            -1. * size,
                        );
                        let p2 = complexible::complex_numbers::ComplexNumber::from_cartesian(
                            -1. * size,
                            1. * size,
                        );

                        let pp0 = p0.mul(&rotation).add(&pos);
                        let pp1 = p1.mul(&rotation).add(&pos);
                        let pp2 = p2.mul(&rotation).add(&pos);

                        let fill_color = match species_coloring {
                            Some(coloring) => coloring.color(&bug),
                            None => bug.color().clone(),
                        };

                        if species_coloring.is_some_and(|c| c.is_reference(&bug)) {
                            // Thick outline around bugs of the selected species.
                            for k in 1..=4 {
                                let grow = 1. + 0.12 * k as Float;
                                let center = pp0.add(&pp1).add(&pp2).mul_n(1. / 3.);
                                let scaled = |p: &complexible::complex_numbers::ComplexNumber| {
                                    p.sub(&center).mul_n(grow).add(&center)
                                };
                                let (q0, q1, q2) = (scaled(&pp0), scaled(&pp1), scaled(&pp2));
                                canvas
                                    .trigon(
                                        q0.real() as i16,
                                        q0.imag() as i16,
                                        q1.real() as i16,
                                        q1.imag() as i16,
                                        q2.real() as i16,
                                        q2.imag() as i16,
                                        Color::RGB(0, 0, 0),
                                    )
                                    .unwrap();
                            }
                        }

                        if environment_display_mode == EnvironmentDisplayMode::Diet {
                            // Slices from the tip, with the back edge split by diet shares, so
                            // each slice's area is proportional to its share.
                            let mut start = 0.;
                            for (color, share) in diet_parts(&diet(&bug)) {
                                let end = start + share;
                                let a = pp1.add(&pp2.sub(&pp1).mul_n(start));
                                let b = pp1.add(&pp2.sub(&pp1).mul_n(end));
                                canvas
                                    .filled_trigon(
                                        pp0.real() as i16,
                                        pp0.imag() as i16,
                                        a.real() as i16,
                                        a.imag() as i16,
                                        b.real() as i16,
                                        b.imag() as i16,
                                        color_to_sdl2_rgba_color(&color),
                                    )
                                    .unwrap();
                                start = end;
                            }
                        } else {
                            canvas
                                .filled_trigon(
                                    pp0.real() as i16,
                                    pp0.imag() as i16,
                                    pp1.real() as i16,
                                    pp1.imag() as i16,
                                    pp2.real() as i16,
                                    pp2.imag() as i16,
                                    color_to_sdl2_rgba_color(&fill_color),
                                )
                                .unwrap();
                        }

                        canvas
                            .trigon(
                                pp0.real() as i16,
                                pp0.imag() as i16,
                                pp1.real() as i16,
                                pp1.imag() as i16,
                                pp2.real() as i16,
                                pp2.imag() as i16,
                                Color::RGB(255, 183, 195),
                            )
                            .unwrap();

                        if &Some(bug.id()) == selected_bug_id {
                            if let Some(log) = bug.last_brain_log() {
                                {
                                    let rl = Complex::from_polar(radius, bug.rotation());
                                    canvas
                                        .line(
                                            *position.x() as i16,
                                            *position.y() as i16,
                                            *position.x() as i16 + *rl.real() as i16,
                                            *position.y() as i16 + *rl.imag() as i16,
                                            Color::RGB(255, 0, 0),
                                        )
                                        .unwrap();
                                }

                                if let Some(nearest_food) = &log.input.nearest_food {
                                    let rl = Complex::from_polar(radius, nearest_food.direction);
                                    canvas
                                        .line(
                                            *position.x() as i16,
                                            *position.y() as i16,
                                            *position.x() as i16 + *rl.real() as i16,
                                            *position.y() as i16 + *rl.imag() as i16,
                                            Color::RGB(0, 255, 0),
                                        )
                                        .unwrap();
                                }

                                {
                                    let rl = Complex::from_polar(
                                        radius,
                                        bug.rotation()
                                            + log.output.relative_desired_rotation
                                            + DeltaAngle::from_radians(
                                                if log.output.velocity > 0. { 0. } else { PI },
                                            ),
                                    );
                                    canvas
                                        .line(
                                            *position.x() as i16,
                                            *position.y() as i16,
                                            *position.x() as i16 + *rl.real() as i16,
                                            *position.y() as i16 + *rl.imag() as i16,
                                            Color::RGB(255, 183, 195),
                                        )
                                        .unwrap();
                                }
                            }

                            canvas
                                .circle(
                                    *position.x() as i16,
                                    *position.y() as i16,
                                    radius as i16,
                                    Color::RGB(255, 183, 195),
                                )
                                .unwrap();

                            let arc = Range {
                                start: bug.rotation() - bug.vision_half_arc().unwrap(),
                                end: bug.rotation() + bug.vision_half_arc().unwrap(),
                            };

                            if bug.vision_half_arc() == DeltaAngle::from_radians(noneg_float(PI)) {
                                canvas
                                    .circle(
                                        *position.x() as i16,
                                        *position.y() as i16,
                                        (bug.vision_range().unwrap() * scale) as i16,
                                        Color::RGB(255, 183, 3),
                                    )
                                    .unwrap();
                            } else {
                                canvas
                                    .arc(
                                        *position.x() as i16,
                                        *position.y() as i16,
                                        (bug.vision_range().unwrap() * scale) as i16,
                                        arc.start.degrees() as i16,
                                        arc.end.degrees() as i16,
                                        Color::RGB(255, 183, 3),
                                    )
                                    .unwrap();

                                canvas
                                    .line(
                                        *position.x() as i16,
                                        *position.y() as i16,
                                        (*position.x()
                                            + arc.start.cos() * bug.vision_range().unwrap() * scale)
                                            as i16,
                                        (*position.y()
                                            + arc.start.sin() * bug.vision_range().unwrap() * scale)
                                            as i16,
                                        Color::RGB(255, 183, 3),
                                    )
                                    .unwrap();

                                canvas
                                    .line(
                                        *position.x() as i16,
                                        *position.y() as i16,
                                        (*position.x()
                                            + arc.end.cos() * bug.vision_range().unwrap() * scale)
                                            as i16,
                                        (*position.y()
                                            + arc.end.sin() * bug.vision_range().unwrap() * scale)
                                            as i16,
                                        Color::RGB(255, 183, 3),
                                    )
                                    .unwrap();
                            }

                            if let Some(tool_action_point) = tool_action_point {
                                let yes = if bug.vision_half_arc()
                                    == DeltaAngle::from_radians(noneg_float(PI))
                                {
                                    true
                                } else {
                                    (tool_action_point.clone() - bug.position())
                                        .angle()
                                        .is_contained_in(arc)
                                };

                                let tool_action_point = &transformation * &tool_action_point;

                                canvas
                                    .circle(
                                        *tool_action_point.x() as i16,
                                        *tool_action_point.y() as i16,
                                        10,
                                        if yes {
                                            Color::RGB(255, 0, 3)
                                        } else {
                                            Color::RGB(0, 0, 255)
                                        },
                                    )
                                    .unwrap();
                            }

                            let chunks_info: Option<(
                                Box<dyn Iterator<Item = (isize, isize)>>,
                                Color,
                                Float,
                            )> = match environment_display_mode {
                                EnvironmentDisplayMode::FoodChunks => Some((
                                    Box::new(environment.food_chunks_circular_traverse_iter(
                                        bug.position(),
                                        bug.vision_range(),
                                    )),
                                    Color::RGB(255, 0, 0),
                                    FOOD_CHUNK_SIZE as Float,
                                )),
                                EnvironmentDisplayMode::BugChunks => Some((
                                    Box::new(environment.bug_chunks_circular_traverse_iter(
                                        bug.position(),
                                        bug.vision_range(),
                                    )),
                                    Color::RGB(255, 255, 0),
                                    BUG_CHUNK_SIZE as Float,
                                )),
                                _ => None,
                            };

                            if let Some((chunks_iter, chunks_color, chunk_size)) = chunks_info {
                                for (i, (x, y)) in chunks_iter.enumerate() {
                                    let rect = &transformation
                                        * &Rect::from((
                                            x as Float * chunk_size,
                                            y as Float * chunk_size,
                                            chunk_size,
                                            chunk_size,
                                        ));
                                    canvas.set_draw_color(chunks_color);
                                    canvas.draw_rect(rect_to_sdl2_rect(&rect)).unwrap();

                                    let texture_creator = canvas.texture_creator();
                                    let surface = font
                                        .render(&format!("{}", i))
                                        .blended(chunks_color)
                                        .map_err(|e| e.to_string())
                                        .unwrap();
                                    let texture = texture_creator
                                        .create_texture_from_surface(&surface)
                                        .map_err(|e| e.to_string())
                                        .unwrap();

                                    let TextureQuery { width, height, .. } = texture.query();
                                    canvas
                                        .copy(&texture, None, rect_to_sdl2_rect(&(rect / 2.)))
                                        .unwrap();
                                }
                            }
                        }
                    }
                }
            }

            if let Some(tool_action_point) = tool_action_point {
                let tool_action_point = &transformation * &tool_action_point;
                if active_tool == Tool::Nuke {
                    let center = (*tool_action_point.x(), *tool_action_point.y());
                    let radius = NUKE_RADIUS.unwrap() * scale;
                    if tool_action_active {
                        draw_filled_circle(
                            &mut canvas,
                            center,
                            radius,
                            Color::RGBA(255, 183, 3, 64),
                        )
                    } else {
                        draw_circle_outline(&mut canvas, center, radius, Color::RGB(255, 183, 3))
                    }
                } else if active_tool == Tool::Food || active_tool == Tool::SpawnBug {
                    canvas
                        .filled_circle(
                            *tool_action_point.x() as i16,
                            *tool_action_point.y() as i16,
                            5,
                            if active_tool == Tool::Food {
                                Color::RGB(183, 255, 3)
                            } else {
                                Color::RGB(183, 3, 255)
                            },
                        )
                        .unwrap()
                }
            }

            canvas.present();
        }
    }
}
