use crate::{GUTTER, TileGrid, TileKey};
use iv_core::PixelBuffer;

/// A tile's pixels, `GUTTER` texels larger on every side than its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileData {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Cut `key`'s tile out of `level` (the buffer of that key's level). Gutter texels come from
/// the neighbouring tiles, and repeat the edge texel at the image border.
/// `None` when the key is outside the grid or `level` is not that level's size.
pub fn extract_tile(level: &PixelBuffer, key: TileKey, grid: &TileGrid) -> Option<TileData> {
    let (x0, y0, w, h) = grid.tile_rect(key)?;
    if (level.width(), level.height()) != grid.level_size(key.level) {
        return None;
    }
    let bpp = level.format().bytes_per_pixel();
    let g = GUTTER as i64;
    let (tw, th) = (w + 2 * GUTTER, h + 2 * GUTTER);
    let (lw, lh) = (level.width() as i64, level.height() as i64);
    let src = level.data();
    let mut data = Vec::with_capacity(tw as usize * th as usize * bpp);
    // columns of the tile that lie inside the level are one run of bytes; only the gutter past
    // an edge repeats a pixel
    let left = x0 as i64 - g;
    let before = (-left).clamp(0, tw as i64);
    let run = (lw - (left + before)).clamp(0, tw as i64 - before);
    let after = tw as i64 - before - run;
    for j in 0..th as i64 {
        let y = (y0 as i64 - g + j).clamp(0, lh - 1) as usize;
        let row = &src[y * lw as usize * bpp..][..lw as usize * bpp];
        for _ in 0..before {
            data.extend_from_slice(&row[..bpp]);
        }
        data.extend_from_slice(&row[(left + before) as usize * bpp..][..run as usize * bpp]);
        for _ in 0..after {
            data.extend_from_slice(&row[row.len() - bpp..]);
        }
    }
    Some(TileData { width: tw, height: th, data })
}
