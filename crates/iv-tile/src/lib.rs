//! GPU-free tiling for images too big (or too shrunk) to draw as one texture: the tile grid
//! of a mip pyramid, the per-frame draw plan for a viewport, CPU tile extraction with a
//! one-pixel gutter, and a byte-budgeted LRU cache that never evicts what the current frame uses.
mod cache;
mod grid;
mod pyramid;
mod tile;

pub use cache::TileCache;
pub use grid::{GUTTER, TileDraw, TileGrid, TileKey};
pub use pyramid::{BackgroundPyramid, Pyramid};
pub use tile::{TileData, extract_tile};
