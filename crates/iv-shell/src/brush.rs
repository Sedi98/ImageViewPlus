//! The mouse as a brush on the picture, for Repair and Markup: the stroke gathered while the button
//! is down and painted over the picture. What it does once let go is the open tool's business.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    BorderStyle, Bounds, ContentMask, Context, Hsla, IntoElement, LineCap, LineJoin, PathBuilder, PathStyle, Pixels,
    StrokeOptions, Styled as _, Window, canvas, point, px, quad, size,
};

use iv_view::Point;

use crate::edit_panel::EditTab;
use crate::viewer_shell::ViewerShell;

/// A new point is kept once the pointer is this far: in radii of the brush, and no less than in
/// pixels of the screen.
const SPACING: (f64, f64) = (0.1, 1.5);

#[derive(Clone)]
pub(crate) struct Stroke {
    /// In image coordinates.
    pub(crate) points: Vec<Point>,
    pub(crate) radius: f64,
    /// The least distance between two points, in image pixels.
    spacing: f64,
}

impl Stroke {
    /// The points as the tools take them.
    pub(crate) fn line(&self) -> Vec<(f32, f32)> {
        self.points.iter().map(|p| (p.x as f32, p.y as f32)).collect()
    }
}

#[derive(Default)]
pub(crate) struct Brush {
    /// Drawn, and not yet part of the picture.
    pub(crate) stroke: Option<Stroke>,
    drawing: bool,
    /// Where the pointer is on the canvas, for the ring.
    pointer: Option<Point>,
}

impl Brush {
    pub(crate) fn is_drawing(&self) -> bool {
        self.drawing
    }

    /// No stroke; the pointer stays where it is.
    pub(crate) fn forget(&mut self) {
        self.stroke = None;
        self.drawing = false;
    }
}

impl ViewerShell {
    /// Whether the mouse on the picture is a brush.
    pub(crate) fn is_brushing(&self) -> bool {
        matches!(self.edit_tab(), Some(EditTab::Repair | EditTab::Markup))
    }

    /// Diameter of the open tool's brush on screen, in logical units.
    fn brush_diameter(&self, cx: &Context<Self>) -> f32 {
        match self.edit_tab() {
            Some(EditTab::Markup) => self.marking.size.read(cx).value().end(),
            _ => self.repairing.brush.read(cx).value().end(),
        }
    }

    /// `at` is on the canvas, as every position here.
    pub(crate) fn begin_stroke(&mut self, at: Point, cx: &mut Context<Self>) {
        if self.is_comparing() || self.pending.is_some() || self.repairing.is_working() {
            return;
        }
        let diameter = f64::from(self.brush_diameter(cx));
        let Some(surface) = &self.surface else { return };
        let stroke = {
            let surface = surface.borrow();
            let vp = surface.viewport();
            // what one image pixel is on the canvas
            let scale = vp.canvas_point(Point::new(0.0, 0.0)).zip(vp.canvas_point(Point::new(1.0, 0.0)));
            let Some((zero, one)) = scale else { return };
            let scale = (one.x - zero.x).max(1e-6);
            let Some(start) = vp.image_point_unbounded(at) else { return };
            let radius = diameter / 2.0 / scale;
            Stroke { points: vec![start], radius, spacing: (radius * SPACING.0).max(SPACING.1 / scale) }
        };
        self.brush.stroke = Some(stroke);
        self.brush.drawing = true;
        self.brush.pointer = Some(at);
        if self.edit_tab() == Some(EditTab::Repair) {
            self.repairing.painted = true;
        }
        cx.notify();
    }

    pub(crate) fn extend_stroke(&mut self, at: Point, cx: &mut Context<Self>) {
        self.brush.pointer = Some(at);
        let to = self.surface.as_ref().and_then(|s| s.borrow().viewport().image_point_unbounded(at));
        if let (Some(to), Some(stroke)) = (to, &mut self.brush.stroke)
            && stroke.points.last().is_some_and(|last| (to.x - last.x).hypot(to.y - last.y) >= stroke.spacing)
        {
            stroke.points.push(to);
        }
        cx.notify();
    }

    pub(crate) fn point_brush(&mut self, at: Option<Point>, cx: &mut Context<Self>) {
        if self.brush.pointer != at {
            self.brush.pointer = at;
            cx.notify();
        }
    }

    /// The button was let go: hand the stroke to the open tool. Does nothing without one.
    pub(crate) fn finish_stroke(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.brush.drawing) {
            return;
        }
        // the line ends where the button was let go, however short the last step was
        let end = self.brush.pointer.zip(self.surface.as_ref()).and_then(|(at, s)| s.borrow().viewport().image_point_unbounded(at));
        if let (Some(end), Some(stroke)) = (end, &mut self.brush.stroke)
            && stroke.points.last() != Some(&end)
        {
            stroke.points.push(end);
        }
        match self.edit_tab() {
            Some(EditTab::Repair) => self.remove_stroked(cx),
            Some(EditTab::Markup) => self.ink_stroke(cx),
            _ => self.brush.forget(),
        }
    }

    /// The stroke and the ring of the brush, painted over the picture where it lies at paint time.
    pub(crate) fn render_brush(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.is_brushing() || self.is_comparing() {
            return None;
        }
        let surface = self.surface.clone()?;
        let stroke = self.brush.stroke.clone();
        let pointer = self.brush.pointer;
        let diameter = self.brush_diameter(cx);
        // the pen shows its ink; the others only say where they have been
        let fill = match self.marking.ink() {
            Some(ink) if self.edit_tab() == Some(EditTab::Markup) => ink,
            _ => cx.theme().primary.opacity(0.5),
        };
        let picture = self.state.size();
        Some(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    let place = |p: Point| point(bounds.origin.x + px(p.x as f32), bounds.origin.y + px(p.y as f32));
                    if let (Some(stroke), Some((w, h))) = (&stroke, picture) {
                        let surface = surface.borrow();
                        let vp = surface.viewport();
                        let points: Vec<_> = stroke.points.iter().filter_map(|p| vp.canvas_point(*p)).collect();
                        let width = vp
                            .canvas_point(Point::new(0.0, 0.0))
                            .zip(vp.canvas_point(Point::new(stroke.radius * 2.0, 0.0)))
                            .map_or(diameter, |(a, b)| (b.x - a.x) as f32);
                        let corners = vp
                            .canvas_point(Point::new(0.0, 0.0))
                            .zip(vp.canvas_point(Point::new(f64::from(w), f64::from(h))));
                        if let Some((from, to)) = corners {
                            // as the picture will have it: nothing outside of it
                            let mask = ContentMask { bounds: Bounds::from_corners(place(from), place(to)) };
                            window.with_content_mask(Some(mask), |window| {
                                paint_stroke(window, &points.iter().map(|p| place(*p)).collect::<Vec<_>>(), width, fill);
                            });
                        }
                    }
                    if let Some(at) = pointer {
                        // white in black: seen on any picture
                        for (extra, colour) in [(2.0, gpui_kit::black()), (0.0, gpui_kit::white())] {
                            ring(window, place(at), diameter + extra, gpui_kit::transparent_black(), colour);
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
}

fn ring(window: &mut Window, at: gpui_kit::Point<Pixels>, diameter: f32, fill: Hsla, edge: Hsla) {
    let half = px(diameter / 2.0);
    let bounds = Bounds { origin: point(at.x - half, at.y - half), size: size(half * 2.0, half * 2.0) };
    let line = if edge.a > 0.0 { px(1.0) } else { px(0.0) };
    window.paint_quad(quad(bounds, half, fill, line, edge, BorderStyle::Solid));
}

/// One shape, so that a stroke crossing itself is not darker there.
fn paint_stroke(window: &mut Window, points: &[gpui_kit::Point<Pixels>], width: f32, fill: Hsla) {
    let Some((first, rest)) = points.split_first() else { return };
    if rest.is_empty() {
        ring(window, *first, width, fill, gpui_kit::transparent_black());
        return;
    }
    let mut path = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..StrokeOptions::default()
    }));
    path.move_to(*first);
    for p in rest {
        path.line_to(*p);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, fill);
    }
}
