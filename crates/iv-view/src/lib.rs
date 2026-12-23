//! Zoom and pan state of the picture view. Pure arithmetic: no GPU, no UI types.

mod geom;
mod viewport;

#[cfg(test)]
mod tests;

pub use geom::{Point, Rect, Size};
pub use viewport::{Fit, MAX_ZOOM, MIN_ZOOM, OVERPAN, Viewport};
