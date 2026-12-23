use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Bounds, Corners, IntoElement, RenderImage, Styled as _, Window, canvas};
use image::{Frame as ImageFrame, RgbaImage};

use crate::canvas_surface::CanvasSurface;

/// Shared handle to the surface; the view mutates it, the canvas element paints it.
pub type SharedSurface = Rc<RefCell<CanvasSurface>>;

/// Element that paints the surface's frame into its bounds. The frame is rebuilt only when the
/// surface is dirty; otherwise the last uploaded image is painted again.
pub fn viewer_canvas(
    surface: SharedSurface,
    cache: Rc<RefCell<Option<Arc<RenderImage>>>>,
    inset: f64,
) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |_, bounds: Bounds<gpui_kit::Pixels>, window: &mut Window, cx: &mut App| {
            let scale = window.scale_factor() as f64;
            let mut surface = surface.borrow_mut();
            surface.set_origin(f64::from(bounds.origin.x), f64::from(bounds.origin.y));
            let placed = |s: &CanvasSurface| (s.viewport().factor(), s.viewport().target());
            let before = placed(&surface);
            let monitor = window.display(cx).map(|d| u64::from(d.id()));
            surface.follow_screen(monitor);
            surface.set_inset(inset);
            surface.resize(
                f64::from(bounds.size.width),
                f64::from(bounds.size.height),
                scale,
            );
            // fitting follows the canvas size, which is known only now: show the new zoom, and move
            // what was drawn over the picture (the crop frame) with it
            if placed(&surface) != before {
                window.request_animation_frame();
            }
            if surface.is_dirty() {
                // A failed render shows the empty background; the next change retries.
                let frame = surface.render().unwrap_or_default();
                let mut cache = cache.borrow_mut();
                if let Some(old) = cache.take() {
                    let _ = window.drop_image(old);
                }
                if surface.is_dirty() {
                    window.request_animation_frame();
                }
                *cache = frame.and_then(|f| {
                    let buf = RgbaImage::from_raw(f.width(), f.height(), f.into_bgra())?;
                    Some(Arc::new(RenderImage::new([ImageFrame::new(buf)])))
                });
            }
            if let Some(image) = cache.borrow().clone() {
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            }
        },
    )
    .size_full()
}
