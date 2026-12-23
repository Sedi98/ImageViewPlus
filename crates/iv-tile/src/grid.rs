use iv_view::Rect;

/// Texels copied around each tile from its neighbours (edge-replicated at the image border),
/// so linear filtering never reads past a tile and shows a seam.
pub const GUTTER: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub level: u32,
    pub tx: u32,
    pub ty: u32,
}

/// One tile to draw: where (target pixels) and which part of its gutter-padded texture (uv).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileDraw {
    pub key: TileKey,
    pub dest: Rect,
    /// `[u0, v0, u1, v1]` into the tile texture, which is `(w + 2 * GUTTER) x (h + 2 * GUTTER)`.
    pub uv: [f32; 4],
}

/// Tile layout of a mip pyramid. Level `n` is the image halved `n` times (rounding up).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileGrid {
    width: u32,
    height: u32,
    tile: u32,
}

impl TileGrid {
    /// `tile` is the content edge in texels (clamped to at least 1); zero sizes count as 1.
    pub fn new(width: u32, height: u32, tile: u32) -> Self {
        Self { width: width.max(1), height: height.max(1), tile: tile.max(1) }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn tile_size(&self) -> u32 {
        self.tile
    }

    /// Levels down to 1x1 on the longer edge; always at least one.
    pub fn level_count(&self) -> u32 {
        self.width.max(self.height).ilog2() + 1
    }

    pub fn level_size(&self, level: u32) -> (u32, u32) {
        let shrink = |v: u32| ((v as u64).div_ceil(1u64 << level.min(32)) as u32).max(1);
        (shrink(self.width), shrink(self.height))
    }

    /// Tiles across and down at `level`.
    pub fn tiles(&self, level: u32) -> (u32, u32) {
        let (w, h) = self.level_size(level);
        (w.div_ceil(self.tile), h.div_ceil(self.tile))
    }

    /// Content rectangle `(x, y, w, h)` of a tile in its level's texels; `None` outside the grid.
    pub fn tile_rect(&self, key: TileKey) -> Option<(u32, u32, u32, u32)> {
        if key.level >= self.level_count() {
            return None;
        }
        let (lw, lh) = self.level_size(key.level);
        let (nx, ny) = self.tiles(key.level);
        if key.tx >= nx || key.ty >= ny {
            return None;
        }
        let (x, y) = (key.tx * self.tile, key.ty * self.tile);
        Some((x, y, self.tile.min(lw - x), self.tile.min(lh - y)))
    }

    /// Coarsest level that still has at least one texel per device pixel:
    /// the largest `n` with `scale * 2^n <= 1`. Magnifying or unusable scales give level 0.
    pub fn level_for_scale(&self, scale: f64) -> u32 {
        if !(scale > 0.0 && scale < 1.0) {
            return 0;
        }
        let mut level = 0;
        while level + 1 < self.level_count() && scale * (1u64 << (level + 1)) as f64 <= 1.0 {
            level += 1;
        }
        level
    }

    /// Tiles of `level` that `src` (level-0 pixels) touches, each clipped to `src`, with the
    /// `dest` rectangle (target pixels) that `src` is stretched over. Row-major order.
    pub fn plan(&self, src: Rect, dest: Rect, level: u32) -> Vec<TileDraw> {
        let level = level.min(self.level_count() - 1);
        if src.is_empty() || dest.is_empty() {
            return Vec::new();
        }
        let (lw, lh) = self.level_size(level);
        let (sx, sy) = (lw as f64 / self.width as f64, lh as f64 / self.height as f64);
        // `src` in level texels, clipped to the level
        let x0 = (src.x * sx).clamp(0.0, lw as f64);
        let x1 = (src.right() * sx).clamp(0.0, lw as f64);
        let y0 = (src.y * sy).clamp(0.0, lh as f64);
        let y1 = (src.bottom() * sy).clamp(0.0, lh as f64);
        if x1 <= x0 || y1 <= y0 {
            return Vec::new();
        }
        // the screen area per texel is fixed by the unclipped src
        let per_x = dest.width / (src.width * sx);
        let per_y = dest.height / (src.height * sy);
        let (ox, oy) = (src.x * sx, src.y * sy);
        let t = self.tile as f64;
        let (tx0, tx1) = ((x0 / t).floor() as u32, ((x1 / t).ceil() as u32).max(1));
        let (ty0, ty1) = ((y0 / t).floor() as u32, ((y1 / t).ceil() as u32).max(1));
        let mut out = Vec::new();
        for ty in ty0..ty1 {
            for tx in tx0..tx1 {
                let key = TileKey { level, tx, ty };
                let Some((cx, cy, cw, ch)) = self.tile_rect(key) else { continue };
                let (cx, cy, cw, ch) = (cx as f64, cy as f64, cw as f64, ch as f64);
                let (a, b) = (cx.max(x0), (cx + cw).min(x1));
                let (c, d) = (cy.max(y0), (cy + ch).min(y1));
                if b <= a || d <= c {
                    continue;
                }
                let (pw, ph) = (cw + 2.0 * GUTTER as f64, ch + 2.0 * GUTTER as f64);
                let g = GUTTER as f64;
                out.push(TileDraw {
                    key,
                    dest: Rect::new(dest.x + (a - ox) * per_x, dest.y + (c - oy) * per_y, (b - a) * per_x, (d - c) * per_y),
                    uv: [
                        ((g + a - cx) / pw) as f32,
                        ((g + c - cy) / ph) as f32,
                        ((g + b - cx) / pw) as f32,
                        ((g + d - cy) / ph) as f32,
                    ],
                });
            }
        }
        out
    }
}
