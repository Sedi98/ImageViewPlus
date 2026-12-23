use std::sync::Arc;

use crate::backdrop::{Backdrop, composite_to_bgra};
use crate::screen::ScreenProfile;
use iv_color::DisplayTransform;
use iv_core::PixelBuffer;
use iv_hdr::Levels;
use iv_render::{BackgroundPyramid, Gpu, Offscreen, RenderError, RenderStyle, Renderer, ToneSettings};
use iv_view::{Fit, Point, Rect, Size, Viewport};

/// One rendered frame: tightly packed BGRA8 (the byte order GPUI's image atlas takes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl Frame {
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn bgra(&self) -> &[u8] {
        &self.bgra
    }
    /// The pixels themselves, so a frame on its way to the screen is not copied.
    pub fn into_bgra(self) -> Vec<u8> {
        self.bgra
    }
}

/// A viewport together with the canvas it was laid out on.
#[derive(Clone)]
struct SavedView {
    viewport: Viewport,
    size: (f64, f64),
    scale: f64,
    inset: f64,
}

/// GPU image surface behind the canvas, with no GPUI types: owns the device, renderer and
/// viewport, renders on demand and remembers whether anything changed since the last frame.
pub struct CanvasSurface {
    gpu: Gpu,
    renderer: Renderer,
    viewport: Viewport,
    style: RenderStyle,
    backdrop: Backdrop,
    scale: f64,
    offscreen: Option<Offscreen>,
    device_size: (u32, u32),
    origin: Point,
    has_image: bool,
    dirty: bool,
    /// Logical size of the canvas.
    size: (f64, f64),
    /// Margin kept free around the fitted image, for the crop handles.
    inset: f64,
    /// The view of the picture a preview of another size stands in for.
    saved_view: Option<SavedView>,
    /// The monitor's profile, and the conversion into it when it is not sRGB.
    screen: ScreenProfile,
    display: Option<DisplayTransform>,
}

impl CanvasSurface {
    pub fn new() -> Result<Self, RenderError> {
        let gpu = Gpu::new_headless()?;
        let renderer = Renderer::new(&gpu.device, &gpu.queue, Offscreen::FORMAT)?;
        Ok(Self {
            gpu,
            renderer,
            viewport: Viewport::new(),
            // transparent clear: the backdrop is composited on the CPU afterwards
            style: RenderStyle {
                background: [0.0; 4],
                ..RenderStyle::default()
            },
            backdrop: Backdrop::default(),
            scale: 1.0,
            offscreen: None,
            device_size: (0, 0),
            origin: Point::default(),
            has_image: false,
            dirty: true,
            size: (0.0, 0.0),
            inset: 0.0,
            saved_view: None,
            screen: ScreenProfile::default(),
            display: None,
        })
    }

    pub fn has_image(&self) -> bool {
        self.has_image
    }

    /// Whether [`Self::render`] would produce a different frame than the last one.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Where the canvas sits in the window (logical units), set at paint time.
    pub fn set_origin(&mut self, x: f64, y: f64) {
        self.origin = Point::new(x, y);
    }

    /// A window position in the canvas' own coordinates.
    pub fn to_local(&self, x: f64, y: f64) -> Point {
        Point::new(x - self.origin.x, y - self.origin.y)
    }

    pub fn set_backdrop(&mut self, backdrop: Backdrop) {
        if self.backdrop != backdrop {
            self.backdrop = backdrop;
            self.dirty = true;
        }
    }

    /// The window's monitor, told at every paint.
    pub fn follow_screen(&mut self, monitor: Option<u64>) {
        if let Some(display) = self.screen.poll(monitor) {
            self.set_display_transform(display);
        }
    }

    /// The monitor's profile may have changed: read it again at the next paint.
    pub fn recheck_screen(&mut self) {
        self.screen.invalidate();
    }

    /// Convert the image's pixels into the monitor's colour space; `None` leaves them sRGB.
    /// The backdrop is left alone, as it has to match the interface around the canvas.
    pub fn set_display_transform(&mut self, display: Option<DisplayTransform>) {
        self.dirty |= display.is_some() || self.display.is_some();
        self.display = display;
    }

    pub fn set_measured_peak(&mut self, peak: Levels) {
        self.renderer.set_measured_peak(peak);
    }

    pub fn tone_mapping(&self) -> Option<ToneSettings> {
        self.renderer.tone_mapping()
    }

    /// How float images are tone mapped; `None` shows them raw. Redraws at once, no reload.
    pub fn set_tone_mapping(&mut self, settings: Option<ToneSettings>) {
        self.renderer.set_tone_mapping(settings);
        self.dirty = true;
    }

    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    /// Mutable viewport access; marks the surface dirty.
    pub fn viewport_mut(&mut self) -> &mut Viewport {
        self.dirty = true;
        &mut self.viewport
    }

    /// See [`Renderer::offer_pyramid`].
    pub fn offer_pyramid(&mut self, pyramid: BackgroundPyramid) {
        self.renderer.offer_pyramid(pyramid);
    }

    pub fn set_image(&mut self, buffer: Arc<PixelBuffer>) -> Result<(), RenderError> {
        let size = Size::new(buffer.width() as f64, buffer.height() as f64);
        self.renderer.set_shared_image(buffer)?;
        self.has_image = true;
        self.viewport.set_image_size(size);
        self.viewport.fit(Fit::Natural);
        self.saved_view = None;
        self.dirty = true;
        Ok(())
    }

    /// An edit of the shown picture: like [`Self::set_image`], but zoom and pan stay when the size
    /// does, so before and after can be compared up close.
    pub fn replace_image(&mut self, buffer: Arc<PixelBuffer>) -> Result<(), RenderError> {
        let view = self.saved_view.take().unwrap_or_else(|| self.view());
        let size = Size::new(buffer.width() as f64, buffer.height() as f64);
        self.set_image(buffer)?;
        if view.viewport.image_size() == size {
            self.viewport = view.viewport;
            // the window may have changed while the preview was up
            if (view.size, view.scale, view.inset) != (self.size, self.scale, self.inset) {
                self.viewport.set_dpi(self.scale);
                self.fit_into_canvas();
            }
        }
        Ok(())
    }

    fn view(&self) -> SavedView {
        SavedView { viewport: self.viewport.clone(), size: self.size, scale: self.scale, inset: self.inset }
    }

    /// Swap the pixels for another frame of the same size: zoom and pan stay, and no mip levels
    /// are built (see [`Renderer::set_flat_image`]).
    pub fn set_frame(&mut self, buffer: Arc<PixelBuffer>) -> Result<(), RenderError> {
        self.renderer.set_flat_image(buffer)?;
        self.dirty = true;
        Ok(())
    }

    /// A stand-in for the image, without mip levels. Of the same size it keeps zoom and pan; of
    /// another size it is fitted like a new one.
    pub fn set_preview(&mut self, buffer: Arc<PixelBuffer>) -> Result<(), RenderError> {
        let size = Size::new(buffer.width() as f64, buffer.height() as f64);
        self.renderer.set_flat_image(buffer)?;
        if self.viewport.image_size() != size {
            if self.saved_view.is_none() {
                self.saved_view = Some(self.view());
            }
            self.viewport.set_image_size(size);
            self.viewport.fit(Fit::Natural);
        }
        self.dirty = true;
        Ok(())
    }

    /// `size` scaled down to what the canvas can show of it; unchanged before the first layout.
    pub fn shrink_to_canvas(&self, (w, h): (u32, u32)) -> (u32, u32) {
        let (cw, ch) = self.device_size;
        if cw == 0 || ch == 0 {
            return (w, h);
        }
        let k = (cw as f64 / w as f64).min(ch as f64 / h as f64).min(1.0);
        let cut = |v: u32| ((v as f64 * k).round() as u32).max(1);
        (cut(w), cut(h))
    }

    pub fn clear_image(&mut self) {
        self.renderer.clear_image();
        self.saved_view = None;
        self.has_image = false;
        self.dirty = true;
    }

    /// Set the area in logical units and the display scale. No-op when nothing changed.
    pub fn resize(&mut self, width: f64, height: f64, scale: f64) {
        let device = (
            (width * scale).round().max(1.0) as u32,
            (height * scale).round().max(1.0) as u32,
        );
        if device == self.device_size && scale == self.viewport.dpi() {
            return;
        }
        self.device_size = device;
        self.scale = scale;
        self.viewport.set_dpi(scale);
        self.size = (width, height);
        self.fit_into_canvas();
        self.offscreen = None;
        self.dirty = true;
    }

    /// Keep `inset` logical units free on every side of the canvas.
    pub fn set_inset(&mut self, inset: f64) {
        if inset == self.inset {
            return;
        }
        self.inset = inset;
        if self.device_size.0 != 0 {
            self.fit_into_canvas();
            self.dirty = true;
        }
    }

    fn fit_into_canvas(&mut self) {
        let (width, height) = self.size;
        // a canvas too small for the margin gives it up
        let inset = self.inset.min(width / 4.0).min(height / 4.0);
        let area = Rect::new(inset, inset, width - 2.0 * inset, height - 2.0 * inset);
        self.viewport.set_canvas(Size::new(width, height), area);
    }

    /// Render the current state. `Ok(None)` when there is no image to draw.
    pub fn render(&mut self) -> Result<Option<Frame>, RenderError> {
        if !self.has_image || self.device_size.0 == 0 {
            return Ok(None);
        }
        let (w, h) = self.device_size;
        let off = self
            .offscreen
            .get_or_insert_with(|| Offscreen::new(&self.gpu.device, w, h));
        let mut bgra = off.render_to_rgba8(
            &self.gpu.device,
            &self.gpu.queue,
            &self.renderer,
            &self.viewport,
            &self.style,
        )?;
        let dest = self.viewport.target();
        let dest = Rect::new(
            dest.x * self.scale,
            dest.y * self.scale,
            dest.width * self.scale,
            dest.height * self.scale,
        );
        // nothing drawn yet: plain background, not the checkerboard that means "transparent"
        let dest = if self.renderer.is_waiting() { Rect::new(0.0, 0.0, 0.0, 0.0) } else { dest };
        if let Some(display) = &self.display {
            display.apply(&mut bgra);
        }
        composite_to_bgra(&mut bgra, w, dest, self.scale, &self.backdrop);
        // a frame drawn from a finer mip than ideal is redrawn once the worker has caught up
        self.dirty = self.renderer.is_degraded();
        Ok(Some(Frame {
            width: w,
            height: h,
            bgra,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::PixelFormat;

    /// `None` (printed) when the machine has no GPU adapter, like the iv-render tests.
    fn surface() -> Option<CanvasSurface> {
        match CanvasSurface::new() {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("SKIPPED: {e}");
                None
            }
        }
    }

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Arc<PixelBuffer> {
        let data = rgba
            .iter()
            .copied()
            .cycle()
            .take((w * h * 4) as usize)
            .collect();
        Arc::new(PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap())
    }

    #[test]
    fn window_positions_become_canvas_local() {
        let Some(mut s) = surface() else { return };
        s.set_origin(10.0, 40.0);
        assert_eq!(s.to_local(110.0, 50.0), Point::new(100.0, 10.0));
    }

    #[test]
    fn transparent_images_sit_on_the_checkerboard_and_the_frame_is_opaque() {
        let Some(mut s) = surface() else { return };
        s.set_backdrop(Backdrop {
            background: [0, 0, 255],
            cell: 4.0,
            ..Backdrop::default()
        });
        s.set_image(solid(8, 8, [0, 0, 0, 0])).unwrap(); // fully transparent
        s.resize(16.0, 8.0, 1.0); // image fitted/centred: 8x8 at x = 4
        let f = s.render().unwrap().unwrap();
        assert!(f.bgra().chunks(4).all(|p| p[3] == 255));
        let at = |x: usize, y: usize| f.bgra()[(y * 16 + x) * 4..][..3].to_vec();
        assert_eq!(
            at(0, 0),
            vec![255, 0, 0],
            "outside the image: background (BGR of blue)"
        );
        let (a, b) = (at(4, 0), at(8, 0));
        assert!(
            a == vec![255; 3] && b == vec![204; 3] || a == vec![204; 3] && b == vec![255; 3],
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn opaque_image_pixels_are_exact_with_the_backdrop_on() {
        let Some(mut s) = surface() else { return };
        s.set_image(solid(8, 8, [255, 0, 0, 255])).unwrap();
        s.resize(8.0, 8.0, 1.0);
        s.viewport_mut().zoom_to(1.0, None);
        let f = s.render().unwrap().unwrap();
        assert!(f.bgra().chunks(4).all(|p| p == [0, 0, 255, 255]));
    }

    fn float_image(value: f32) -> Arc<PixelBuffer> {
        let px = [value, value, value, 1.0].map(half::f16::from_f32);
        let data = px
            .iter()
            .flat_map(|h| h.to_le_bytes())
            .cycle()
            .take(8 * 8 * 8)
            .collect();
        Arc::new(PixelBuffer::new(8, 8, PixelFormat::Rgba16F, data).unwrap())
    }

    fn centre(s: &mut CanvasSurface) -> [u8; 4] {
        let f = s.render().unwrap().unwrap();
        f.bgra()[(4 * 8 + 4) * 4..][..4].try_into().unwrap()
    }

    #[test]
    fn tone_settings_change_float_output_without_reloading() {
        use iv_hdr::{Operator, ToneOptions, TransferFunction};
        let Some(mut s) = surface() else { return };
        s.set_image(float_image(4.0)).unwrap(); // 4x white in scRGB
        s.resize(8.0, 8.0, 1.0);
        s.viewport_mut().zoom_to(1.0, None);
        let tone = |mode| {
            Some(ToneSettings {
                transfer: TransferFunction::Linear,
                options: ToneOptions {
                    operator: mode,
                    ..ToneOptions::default()
                },
                content_peak_nits: 1624.0, // 8x white: the 4x pixels stay below the peak
            })
        };
        s.set_tone_mapping(tone(Operator::Off));
        let raw = centre(&mut s);
        s.set_tone_mapping(tone(Operator::Reinhard));
        assert!(s.is_dirty(), "a settings change redraws");
        let mapped = centre(&mut s);
        assert_ne!(raw, mapped);
        assert!(s.has_image());
    }

    #[test]
    fn a_new_frame_keeps_zoom_and_pan() {
        let Some(mut s) = surface() else { return };
        s.set_image(solid(100, 100, [255, 0, 0, 255])).unwrap();
        s.resize(50.0, 50.0, 1.0);
        s.viewport_mut().zoom_to(2.0, None);
        s.render().unwrap();
        let (factor, src) = (s.viewport().factor(), s.viewport().source());
        s.set_frame(solid(100, 100, [0, 255, 0, 255])).unwrap();
        assert!(s.is_dirty());
        let f = s.render().unwrap().unwrap();
        assert_eq!(&f.bgra()[..4], &[0, 255, 0, 255]);
        assert_eq!((s.viewport().factor(), s.viewport().source()), (factor, src));
    }

    #[test]
    fn a_shrunk_flat_frame_is_drawn_once() {
        let Some(mut s) = surface() else { return };
        s.set_image(solid(2048, 2048, [255, 0, 0, 255])).unwrap();
        s.resize(64.0, 64.0, 1.0);
        s.set_frame(solid(2048, 2048, [0, 0, 255, 255])).unwrap();
        s.render().unwrap();
        assert!(!s.is_dirty(), "a frame without mips is not waiting for any");
    }

    #[test]
    fn no_image_renders_nothing() {
        let Some(mut s) = surface() else { return };
        s.resize(100.0, 100.0, 1.0);
        assert_eq!(s.render().unwrap(), None);
    }

    #[test]
    fn frame_is_bgra_at_device_size() {
        let Some(mut s) = surface() else { return };
        s.set_image(solid(10, 10, [255, 0, 0, 255])).unwrap(); // red
        s.resize(20.0, 20.0, 2.0);
        let f = s.render().unwrap().unwrap();
        assert_eq!((f.width(), f.height()), (40, 40));
        assert_eq!(&f.bgra()[(20 * 40 + 20) * 4..][..4], &[0, 0, 255, 255]); // centre: B=0 G=0 R=255
    }

    #[test]
    fn the_display_profile_converts_the_image_but_not_the_backdrop() {
        let Some(mut s) = surface() else { return };
        s.set_backdrop(Backdrop { background: [200, 100, 50], ..Backdrop::default() });
        s.set_image(solid(8, 8, [255, 0, 0, 255])).unwrap();
        s.resize(16.0, 16.0, 1.0);
        s.viewport_mut().zoom_to(1.0, None);
        let pixels = |s: &mut CanvasSurface| {
            let f = s.render().unwrap().unwrap();
            let at = |x: usize, y: usize| f.bgra()[(y * 16 + x) * 4..][..3].to_vec();
            (at(8, 8), at(0, 0))
        };
        let plain = pixels(&mut s);
        let p3 = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        s.set_display_transform(DisplayTransform::from_icc(&p3).unwrap());
        assert!(s.is_dirty(), "a new profile redraws");
        let (image, backdrop) = pixels(&mut s);
        assert_ne!(image, plain.0, "the image is converted");
        assert_eq!(backdrop, plain.1, "the backdrop is not");
        s.set_display_transform(None);
        assert_eq!(pixels(&mut s), plain);
    }

    #[test]
    fn dirty_flag_follows_changes() {
        let Some(mut s) = surface() else { return };
        s.set_image(solid(4, 4, [0, 255, 0, 255])).unwrap();
        s.resize(8.0, 8.0, 1.0);
        assert!(s.is_dirty());
        s.render().unwrap();
        assert!(!s.is_dirty());
        s.resize(8.0, 8.0, 1.0); // same size: stays clean
        assert!(!s.is_dirty());
        s.resize(9.0, 8.0, 1.0);
        assert!(s.is_dirty());
        s.render().unwrap();
        s.viewport_mut();
        assert!(s.is_dirty());
    }

    #[test]
    fn clear_image_stops_rendering() {
        let Some(mut s) = surface() else { return };
        s.set_image(solid(4, 4, [0, 0, 0, 255])).unwrap();
        s.resize(8.0, 8.0, 1.0);
        s.clear_image();
        assert!(!s.has_image());
        assert_eq!(s.render().unwrap(), None);
    }
}
