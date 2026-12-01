/// Zoom and pan of a view rendered into a canvas, applied on top of the transform that fits
/// the view's layout into the canvas. All coordinates are canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ViewZoom {
    zoom: f32,
    pan: (f32, f32),
}

impl Default for ViewZoom {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: (0., 0.),
        }
    }
}

impl ViewZoom {
    const MIN_ZOOM: f32 = 0.5;
    const MAX_ZOOM: f32 = 10.;
    /// Zoom factor per scroll step.
    const STEP: f32 = 1.2;

    /// Zooms in (positive `steps`) or out keeping the point under `cursor` in place.
    pub(crate) fn zoom_at(&mut self, cursor: (f32, f32), steps: f32) {
        let new_zoom = (self.zoom * Self::STEP.powf(steps)).clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        let k = new_zoom / self.zoom;
        self.pan = (
            (self.pan.0 - cursor.0) * k + cursor.0,
            (self.pan.1 - cursor.1) * k + cursor.1,
        );
        self.zoom = new_zoom;
    }

    pub(crate) fn pan_by(&mut self, delta: (f32, f32)) {
        self.pan = (self.pan.0 + delta.0, self.pan.1 + delta.1);
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Composes with a fit transform `layout * scale + offset`.
    /// Returns the resulting `(scale, offset)`.
    pub(crate) fn apply(&self, scale: f32, offset: (f32, f32)) -> (f32, (f32, f32)) {
        (
            scale * self.zoom,
            (
                offset.0 * self.zoom + self.pan.0,
                offset.1 * self.zoom + self.pan.1,
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_point_under_cursor() {
        let mut view = ViewZoom::default();
        view.pan_by((7., -3.));
        let (scale, offset) = view.apply(2., (10., 20.));
        let layout_point = (30., 40.);
        let screen = |s: f32, o: (f32, f32)| (layout_point.0 * s + o.0, layout_point.1 * s + o.1);
        let cursor = screen(scale, offset);

        view.zoom_at(cursor, 3.);
        let (scale, offset) = view.apply(2., (10., 20.));
        let after = screen(scale, offset);
        assert!((after.0 - cursor.0).abs() < 1e-3 && (after.1 - cursor.1).abs() < 1e-3);
        assert!(scale > 2. * 1.7);
    }

    #[test]
    fn zoom_is_clamped_and_reset() {
        let mut view = ViewZoom::default();
        view.zoom_at((0., 0.), 100.);
        assert_eq!(view.apply(1., (0., 0.)).0, ViewZoom::MAX_ZOOM);
        view.reset();
        assert_eq!(view, ViewZoom::default());
    }
}
