use slint::{Rgba8Pixel, SharedPixelBuffer};

/// Two pixel buffers that a renderer alternates between.
///
/// The image of the previous frame still shares its buffer with Slint, so drawing into it would
/// first copy the whole buffer (copy on write). The buffer of the frame before that has normally
/// been released by then, so it can be drawn into in place. If it is still shared, it is copied
/// as before, so this is never slower than a single buffer.
pub(crate) struct FrameBuffers {
    buffers: [SharedPixelBuffer<Rgba8Pixel>; 2],
    next: usize,
}

impl Default for FrameBuffers {
    fn default() -> Self {
        Self {
            buffers: [SharedPixelBuffer::new(0, 0), SharedPixelBuffer::new(0, 0)],
            next: 0,
        }
    }
}

impl FrameBuffers {
    /// Buffer to draw the next frame into, (re)allocated if the size changed.
    pub(crate) fn next(&mut self, width: u32, height: u32) -> &mut SharedPixelBuffer<Rgba8Pixel> {
        let buffer = &mut self.buffers[self.next];
        self.next = 1 - self.next;
        if buffer.width() != width || buffer.height() != height {
            *buffer = SharedPixelBuffer::new(width, height);
        }
        buffer
    }
}
