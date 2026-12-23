use half::f16;
use iv_core::{PixelBuffer, PixelFormat};
use std::sync::Arc;

/// Lazily built mip levels of one image. Level 0 is the shared source; level `n` is level
/// `n - 1` halved with a 2x2 box filter, averaging colour weighted by alpha so transparent
/// pixels do not bleed their (meaningless) colour into the result.
pub struct Pyramid {
    base: Arc<PixelBuffer>,
    levels: Vec<Option<PixelBuffer>>,
}

impl Pyramid {
    /// `level_count` includes level 0 (see `TileGrid::level_count`).
    pub fn new(base: Arc<PixelBuffer>, level_count: u32) -> Self {
        Self { base, levels: (1..level_count).map(|_| None).collect() }
    }

    pub fn level_count(&self) -> u32 {
        self.levels.len() as u32 + 1
    }

    /// Number of derived levels already built (level 0 is free).
    pub fn built(&self) -> usize {
        self.levels.iter().flatten().count()
    }

    /// Level `n`, building it and the levels below it on first use. Out-of-range clamps to the last.
    pub fn level(&mut self, n: u32) -> &PixelBuffer {
        let n = n.min(self.levels.len() as u32) as usize;
        for k in 1..=n {
            if self.levels[k - 1].is_none() {
                let next = {
                    let prev = if k == 1 { &*self.base } else { self.levels[k - 2].as_ref().expect("built in order") };
                    downsample(prev)
                };
                self.levels[k - 1] = Some(next);
            }
        }
        if n == 0 { &self.base } else { self.levels[n - 1].as_ref().expect("just built") }
    }
}

fn read(format: PixelFormat, data: &[u8], px: usize) -> [f32; 4] {
    let mut out = [0.0; 4];
    match format {
        PixelFormat::Rgba8 => {
            for (c, o) in out.iter_mut().enumerate() {
                *o = data[px * 4 + c] as f32;
            }
        }
        PixelFormat::Rgba16F => {
            for (c, o) in out.iter_mut().enumerate() {
                let i = px * 8 + c * 2;
                *o = f16::from_le_bytes([data[i], data[i + 1]]).to_f32();
            }
        }
        PixelFormat::Rgba32F => {
            for (c, o) in out.iter_mut().enumerate() {
                let i = px * 16 + c * 4;
                *o = f32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            }
        }
    }
    out
}

fn write(format: PixelFormat, data: &mut Vec<u8>, v: [f32; 4]) {
    match format {
        PixelFormat::Rgba8 => data.extend(v.map(|c| c.round().clamp(0.0, 255.0) as u8)),
        PixelFormat::Rgba16F => v.iter().for_each(|c| data.extend_from_slice(&f16::from_f32(*c).to_le_bytes())),
        PixelFormat::Rgba32F => v.iter().for_each(|c| data.extend_from_slice(&c.to_le_bytes())),
    }
}

/// Full-scale alpha for the format, to normalise the weight.
fn alpha_unit(format: PixelFormat) -> f32 {
    if format == PixelFormat::Rgba8 { 255.0 } else { 1.0 }
}

/// Halve with a 2x2 box (odd edges replicate their last row/column). Output rows are
/// independent, so big images are split into row bands that run on all cores.
fn downsample(src: &PixelBuffer) -> PixelBuffer {
    let (w, h, format) = (src.width() as usize, src.height() as usize, src.format());
    let (nw, nh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let row_bytes = nw * format.bytes_per_pixel();
    let mut out = vec![0u8; row_bytes * nh];
    let threads = if nw * nh < PARALLEL_MIN_PIXELS {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(nh)
    };
    let band_rows = nh.div_ceil(threads);
    std::thread::scope(|scope| {
        for (i, band) in out.chunks_mut(band_rows * row_bytes).enumerate() {
            scope.spawn(move || downsample_rows(src, band, i * band_rows, nw));
        }
    });
    PixelBuffer::new(nw as u32, nh as u32, format, out).expect("derived size is consistent")
}

/// Below this many output pixels a thread costs more than it saves.
const PARALLEL_MIN_PIXELS: usize = 1 << 18;

/// Fill `band` with output rows starting at row `first`.
fn downsample_rows(src: &PixelBuffer, band: &mut [u8], first: usize, nw: usize) {
    if src.format() == PixelFormat::Rgba8 {
        return downsample_rows_8bit(src, band, first, nw);
    }
    downsample_rows_any(src, band, first, nw);
}

/// Most pictures are opaque throughout: then the weighted average is the plain one, in integers.
fn downsample_rows_8bit(src: &PixelBuffer, band: &mut [u8], first: usize, nw: usize) {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let pixels = src.data().as_chunks::<4>().0;
    for (r, row) in band.chunks_mut(nw * 4).enumerate() {
        let y = first + r;
        let above = &pixels[(y * 2).min(h - 1) * w..][..w];
        let below = &pixels[(y * 2 + 1).min(h - 1) * w..][..w];
        for (x, cell) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x0, x1) = ((x * 2).min(w - 1), (x * 2 + 1).min(w - 1));
            let [a, b, c, d] = [above[x0], above[x1], below[x0], below[x1]];
            *cell = if a[3] & b[3] & c[3] & d[3] == 255 {
                std::array::from_fn(|i| ((u16::from(a[i]) + u16::from(b[i]) + u16::from(c[i]) + u16::from(d[i]) + 2) / 4) as u8)
            } else {
                weighted([a, b, c, d])
            };
        }
    }
}

/// Four 8-bit pixels, at least one of them not opaque, exactly as [`downsample_rows_any`] does it.
fn weighted(four: [[u8; 4]; 4]) -> [u8; 4] {
    let (mut rgb, mut a_sum) = ([0.0f32; 3], 0.0f32);
    for px in four {
        let weight = f32::from(px[3]) / 255.0;
        for c in 0..3 {
            rgb[c] += f32::from(px[c]) * weight;
        }
        a_sum += weight;
    }
    let colour = if a_sum > 0.0 { rgb.map(|c| c / a_sum) } else { [0.0; 3] };
    [colour[0], colour[1], colour[2], a_sum / 4.0 * 255.0].map(|c| c.round().clamp(0.0, 255.0) as u8)
}

fn downsample_rows_any(src: &PixelBuffer, band: &mut [u8], first: usize, nw: usize) {
    let (w, h, format) = (src.width() as usize, src.height() as usize, src.format());
    let unit = alpha_unit(format);
    let bpp = format.bytes_per_pixel();
    let mut scratch = Vec::with_capacity(bpp);
    for (r, row) in band.chunks_mut(nw * bpp).enumerate() {
        let y = first + r;
        let (y0, y1) = ((y * 2).min(h - 1), (y * 2 + 1).min(h - 1));
        for (x, cell) in row.chunks_mut(bpp).enumerate() {
            let (x0, x1) = ((x * 2).min(w - 1), (x * 2 + 1).min(w - 1));
            let (mut rgb, mut a_sum) = ([0.0f32; 3], 0.0f32);
            for p in [y0 * w + x0, y0 * w + x1, y1 * w + x0, y1 * w + x1] {
                let px = read(format, src.data(), p);
                let weight = px[3] / unit;
                for c in 0..3 {
                    rgb[c] += px[c] * weight;
                }
                a_sum += weight;
            }
            let colour = if a_sum > 0.0 { rgb.map(|c| c / a_sum) } else { [0.0; 3] };
            scratch.clear();
            write(format, &mut scratch, [colour[0], colour[1], colour[2], a_sum / 4.0 * unit]);
            cell.copy_from_slice(&scratch);
        }
    }
}

/// A mip pyramid built by a worker thread, level after level, so the caller never waits for it.
/// [`best`](Self::best) answers with the coarsest level that is ready and not coarser than the
/// one asked for; level 0 (the shared source) is always ready. Dropping it stops the worker
/// after the level it is on.
#[derive(Debug)]
pub struct BackgroundPyramid {
    base: Arc<PixelBuffer>,
    /// Derived levels; index `k - 1` holds level `k`.
    levels: Vec<Option<Arc<PixelBuffer>>>,
    ready: std::sync::mpsc::Receiver<(usize, Arc<PixelBuffer>)>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl BackgroundPyramid {
    /// `level_count` includes level 0 (see `TileGrid::level_count`). Starts the worker at once.
    pub fn spawn(base: Arc<PixelBuffer>, level_count: u32) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        let derived = level_count.saturating_sub(1) as usize;
        let (tx, ready) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (worker_base, worker_stop) = (base.clone(), stop.clone());
        let work = move || {
            let mut prev = worker_base;
            for k in 0..derived {
                if worker_stop.load(Ordering::Relaxed) {
                    return;
                }
                let next = Arc::new(downsample(&prev));
                if tx.send((k, next.clone())).is_err() {
                    return;
                }
                prev = next;
            }
        };
        // a single-level "pyramid" (a flat image) has nothing to build
        if derived > 0 {
            std::thread::spawn(work);
        }
        Self { base, levels: vec![None; derived], ready, stop }
    }

    fn collect(&mut self) {
        while let Ok((k, level)) = self.ready.try_recv() {
            self.levels[k] = Some(level);
        }
    }

    /// The finest-to-`wanted` choice: `(level, pixels)` for the coarsest ready level `<= wanted`.
    pub fn best(&mut self, wanted: u32) -> (u32, Arc<PixelBuffer>) {
        self.collect();
        let top = (wanted as usize).min(self.levels.len());
        for n in (1..=top).rev() {
            if let Some(level) = &self.levels[n - 1] {
                return (n as u32, level.clone());
            }
        }
        (0, self.base.clone())
    }

    /// Whether these are the levels of `base`.
    pub fn is_of(&self, base: &Arc<PixelBuffer>) -> bool {
        Arc::ptr_eq(&self.base, base)
    }

    /// Whether every level is built.
    pub fn is_complete(&mut self) -> bool {
        self.collect();
        self.levels.iter().all(Option::is_some)
    }

    /// Block until every level is built (tests and benchmarks).
    pub fn wait(&mut self) {
        while !self.is_complete() {
            match self.ready.recv() {
                Ok((k, level)) => self.levels[k] = Some(level),
                Err(_) => break,
            }
        }
    }
}

impl Drop for BackgroundPyramid {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_8_bit_path_matches_the_general_one() {
        let mut seed = 3u32;
        for (w, h) in [(1usize, 1usize), (7, 5), (64, 33), (1100, 1001)] {
            let data: Vec<u8> = (0..w * h * 4)
                .map(|i| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    // most pixels opaque, so both kinds of quad occur
                    if i % 4 == 3 && seed >> 28 > 2 { 255 } else { (seed >> 16) as u8 }
                })
                .collect();
            let src = PixelBuffer::new(w as u32, h as u32, PixelFormat::Rgba8, data).unwrap();
            let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
            let mut expected = vec![0; nw * nh * 4];
            downsample_rows_any(&src, &mut expected, 0, nw);
            assert!(downsample(&src).data() == expected, "{w}x{h}");
        }
    }
}
