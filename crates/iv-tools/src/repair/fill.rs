//! Filling a hole with patches from around it, one patch at a time (exemplar-based inpainting,
//! A. Criminisi, P. Pérez, K. Toyama, 2004). The patch of the rim that goes first is the one with
//! the most known around it and the strongest edge running into the hole; every source patch near
//! it is compared, and the missing pixels are copied from the closest. What is shown in the end is
//! the mean of all the patches laid over a pixel, so that their edges do not stand out; the edge
//! correction along the rim of the hole follows P. Pérez et al., "Poisson image editing", 2003.
//!
//! A match is never taken over from a neighbouring patch and then varied, which is what patents on
//! faster searches claim: every candidate comes from the plain scan of the area around the patch
//! (every other one in a huge hole). Keep it so.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use rayon::prelude::*;

use super::smooth;

/// A patch reaches this far from its middle: 13 x 13.
const HALF: usize = 6;
const SIDE: usize = 2 * HALF + 1;
/// Sources are looked for this far around a patch, twice as far (and so on) while there are fewer
/// than `ENOUGH` of them.
const REACH: usize = 96;
const ENOUGH: u32 = 5_000;
/// What a source as far away as the part is wide costs: of two that look alike the nearer wins,
/// so that smooth areas are not filled with things from elsewhere.
const FAR: f32 = 0.1;
/// In a hole of more pixels than this only every other source of every other row is compared:
/// comparing all of them would take many seconds.
const HUGE: usize = 150_000;
/// Where no edge runs into the hole, what is known around a patch still decides the order.
const FLAT: f32 = 1e-3;
/// A source may not bring in light this much beyond the median of what is known around the patch:
/// a lamp or the sun beside the hole must not be copied into it. Out of reach of 8-bit values,
/// which end at 1.
const GLARE: (f32, f32) = (4.0, 1.0);

/// The part of the picture being filled. `look` is what patches are compared by, `value` what is
/// filled in, both weighted by alpha.
pub(super) struct Picture {
    width: usize,
    height: usize,
    pub(super) look: Vec<[f32; 4]>,
    pub(super) value: Vec<[f32; 4]>,
    pub(super) hole: Vec<bool>,
}

impl Picture {
    pub(super) fn new(width: usize, height: usize) -> Self {
        let n = width * height;
        Self { width, height, look: vec![[0.0; 4]; n], value: vec![[0.0; 4]; n], hole: vec![false; n] }
    }

    /// The columns and rows of the patch around `i`, cut at the picture's edge.
    fn around(&self, i: usize, reach: usize) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let (x, y) = (i % self.width, i / self.width);
        (
            x.saturating_sub(reach)..(x + reach + 1).min(self.width),
            y.saturating_sub(reach)..(y + reach + 1).min(self.height),
        )
    }

    /// The pixels beside `i`.
    fn beside(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (w, h) = (self.width, self.height);
        let (x, y) = (i % w, i / w);
        [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)]
            .into_iter()
            .flatten()
    }
}

/// Where the middle of a source patch may be: the whole patch in the picture, none of it hole.
struct Sources {
    is: Vec<bool>,
    /// Sources above and left of each corner.
    sum: Vec<u32>,
    width: usize,
}

impl Sources {
    fn of(picture: &Picture) -> Self {
        let (w, h) = (picture.width, picture.height);
        let holes = integral(w, h, &picture.hole);
        let is: Vec<bool> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                x >= HALF && y >= HALF && x + HALF < w && y + HALF < h
                    && inside(&holes, w, x - HALF, y - HALF, x + HALF + 1, y + HALF + 1) == 0
            })
            .collect();
        Self { sum: integral(w, h, &is), is, width: w }
    }

    fn any(&self) -> bool {
        self.sum.last() != Some(&0)
    }
}

fn integral(w: usize, h: usize, of: &[bool]) -> Vec<u32> {
    let mut sum = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0;
        for x in 0..w {
            row += u32::from(of[y * w + x]);
            sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
        }
    }
    sum
}

fn inside(sum: &[u32], w: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> u32 {
    sum[y1 * (w + 1) + x1] + sum[y0 * (w + 1) + x0] - sum[y0 * (w + 1) + x1] - sum[y1 * (w + 1) + x0]
}

struct Filling {
    picture: Picture,
    sources: Sources,
    /// Not hole, or filled by now.
    known: Vec<bool>,
    /// How much of what stands at a pixel goes back to the picture itself.
    confidence: Vec<f32>,
    /// What the pasted patches say the known pixels along the hole are, and how many say it.
    said: Vec<([f32; 4], f32)>,
    /// Every how many sources, along a row and down the rows, one is compared.
    stride: usize,
    /// What all the patches laid over a hole pixel say it is, the nearer middles counting more.
    mixed: Vec<([f32; 4], f32)>,
}

impl Filling {
    fn new(picture: Picture, sources: Sources) -> Self {
        let known: Vec<bool> = picture.hole.iter().map(|hole| !hole).collect();
        let confidence = known.iter().map(|&k| f32::from(u8::from(k))).collect();
        let said = vec![([0.0; 4], 0.0); known.len()];
        let mixed = said.clone();
        let stride = if picture.hole.iter().filter(|hole| **hole).count() > HUGE { 2 } else { 1 };
        Self { picture, sources, known, confidence, said, stride, mixed }
    }

    /// Whether `i` is still to be filled and has something known beside it.
    fn on_rim(&self, i: usize) -> bool {
        !self.known[i] && self.picture.beside(i).any(|n| self.known[n])
    }

    /// The share of the patch at `i` that is known, each pixel counted by its confidence.
    fn sure(&self, i: usize) -> f32 {
        let (columns, rows) = self.picture.around(i, HALF);
        let mut sum = 0.0;
        for y in rows {
            for x in columns.clone() {
                let at = y * self.picture.width + x;
                if self.known[at] {
                    sum += self.confidence[at];
                }
            }
        }
        sum / (SIDE * SIDE) as f32
    }

    /// How straight and strong the known edges in the patch at `i` run into the hole.
    fn edge(&self, i: usize) -> f32 {
        let (w, h) = (self.picture.width, self.picture.height);
        let light = |at: usize| {
            let [r, g, b, _] = self.picture.look[at];
            (r + g + b) / 3.0
        };
        // the change along one axis at `at`, from the known pixels only
        let change = |at: usize, before: Option<usize>, after: Option<usize>| {
            let before = before.filter(|&n| self.known[n]);
            let after = after.filter(|&n| self.known[n]);
            match (before, after) {
                (Some(a), Some(b)) => (light(b) - light(a)) / 2.0,
                (Some(a), None) => light(at) - light(a),
                (None, Some(b)) => light(b) - light(at),
                (None, None) => 0.0,
            }
        };
        let (mut gradient, mut strongest) = ((0.0f32, 0.0f32), 0.0);
        let (columns, rows) = self.picture.around(i, HALF);
        for y in rows {
            for x in columns.clone() {
                let at = y * w + x;
                if !self.known[at] {
                    continue;
                }
                let gx = change(at, (x > 0).then(|| at - 1), (x + 1 < w).then(|| at + 1));
                let gy = change(at, (y > 0).then(|| at - w), (y + 1 < h).then(|| at + w));
                let strength = gx * gx + gy * gy;
                if strength > strongest {
                    (gradient, strongest) = ((gx, gy), strength);
                }
            }
        }
        // the rim's normal points to where more is known
        let (columns, rows) = self.picture.around(i, 1);
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        let (mut nx, mut ny) = (0.0f32, 0.0f32);
        for ty in rows {
            for tx in columns.clone() {
                if self.known[ty * w + tx] {
                    nx += tx as f32 - x;
                    ny += ty as f32 - y;
                }
            }
        }
        let length = nx.hypot(ny);
        if length == 0.0 {
            return 0.0;
        }
        // an edge runs across its gradient
        (gradient.0 * ny - gradient.1 * nx).abs() / length
    }

    fn priority(&self, i: usize) -> f32 {
        self.sure(i) * (self.edge(i) + FLAT)
    }

    /// The mean difference of the known pixels of the patch at `target` and those of the one at
    /// `source`; gives up once it cannot be under `limit`.
    fn distance(&self, target: usize, source: usize, count: f32, limit: f32) -> f32 {
        let w = self.picture.width;
        let reach = w.max(self.picture.height) as f32;
        let dx = (source % w) as f32 - (target % w) as f32;
        let dy = (source / w) as f32 - (target / w) as f32;
        let far = FAR * (dx * dx + dy * dy) / (reach * reach);
        if far >= limit {
            return far;
        }
        let (columns, rows) = self.picture.around(target, HALF);
        let mut sum = 0.0;
        for y in rows {
            for t in y * w + columns.start..y * w + columns.end {
                if self.known[t] {
                    // the source patch lies wholly inside the picture
                    let s = source + t - target;
                    for c in 0..4 {
                        let d = self.picture.look[t][c] - self.picture.look[s][c];
                        sum += d * d;
                    }
                }
            }
            // never a part of the sum for a distance: rounding could pass it off as a tie
            if sum / count + far >= limit {
                return f32::INFINITY;
            }
        }
        sum / count + far
    }

    /// The source whose patch agrees best with what is known around `target`. Of equals the first.
    fn closest(&self, target: usize) -> usize {
        let (w, h) = (self.picture.width, self.picture.height);
        let mut reach = REACH;
        let (columns, rows) = loop {
            let (columns, rows) = self.picture.around(target, reach);
            let found = inside(&self.sources.sum, self.sources.width, columns.start, rows.start, columns.end, rows.end);
            if found >= ENOUGH || (columns.len() == w && rows.len() == h) {
                break (columns, rows);
            }
            reach *= 2;
        };
        let mut around = [[0.0f32; SIDE * SIDE]; 3];
        let mut known = 0;
        let (around_x, around_y) = self.picture.around(target, HALF);
        for y in around_y {
            for t in y * w + around_x.start..y * w + around_x.end {
                if self.known[t] {
                    for (channel, v) in around.iter_mut().zip(self.picture.value[t]) {
                        channel[known] = v;
                    }
                    known += 1;
                }
            }
        }
        let count = known.max(1) as f32;
        let ceiling = around.map(|mut channel| {
            let median = *channel[..known.max(1)].select_nth_unstable_by(known / 2, f32::total_cmp).1;
            GLARE.0 * median + GLARE.1
        });
        // the rows are shared among the cores; `best` only lets one give up early on behalf of
        // another, and a tie with it is still measured, so that the first of equals wins
        let search = |ceiling: Option<[f32; 3]>, stride: usize| {
            let best = AtomicU32::new(f32::INFINITY.to_bits());
            rows.clone()
                .into_par_iter()
                .step_by(stride)
                .filter_map(|y| {
                    let mut found: Option<(f32, usize)> = None;
                    for source in (y * w + columns.start..y * w + columns.end).step_by(stride) {
                        if !self.sources.is[source] {
                            continue;
                        }
                        let limit = f32::from_bits(best.load(Relaxed)).next_up();
                        let distance = self.distance(target, source, count, limit);
                        if distance < limit
                            && found.is_none_or(|(least, _)| distance < least)
                            && ceiling.is_none_or(|c| !self.glares(target, source, c))
                        {
                            found = Some((distance, source));
                            // the bits of numbers that are not negative are in the numbers' order
                            best.fetch_min(distance.to_bits(), Relaxed);
                        }
                    }
                    found
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|(_, source)| source)
        };
        // when every source glares, or all lie between the strides, the hole is still to be filled
        search(Some(ceiling), self.stride).or_else(|| search(None, 1)).expect("the window holds a source")
    }

    /// Whether pasting `source` at `target` would bring in a value above `ceiling`.
    fn glares(&self, target: usize, source: usize, ceiling: [f32; 3]) -> bool {
        let w = self.picture.width;
        let (columns, rows) = self.picture.around(target, HALF);
        rows.into_iter().any(|y| {
            (y * w + columns.start..y * w + columns.end).any(|t| {
                !self.known[t] && self.picture.value[source + t - target].iter().zip(ceiling).any(|(v, most)| *v > most)
            })
        })
    }

    /// Fill what is missing of the patch at `target` from the one at `source`.
    fn paste(&mut self, target: usize, source: usize) {
        let w = self.picture.width;
        let confidence = self.sure(target);
        let (columns, rows) = self.picture.around(target, HALF);
        for y in rows {
            for t in y * w + columns.start..y * w + columns.end {
                let s = source + t - target;
                if self.picture.hole[t] {
                    let near = |a: usize, b: usize| (HALF + 1 - a.abs_diff(b)) as f32;
                    let weight = near(t % w, target % w) * near(t / w, target / w);
                    let (sum, total) = &mut self.mixed[t];
                    for (sum, v) in sum.iter_mut().zip(self.picture.value[s]) {
                        *sum += weight * v;
                    }
                    *total += weight;
                }
                if !self.known[t] {
                    (self.picture.look[t], self.picture.value[t]) = (self.picture.look[s], self.picture.value[s]);
                    (self.known[t], self.confidence[t]) = (true, confidence);
                } else if !self.picture.hole[t] && self.picture.beside(t).any(|n| self.picture.hole[n]) {
                    let (sum, n) = &mut self.said[t];
                    for (sum, v) in sum.iter_mut().zip(self.picture.value[s]) {
                        *sum += v;
                    }
                    *n += 1.0;
                }
            }
        }
    }

    /// Fill the whole hole, the most telling patch of its rim first.
    fn run(&mut self) {
        let mut priority = vec![0.0f32; self.known.len()];
        // a pixel is queued anew whenever its priority changes; the older entries are passed over
        let mut queue = BinaryHeap::new();
        for (i, queued) in priority.iter_mut().enumerate() {
            if self.on_rim(i) {
                *queued = self.priority(i);
                queue.push((queued.to_bits(), Reverse(i)));
            }
        }
        while let Some((bits, Reverse(target))) = queue.pop() {
            if self.known[target] || bits != priority[target].to_bits() {
                continue;
            }
            self.paste(target, self.closest(target));
            // what a patch holds and whether it is on the rim changes this far from the pasted one
            let (columns, rows) = self.picture.around(target, 2 * HALF + 1);
            for y in rows {
                let row = y * self.picture.width;
                for (i, queued) in priority.iter_mut().enumerate().take(row + columns.end).skip(row + columns.start) {
                    if self.on_rim(i) {
                        let new = self.priority(i);
                        if new.to_bits() != queued.to_bits() {
                            *queued = new;
                            queue.push((new.to_bits(), Reverse(i)));
                        }
                    }
                }
            }
        }
    }

    /// Each hole pixel becomes the weighted mean of the patches that were laid over it.
    fn mix(&mut self) {
        for (value, &(sum, total)) in self.picture.value.iter_mut().zip(&self.mixed) {
            if total > 0.0 {
                *value = sum.map(|c| c / total);
            }
        }
    }

    /// Take away the seam: along the rim the patches say something else than what is there, and
    /// that difference, spread smoothly over the hole, is added to the fill.
    fn blend(&mut self) {
        let picture = &mut self.picture;
        let mut difference = smooth::Plane::new(picture.width, picture.height);
        for (i, &(sum, n)) in self.said.iter().enumerate() {
            if picture.hole[i] {
                difference.open(i);
            } else if n > 0.0 {
                // a seam is a small difference; a large one is something bright or dark that happens to
                // touch the rim, and must not spread
                difference.pin(i, std::array::from_fn(|c| {
                    let said = sum[c] / n;
                    let most = 0.25 * said.abs().min(picture.value[i][c].abs()) + 0.05;
                    (picture.value[i][c] - said).clamp(-most, most)
                }));
            }
        }
        for (i, add) in difference.solve().into_iter().enumerate() {
            if picture.hole[i] {
                let v: [f32; 4] = std::array::from_fn(|c| (picture.value[i][c] + add[c]).max(0.0));
                picture.value[i] = [v[0], v[1], v[2], v[3].min(1.0)];
            }
        }
    }
}

/// The values of `picture` with its hole filled; `None` when no patch is free of the hole.
pub(super) fn fill(picture: Picture) -> Option<Vec<[f32; 4]>> {
    let sources = Sources::of(&picture);
    if !sources.any() {
        return None;
    }
    let mut filling = Filling::new(picture, sources);
    filling.run();
    filling.mix();
    filling.blend();
    Some(filling.picture.value)
}
