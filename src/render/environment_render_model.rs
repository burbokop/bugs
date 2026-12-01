use super::{Camera, FrameBuffers, SpeciesColoring, SpeciesReference};
use crate::Tool;
use bugs_lib::{
    environment::Environment,
    math::{Point, Rect, Size},
    species::Method,
    utils::Float,
};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EnvironmentDisplayMode {
    Optic,
    Crc,
    CrcChunks,
    FoodChunks,
    BugChunks,
    FoodAndBugChunks,
    /// Bugs colored by how much their species differs from the selected bug's species.
    SpeciesIncremental,
    SpeciesClustering,
    /// Bugs (and bug chunks when zoomed out) colored by what they can eat.
    Diet,
}

impl EnvironmentDisplayMode {
    pub(crate) fn prev(self) -> Self {
        match self {
            EnvironmentDisplayMode::Optic => EnvironmentDisplayMode::Diet,
            EnvironmentDisplayMode::Crc => EnvironmentDisplayMode::Optic,
            EnvironmentDisplayMode::CrcChunks => EnvironmentDisplayMode::Crc,
            EnvironmentDisplayMode::FoodChunks => EnvironmentDisplayMode::CrcChunks,
            EnvironmentDisplayMode::BugChunks => EnvironmentDisplayMode::FoodChunks,
            EnvironmentDisplayMode::FoodAndBugChunks => EnvironmentDisplayMode::BugChunks,
            EnvironmentDisplayMode::SpeciesIncremental => EnvironmentDisplayMode::FoodAndBugChunks,
            EnvironmentDisplayMode::SpeciesClustering => EnvironmentDisplayMode::SpeciesIncremental,
            EnvironmentDisplayMode::Diet => EnvironmentDisplayMode::SpeciesClustering,
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            EnvironmentDisplayMode::Optic => EnvironmentDisplayMode::Crc,
            EnvironmentDisplayMode::Crc => EnvironmentDisplayMode::CrcChunks,
            EnvironmentDisplayMode::CrcChunks => EnvironmentDisplayMode::FoodChunks,
            EnvironmentDisplayMode::FoodChunks => EnvironmentDisplayMode::BugChunks,
            EnvironmentDisplayMode::BugChunks => EnvironmentDisplayMode::FoodAndBugChunks,
            EnvironmentDisplayMode::FoodAndBugChunks => EnvironmentDisplayMode::SpeciesIncremental,
            EnvironmentDisplayMode::SpeciesIncremental => EnvironmentDisplayMode::SpeciesClustering,
            EnvironmentDisplayMode::SpeciesClustering => EnvironmentDisplayMode::Diet,
            EnvironmentDisplayMode::Diet => EnvironmentDisplayMode::Optic,
        }
    }

    pub(crate) fn species_method(&self) -> Option<Method> {
        match self {
            EnvironmentDisplayMode::SpeciesIncremental => Some(Method::Incremental),
            EnvironmentDisplayMode::SpeciesClustering => Some(Method::Clustering),
            _ => None,
        }
    }
}

pub trait EnvironmentRenderModel<T> {
    /// is called on start, on window resize, etc. (not too frequent)
    fn init(&mut self, view_port_size: Size<u32>);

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
        chunks_display_mode: EnvironmentDisplayMode,
        species_coloring: Option<&SpeciesColoring>,
    );
}

pub struct EnvironmentRenderer<T> {
    buffers: FrameBuffers,
    /// Size the model was initialized for.
    size: (u32, u32),
    model: Box<dyn EnvironmentRenderModel<T>>,
}

impl<T> EnvironmentRenderer<T> {
    pub(crate) fn new<Model: EnvironmentRenderModel<T> + 'static>(model: Model) -> Self {
        Self {
            buffers: Default::default(),
            size: (0, 0),
            model: Box::new(model),
        }
    }

    pub(crate) fn render(
        &mut self,
        environment: &Environment<T>,
        camera: &Camera,
        selected_bug_id: &Option<usize>,
        active_tool: Tool,
        tool_action_point: Option<Point<Float>>,
        tool_action_active: bool,
        environment_display_mode: EnvironmentDisplayMode,
        species_reference: Option<&SpeciesReference>,
        mut requested_canvas_width: u32,
        mut requested_canvas_height: u32,
        quality_deterioration: u32,
    ) -> Image {
        requested_canvas_height /= quality_deterioration;
        requested_canvas_width /= quality_deterioration;

        let size = (requested_canvas_width, requested_canvas_height);
        if self.size != size {
            self.size = size;
            self.model.init(size.into());
        }
        let buffer = self.buffers.next(size.0, size.1);

        let buffer_size: Size<u32> = (buffer.width(), buffer.height()).into();
        let view_port_rect: Rect<_> = (
            0.,
            0.,
            (*buffer_size.w() * quality_deterioration) as Float,
            (*buffer_size.h() * quality_deterioration) as Float,
        )
            .into();

        let species_coloring = environment_display_mode
            .species_method()
            .map(|method| SpeciesColoring::new(environment, method, species_reference));

        self.model.render(
            buffer,
            view_port_rect,
            environment,
            camera,
            selected_bug_id,
            active_tool,
            tool_action_point,
            tool_action_active,
            environment_display_mode,
            species_coloring.as_ref(),
        );

        Image::from_rgba8(buffer.clone())
    }
}
