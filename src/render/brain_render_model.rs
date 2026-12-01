use bugs_lib::{brain::Brain, bug::BrainLog};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::render::{FrameBuffers, ViewZoom};

pub trait BrainRenderModel {
    fn render(
        &self,
        buffer: &mut SharedPixelBuffer<Rgba8Pixel>,
        brain: &Brain,
        log: &BrainLog,
        selected_node: Option<(usize, usize)>,
        view: ViewZoom,
        hover: Option<(f32, f32)>,
    );
}

pub struct BrainRenderer {
    buffers: FrameBuffers,
    model: Box<dyn BrainRenderModel>,
}

impl BrainRenderer {
    pub(crate) fn new<Model: BrainRenderModel + 'static>(model: Model) -> Self {
        Self {
            buffers: Default::default(),
            model: Box::new(model),
        }
    }

    pub(crate) fn render(
        &mut self,
        brain: &Brain,
        log: &BrainLog,
        selected_node: Option<(usize, usize)>,
        view: ViewZoom,
        hover: Option<(f32, f32)>,
        requested_canvas_width: u32,
        requested_canvas_height: u32,
    ) -> Image {
        let buffer = self
            .buffers
            .next(requested_canvas_width, requested_canvas_height);
        self.model
            .render(buffer, brain, log, selected_node, view, hover);

        Image::from_rgba8(buffer.clone())
    }
}
