//! Small copies of images for the filmstrip, and a cache of them with a byte budget. No GPUI.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use half::f16;
use iv_core::{Decoders, HdrInfo, PixelBuffer, PixelFormat};
use iv_hdr::ToneOptions;
use iv_tools::stylize::{Filter, stylize};

/// Longest side of a thumbnail in pixels: enough for the strip's cells at 175% scale.
pub const MAX_SIDE: u32 = 128;

/// An 8-bit thumbnail, BGRA (the byte order GPUI's image atlas takes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Read and decode `path` and shrink it. Runs off the UI thread; `None` for a file that cannot be
/// read or decoded.
pub fn make(decoders: &Decoders, path: &Path, tone: &ToneOptions) -> Option<Thumbnail> {
    let decoded = match decoders.decode_file(path).ok()? {
        Some(decoded) => decoded,
        None => decoders.decode(&std::fs::read(path).ok()?).ok()?,
    };
    let buffer = match &decoded.animation {
        Some(animation) => &*animation.frames.first()?.buffer,
        None => &decoded.pixels,
    };
    Some(shrink(buffer, decoded.hdr.unwrap_or_default(), tone))
}

/// Fit `buffer` into `MAX_SIDE` x `MAX_SIDE` (never enlarging) by averaging the pixels each
/// thumbnail pixel covers. Float images are averaged as linear light and tone mapped afterwards.
pub fn shrink(buffer: &PixelBuffer, hdr: HdrInfo, tone: &ToneOptions) -> Thumbnail {
    let (w, h) = (buffer.width() as usize, buffer.height() as usize);
    let max = MAX_SIDE as usize;
    let longest = w.max(h);
    let scaled = |side: usize| if longest <= max { side } else { (side * max / longest).max(1) };
    let (tw, th) = (scaled(w), scaled(h));
    let bpp = buffer.format().bytes_per_pixel();
    let data = buffer.data();
    let sample = |at: usize| -> [f32; 4] {
        let p = &data[at..at + bpp];
        match buffer.format() {
            PixelFormat::Rgba8 => [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0),
            PixelFormat::Rgba16F => std::array::from_fn(|c| f16::from_le_bytes([p[c * 2], p[c * 2 + 1]]).to_f32()),
            PixelFormat::Rgba32F => std::array::from_fn(|c| f32::from_le_bytes([p[c * 4], p[c * 4 + 1], p[c * 4 + 2], p[c * 4 + 3]])),
        }
    };
    let mut pixels = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        let rows = y * h / th..(y + 1) * h / th;
        for x in 0..tw {
            let columns = x * w / tw..(x + 1) * w / tw;
            // colour weighted by alpha, so transparent pixels do not darken the edges
            let mut sum = [0.0f32; 4];
            for row in rows.clone() {
                for column in columns.clone() {
                    let [r, g, b, a] = sample((row * w + column) * bpp);
                    for (total, value) in sum.iter_mut().zip([r * a, g * a, b * a, a]) {
                        *total += value;
                    }
                }
            }
            let count = (rows.len() * columns.len()) as f32;
            let alpha = sum[3];
            let colour = |v: f32| if alpha > 0.0 { v / alpha } else { 0.0 };
            pixels.extend_from_slice(&[colour(sum[0]), colour(sum[1]), colour(sum[2]), alpha / count]);
        }
    }
    let linear = buffer.format() != PixelFormat::Rgba8;
    if linear {
        iv_hdr::tone_map(&mut pixels, hdr.transfer, hdr.peak_nits, tone);
    }
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let encode = |v: f32| byte(if linear { srgb(v.clamp(0.0, 1.0)) } else { v });
    let bgra = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [encode(b), encode(g), encode(r), byte(a)])
        .collect();
    Thumbnail { width: tw as u32, height: th as u32, bgra }
}

/// `buffer` small, once in each look of [`Filter::ALL`]. The looks are applied to the 8-bit copy,
/// so those of an HDR picture are close, not exact. Runs off the UI thread.
pub fn filtered(buffer: &PixelBuffer, hdr: HdrInfo, tone: &ToneOptions) -> Vec<Thumbnail> {
    let small = shrink(buffer, hdr, tone);
    let mut rgba = small.bgra;
    swap_red_and_blue(&mut rgba);
    let Ok(base) = PixelBuffer::new(small.width, small.height, PixelFormat::Rgba8, rgba) else { return Vec::new() };
    Filter::ALL
        .into_iter()
        .filter_map(|filter| {
            let mut bgra = stylize(&base, filter).ok()?.data().to_vec();
            swap_red_and_blue(&mut bgra);
            Some(Thumbnail { width: small.width, height: small.height, bgra })
        })
        .collect()
}

fn swap_red_and_blue(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

/// The sRGB encoding of linear light.
fn srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Least-recently-used map from path to `T` that stays within a byte budget. A file that could not
/// be thumbnailed is stored as `None`, so it is not tried again.
pub struct Cache<T> {
    entries: HashMap<PathBuf, Entry<T>>,
    budget: usize,
    used: usize,
    clock: u64,
}

struct Entry<T> {
    value: Option<T>,
    bytes: usize,
    used_at: u64,
}

/// What an entry costs beside its pixels, so failures are bounded too.
const ENTRY_COST: usize = 256;

impl<T> Cache<T> {
    pub fn new(budget: usize) -> Self {
        Self { entries: HashMap::new(), budget, used: 0, clock: 0 }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.entries.contains_key(path)
    }

    /// The thumbnail of `path`, marking it as just used.
    pub fn get(&mut self, path: &Path) -> Option<&T> {
        self.clock += 1;
        let entry = self.entries.get_mut(path)?;
        entry.used_at = self.clock;
        entry.value.as_ref()
    }

    /// Store a result of `bytes` pixel bytes. Returns what had to leave, for the caller to free.
    #[must_use]
    pub fn insert(&mut self, path: PathBuf, value: Option<T>, bytes: usize) -> Vec<T> {
        let mut gone = Vec::new();
        self.clock += 1;
        let bytes = bytes + ENTRY_COST;
        if let Some(old) = self.entries.insert(path, Entry { value, bytes, used_at: self.clock }) {
            self.used -= old.bytes;
            gone.extend(old.value);
        }
        self.used += bytes;
        // the newest entry stays even if it alone is over the budget
        while self.used > self.budget && self.entries.len() > 1 {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.used_at).map(|(p, _)| p.clone()) else { break };
            if let Some(old) = self.entries.remove(&oldest) {
                self.used -= old.bytes;
                gone.extend(old.value);
            }
        }
        gone
    }

    /// Forget the file at `path`, in any letter case: it has changed on disk.
    #[must_use]
    pub fn remove(&mut self, path: &Path) -> Vec<T> {
        let stale: Vec<PathBuf> = self.entries.keys().filter(|p| crate::saving::same_file(p, path)).cloned().collect();
        let mut gone = Vec::new();
        for key in stale {
            if let Some(old) = self.entries.remove(&key) {
                self.used -= old.bytes;
                gone.extend(old.value);
            }
        }
        gone
    }

    /// Empty the cache, returning everything it held.
    #[must_use]
    pub fn clear(&mut self) -> Vec<T> {
        self.used = 0;
        self.entries.drain().filter_map(|(_, e)| e.value).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_core::TransferFunction;

    fn rgba8(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> PixelBuffer {
        let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect();
        PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
    }

    #[test]
    fn a_large_image_is_fitted_and_averaged_and_a_small_one_is_kept() {
        let tone = ToneOptions::default();
        let stripes = rgba8(1000, 500, |x, _| if x % 2 == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
        let t = shrink(&stripes, HdrInfo::default(), &tone);
        assert_eq!((t.width, t.height), (128, 64));
        let [b, g, r, a] = t.bgra.as_chunks::<4>().0[0];
        assert!(r > 100 && b > 100 && g == 0 && a == 255, "{:?}", (r, g, b, a));
        let small = shrink(&rgba8(3, 2, |_, _| [1, 2, 3, 4]), HdrInfo::default(), &tone);
        assert_eq!((small.width, small.height, &small.bgra[..4]), (3, 2, &[3, 2, 1, 4][..]));
        // a sliver keeps at least one pixel each way
        let sliver = shrink(&rgba8(4000, 1, |_, _| [9; 4]), HdrInfo::default(), &tone);
        assert_eq!((sliver.width, sliver.height), (128, 1));
    }

    #[test]
    fn transparent_pixels_do_not_darken_the_colour() {
        let half = rgba8(256, 256, |x, _| if x % 2 == 0 { [200, 200, 200, 255] } else { [0, 0, 0, 0] });
        let t = shrink(&half, HdrInfo::default(), &ToneOptions::default());
        assert_eq!(&t.bgra[..4], &[200, 200, 200, 128]);
    }

    #[test]
    fn linear_float_pixels_get_the_display_encoding() {
        let data: Vec<u8> = [0.5f32, 0.5, 0.5, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let buffer = PixelBuffer::new(1, 1, PixelFormat::Rgba32F, data).unwrap();
        let hdr = HdrInfo { transfer: TransferFunction::Linear, peak_nits: 0.0 };
        let t = shrink(&buffer, hdr, &ToneOptions::default());
        assert_eq!(&t.bgra[..], &[188, 188, 188, 255]);
    }

    #[test]
    fn a_removed_entry_gives_its_room_back() {
        let mut cache = Cache::new(2 * (100 + ENTRY_COST));
        let _ = cache.insert("Dir/A.png".into(), Some(1), 100);
        assert_eq!(cache.remove(Path::new("dir/a.PNG")), [1]);
        assert!(!cache.contains(Path::new("Dir/A.png")));
        assert!(cache.insert("b".into(), Some(2), 100).is_empty());
        assert!(cache.insert("c".into(), Some(3), 100).is_empty());
    }

    #[test]
    fn the_cache_drops_the_least_recently_used_beyond_its_budget() {
        let mut cache = Cache::new(3 * (100 + ENTRY_COST));
        for name in ["a", "b", "c"] {
            assert!(cache.insert(name.into(), Some(name), 100).is_empty());
        }
        assert_eq!(cache.get(Path::new("a")), Some(&"a"));
        assert_eq!(cache.insert("d".into(), Some("d"), 100), ["b"]);
        assert!(cache.contains(Path::new("a")) && !cache.contains(Path::new("b")));
        // a failure is remembered without a value
        let _ = cache.insert("bad".into(), None, 0);
        assert!(cache.contains(Path::new("bad")) && cache.get(Path::new("bad")).is_none());
        let mut left = cache.clear();
        left.sort();
        assert_eq!(left, ["a", "d"]);
        assert!(!cache.contains(Path::new("a")));
    }
}
