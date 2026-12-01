use bugs_lib::{brain::Brain, bug::BrainLog};
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::render::{BrainRenderModel, ViewZoom};

pub struct VulkanBrainRenderModel {}

impl Default for VulkanBrainRenderModel {
    fn default() -> Self {
        Self {}
    }
}

impl BrainRenderModel for VulkanBrainRenderModel {
    fn render(
        &self,
        buffer: &mut SharedPixelBuffer<Rgba8Pixel>,
        brain: &Brain,
        log: &BrainLog,
        selected_node: Option<(usize, usize)>,
        _view: ViewZoom,
        _hover: Option<(f32, f32)>,
    ) {
        todo!()
    }
}
