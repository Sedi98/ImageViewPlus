//! wgpu image surface. Draws a tiled mip pyramid through the `src`/`dest` rectangles of an
//! [`iv_view::Viewport`]. It renders into any `wgpu::TextureView`, so the window
//! and the headless [`Offscreen`] target share the same code.
mod error;
mod gpu;
mod offscreen;
mod renderer;

/// The wgpu version this crate draws with; hosts must create their device from the same one.
pub use wgpu;

pub use error::RenderError;
pub use gpu::Gpu;
pub use offscreen::Offscreen;
pub use iv_tile::BackgroundPyramid;
pub use renderer::{measure as measure_levels, prepare_pyramid, Filter, RenderStats, RenderStyle, Renderer, TileConfig, ToneSettings};
