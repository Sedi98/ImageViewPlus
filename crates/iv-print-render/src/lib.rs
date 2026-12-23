//! A planned sheet as pixels: opaque 8-bit sRGB. The preview, the PDF and the printer all take
//! their pages from here.

mod caption;

use std::thread;

use iv_core::{Error, PixelBuffer, PixelFormat, Result, fits};
use iv_print::{Cell, Plan, Rect};
use iv_tools::resize::{Resample, resize};

/// Pixel edges, right and bottom not included.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Span {
    /// Edges are rounded one by one, so neighbours neither overlap nor leave a seam.
    fn of(r: Rect, scale: f32) -> Self {
        let edge = |v: f32| (v * scale).round() as i64;
        let (x0, y0) = (edge(r.x), edge(r.y));
        Self { x0, y0, x1: edge(r.x + r.w).max(x0 + 1), y1: edge(r.y + r.h).max(y0 + 1) }
    }

    fn within(self, o: Self) -> Self {
        Self { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }

    fn width(self) -> u32 {
        (self.x1 - self.x0).max(0) as u32
    }

    fn height(self) -> u32 {
        (self.y1 - self.y0).max(0) as u32
    }
}

/// What a print is made from: a part of the (turned) picture at a size. Equal for equal cells.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tile {
    crop: (u32, u32, u32, u32),
    size: (u32, u32),
    turned: bool,
}

/// What was cut from the picture: the crop, whether turned, and the reduction.
type Part = ((u32, u32, u32, u32), bool, u32);

struct Canvas {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Canvas {
    fn all(&self) -> Span {
        Span { x0: 0, y0: 0, x1: self.width.into(), y1: self.height.into() }
    }

    /// Copy opaque RGBA rows of `width` pixels to `(x, y)`; what hangs over an edge is left out.
    fn blit(&mut self, pixels: &[u8], width: u32, x: i64, y: i64) {
        if width == 0 {
            return;
        }
        for (row, from) in pixels.chunks_exact(width as usize * 4).enumerate() {
            let at = Span { x0: x, y0: y + row as i64, x1: x + i64::from(width), y1: y + row as i64 + 1 }.within(self.all());
            if at.width() == 0 || at.height() == 0 {
                continue;
            }
            let start = (at.y0 as usize * self.width as usize + at.x0 as usize) * 4;
            let skip = (at.x0 - x) as usize * 4;
            let len = at.width() as usize * 4;
            self.data[start..start + len].copy_from_slice(&from[skip..skip + len]);
        }
    }
}

/// BT.709 luma of the encoded values.
fn luma([r, g, b]: [u8; 3]) -> u8 {
    ((2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b) + 5000) / 10000) as u8
}

/// How many source pixels a side are averaged into one before the real resize, which is left at
/// least twice the size it has to make. A large picture on small prints would else take seconds.
fn reduction(tile: Tile) -> u32 {
    let (_, _, width, height) = tile.crop;
    (width / tile.size.0.max(1) / 2).min(height / tile.size.1.max(1) / 2).max(1)
}

/// The wanted part of the picture, turned a quarter clockwise if asked, laid on white and averaged
/// over blocks of `by` x `by` pixels.
fn cut(image: &PixelBuffer, tile: Tile, grayscale: bool, by: u32) -> Result<PixelBuffer> {
    let (x0, y0, width, height) = tile.crop;
    let (iw, ih) = (image.width() as usize, image.height() as usize);
    let source = image.data().as_chunks::<4>().0;
    let (out_width, out_height) = (width.div_ceil(by), height.div_ceil(by));
    let mut data = vec![0; out_width as usize * out_height as usize * 4];
    let row = out_width as usize * 4;
    let threads = thread::available_parallelism().map_or(1, |n| n.get());
    let rows = (out_height as usize).div_ceil(threads).max(1);
    thread::scope(|scope| {
        for (i, chunk) in data.chunks_mut(rows * row).enumerate() {
            scope.spawn(move || {
                for (j, line) in chunk.chunks_exact_mut(row).enumerate() {
                    let top = y0 + (i * rows + j) as u32 * by;
                    for (k, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let left = x0 + k as u32 * by;
                        let (mut sum, mut count) = ([0u64; 3], 0u64);
                        for v in top as usize..(top + by).min(y0 + height) as usize {
                            for u in left as usize..(left + by).min(x0 + width) as usize {
                                let at = if tile.turned { (ih - 1 - u) * iw + v } else { v * iw + u };
                                let [r, g, b, a] = source[at];
                                for (sum, c) in sum.iter_mut().zip([r, g, b]) {
                                    *sum += u64::from((u32::from(c) * u32::from(a) + 255 * u32::from(255 - a) + 127) / 255);
                                }
                                count += 1;
                            }
                        }
                        let mut rgb = sum.map(|c| ((c + count / 2) / count) as u8);
                        if grayscale {
                            rgb = [luma(rgb); 3];
                        }
                        *out = [rgb[0], rgb[1], rgb[2], 255];
                    }
                }
            });
        }
    });
    PixelBuffer::new(out_width, out_height, PixelFormat::Rgba8, data)
}

/// The tile a cell shows and where its top left corner goes; `None` when nothing is visible.
fn tile_of(cell: &Cell, image: (u32, u32), scale: f32, canvas: Span) -> Option<(Tile, i64, i64)> {
    let picture = Span::of(cell.picture, scale);
    let seen = Span::of(cell.clip, scale).within(picture).within(canvas);
    if seen.width() == 0 || seen.height() == 0 {
        return None;
    }
    let (w, h) = if cell.turned { (image.1, image.0) } else { image };
    // the source pixels under `from..to` of a picture `whole` pixels wide
    let part = |from: i64, to: i64, whole: u32, source: u32| {
        let ratio = f64::from(source) / f64::from(whole);
        let first = ((from as f64 * ratio).floor() as u32).min(source - 1);
        let last = ((to as f64 * ratio).ceil() as u32).clamp(first + 1, source);
        (first, last - first)
    };
    let (x, width) = part(seen.x0 - picture.x0, seen.x1 - picture.x0, picture.width(), w);
    let (y, height) = part(seen.y0 - picture.y0, seen.y1 - picture.y0, picture.height(), h);
    let tile = Tile { crop: (x, y, width, height), size: (seen.width(), seen.height()), turned: cell.turned };
    Some((tile, seen.x0, seen.y0))
}

/// Sheet number `sheet` of the plan at `dpi` pixels to the inch.
pub fn render_sheet(plan: &Plan, sheet: usize, image: &PixelBuffer, name: &str, dpi: f32) -> Result<PixelBuffer> {
    if image.format() != PixelFormat::Rgba8 {
        return Err(Error::Other("only 8-bit pictures can be printed".into()));
    }
    let cells = &plan.sheets.get(sheet).ok_or_else(|| Error::Other("there is no such sheet".into()))?.cells;
    let scale = dpi / 72.0;
    let (width, height) = ((plan.page.0 * scale).round(), (plan.page.1 * scale).round());
    // `as` saturates, so sides past `u32` still fail `fits`
    if !(width >= 1.0 && height >= 1.0 && fits(width as u32, height as u32, PixelFormat::Rgba8)) {
        return Err(Error::Other("the sheet is too large to draw".into()));
    }
    let (width, height) = (width as u32, height as u32);
    let mut canvas = Canvas { width, height, data: vec![255; width as usize * height as usize * 4] };
    // rounding makes equal cells differ by a pixel: a few sizes take turns across a sheet
    let mut tiles: Vec<(Tile, PixelBuffer)> = Vec::new();
    // the sizes are made from the same few cut parts
    let mut parts: Vec<(Part, PixelBuffer)> = Vec::new();
    let mut band: Option<((u32, u32), Vec<u8>)> = None;
    for cell in cells {
        if let Some((tile, x, y)) = tile_of(cell, (image.width(), image.height()), scale, canvas.all()) {
            let at = match tiles.iter().position(|(made, _)| *made == tile) {
                Some(at) => at,
                None => {
                    let key = (tile.crop, tile.turned, reduction(tile));
                    let from = match parts.iter().position(|(made, _)| *made == key) {
                        Some(from) => from,
                        None => {
                            parts.push((key, cut(image, tile, plan.grayscale, key.2)?));
                            parts.len() - 1
                        }
                    };
                    let part = &parts[from].1;
                    let shrinks = tile.size.0 < part.width() || tile.size.1 < part.height();
                    let filter = if shrinks { Resample::Lanczos3 } else { Resample::Bilinear };
                    let sized = if tile.size == (part.width(), part.height()) {
                        PixelBuffer::new(part.width(), part.height(), PixelFormat::Rgba8, part.data().to_vec())?
                    } else {
                        resize(part, tile.size.0, tile.size.1, filter)?
                    };
                    tiles.push((tile, sized));
                    tiles.len() - 1
                }
            };
            let pixels = &tiles[at].1;
            canvas.blit(pixels.data(), pixels.width(), x, y);
        }
        let Some(rect) = cell.name_band else { continue };
        let at = Span::of(rect, scale);
        let size = (at.width(), at.height());
        // every band of a sheet says the same
        if band.as_ref().is_none_or(|(made, _)| *made != size) {
            band = caption::band(name, rect.w, rect.h, size, scale)?.map(|drawn| {
                let mut pixels = drawn.data().to_vec();
                if plan.grayscale {
                    for p in pixels.as_chunks_mut::<4>().0 {
                        let grey = luma([p[0], p[1], p[2]]);
                        *p = [grey, grey, grey, p[3]];
                    }
                }
                (size, pixels)
            });
        }
        if let Some((_, pixels)) = &band {
            canvas.blit(pixels, size.0, at.x0, at.y0);
        }
    }
    PixelBuffer::new(width, height, PixelFormat::Rgba8, canvas.data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iv_print::{Layout, Margins, Orientation, PrintSettings, Scaling, plan};

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> PixelBuffer {
        PixelBuffer::new(w, h, PixelFormat::Rgba8, rgba.repeat((w * h) as usize)).unwrap()
    }

    fn at(sheet: &PixelBuffer, x: u32, y: u32) -> [u8; 4] {
        sheet.data().as_chunks::<4>().0[(y * sheet.width() + x) as usize]
    }

    /// Upright A4 at 72 dpi: a pixel is a point.
    fn draw(settings: PrintSettings, image: &PixelBuffer) -> PixelBuffer {
        let settings = PrintSettings { orientation: Orientation::Portrait, ..settings };
        let plan = plan(&settings, (image.width(), image.height())).unwrap();
        render_sheet(&plan, 0, image, "name.png", 72.0).unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];

    #[test]
    fn the_picture_is_centred_inside_white_margins() {
        let sheet = draw(PrintSettings::default(), &solid(100, 100, RED));
        assert_eq!((sheet.width(), sheet.height()), (595, 842));
        // margins of 36 pt leave a 523 pt square in the middle
        let (top, bottom) = ((842 - 523) / 2, (842 + 523) / 2);
        for (x, y, want) in [(297, 421, RED), (38, 421, RED), (556, 421, RED), (34, 421, WHITE), (560, 421, WHITE),
            (297, top + 2, RED), (297, top - 2, WHITE), (297, bottom - 2, RED), (297, bottom + 2, WHITE)] {
            assert_eq!(at(&sheet, x, y), want, "({x}, {y})");
        }
    }

    #[test]
    fn transparency_shows_white_and_black_and_white_is_luma() {
        let settings = PrintSettings { margins: Margins::None, scaling: Scaling::Fill, ..Default::default() };
        let clear = draw(settings.clone(), &solid(4, 4, [200, 10, 10, 0]));
        assert!(clear.data().iter().all(|&b| b == 255));
        let half = draw(settings.clone(), &solid(4, 4, [0, 0, 0, 128]));
        assert_eq!(at(&half, 100, 100), [127, 127, 127, 255]);
        let grey = draw(PrintSettings { grayscale: true, ..settings }, &solid(4, 4, RED));
        assert_eq!(at(&grey, 100, 100), [54, 54, 54, 255]);
    }

    #[test]
    fn a_turned_picture_has_its_left_end_on_top() {
        // left half red, right half blue
        let data: Vec<u8> = (0..20 * 10).flat_map(|i| if i % 20 < 10 { RED } else { [0, 0, 255, 255] }).collect();
        let image = PixelBuffer::new(20, 10, PixelFormat::Rgba8, data).unwrap();
        let sheet = draw(PrintSettings { margins: Margins::None, scaling: Scaling::Fill, ..Default::default() }, &image);
        assert_eq!(at(&sheet, 297, 100), RED);
        assert_eq!(at(&sheet, 297, 740), [0, 0, 255, 255]);
    }

    #[test]
    fn actual_size_of_a_large_picture_keeps_only_its_middle() {
        let data: Vec<u8> = (0..2000u32 * 2000)
            .flat_map(|i| if (900..1100).contains(&(i % 2000)) && (900..1100).contains(&(i / 2000)) { RED } else { WHITE })
            .collect();
        let image = PixelBuffer::new(2000, 2000, PixelFormat::Rgba8, data).unwrap();
        let sheet = draw(PrintSettings { scaling: Scaling::ActualSize, ..Default::default() }, &image);
        // 200 px are 150 pt
        assert_eq!(at(&sheet, 297, 421), RED);
        assert_eq!(at(&sheet, 297 + 72, 421), RED);
        assert_eq!(at(&sheet, 297 + 79, 421), WHITE);
        assert_eq!(at(&sheet, 20, 421), WHITE);
    }

    #[test]
    fn the_name_is_drawn_in_its_band() {
        let settings = PrintSettings { file_names: true, layout: Layout::Four, copies: 4, orientation: Orientation::Portrait, ..Default::default() };
        let image = solid(10, 10, RED);
        let plan = plan(&settings, (10, 10)).unwrap();
        let sheet = render_sheet(&plan, 0, &image, "name.png", 72.0).unwrap();
        for cell in &plan.sheets[0].cells {
            let band = cell.name_band.unwrap();
            let inked = (band.y.ceil() as u32..(band.y + band.h) as u32)
                .flat_map(|y| (band.x.ceil() as u32..(band.x + band.w) as u32).map(move |x| (x, y)))
                .filter(|&(x, y)| at(&sheet, x, y)[0] < 200)
                .count();
            assert!(inked > 10, "{inked}");
        }
    }

    #[test]
    fn a_much_shrunk_picture_is_averaged_not_sampled() {
        // one pixel wide stripes, far finer than the print
        let data: Vec<u8> = (0..4000 * 4000).flat_map(|i| if i % 2 == 0 { [0, 0, 0, 255] } else { WHITE }).collect();
        let image = PixelBuffer::new(4000, 4000, PixelFormat::Rgba8, data).unwrap();
        let sheet = draw(PrintSettings { margins: Margins::None, ..Default::default() }, &image);
        for x in [100, 101, 300, 500] {
            assert!((126..=129).contains(&at(&sheet, x, 421)[0]), "{:?}", at(&sheet, x, 421));
        }
    }

    #[test]
    fn what_cannot_be_drawn_is_an_error() {
        let plan = plan(&PrintSettings::default(), (1, 1)).unwrap();
        let float = PixelBuffer::new(1, 1, PixelFormat::Rgba32F, vec![0; 16]).unwrap();
        assert!(render_sheet(&plan, 0, &float, "", 72.0).is_err());
        let image = solid(1, 1, RED);
        assert!(render_sheet(&plan, 1, &image, "", 72.0).is_err());
        assert!(render_sheet(&plan, 0, &image, "", 100_000.0).is_err());
    }
}
