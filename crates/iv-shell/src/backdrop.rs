use iv_view::Rect;

/// What shows behind transparent pixels of the image, and around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    /// Fill outside the image.
    pub background: [u8; 3],
    /// The two checkerboard greys behind the image, `light` on the square at the image's corner.
    pub light: [u8; 3],
    pub dark: [u8; 3],
    /// Square edge in logical pixels.
    pub cell: f64,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            background: [0, 0, 0],
            light: [255, 255, 255],
            dark: [204, 204, 204],
            cell: 8.0,
        }
    }
}

impl Backdrop {
    /// From the user's settings: with the checkerboard off both squares take the background colour.
    /// `theme` is that colour unless the user chose one.
    pub fn from_config(config: &iv_config::Config, theme: [u8; 3]) -> Self {
        let base = Self::default();
        let background = config.background.unwrap_or(theme);
        if config.show_checkerboard {
            Self { background, ..base }
        } else {
            Self { background, light: background, dark: background, ..base }
        }
    }
}

/// Composite premultiplied `rgba` (cleared to transparent, image blended on top) over the
/// backdrop and make it opaque. `dest` is the image's rectangle in device pixels; the
/// checkerboard is anchored at its corner so it does not slide against the image when resized.
#[cfg(test)]
fn composite(rgba: &mut [u8], width: u32, dest: Rect, scale: f64, backdrop: &Backdrop) {
    in_bands(rgba, width, dest, scale, backdrop, false);
}

/// [`composite`], leaving the frame in BGRA order in the same pass.
pub fn composite_to_bgra(rgba: &mut [u8], width: u32, dest: Rect, scale: f64, backdrop: &Backdrop) {
    in_bands(rgba, width, dest, scale, backdrop, true);
}

/// Below this many pixels a thread costs more than it saves.
const PARALLEL_MIN_PIXELS: usize = 1 << 19;

/// What a column of the frame lies over.
#[derive(Clone, Copy)]
enum Column {
    Outside,
    /// Inside the image, in an even or odd checker square.
    Square(bool),
}

fn in_bands(rgba: &mut [u8], width: u32, dest: Rect, scale: f64, backdrop: &Backdrop, bgra: bool) {
    let cell = (backdrop.cell * scale).max(1.0);
    let width = width as usize;
    if width == 0 || rgba.is_empty() {
        return;
    }
    let odd = |at: f64, from: f64| ((at - from) / cell) as i64 % 2 != 0;
    // the same for every row, so it is worked out once
    let columns: Vec<Column> = (0..width)
        .map(|x| {
            let x = x as f64 + 0.5;
            if x >= dest.x && x < dest.x + dest.width { Column::Square(odd(x, dest.x)) } else { Column::Outside }
        })
        .collect();
    let rows = |first: usize, band: &mut [u8]| {
        for (r, row) in band.chunks_mut(width * 4).enumerate() {
            let y = (first + r) as f64 + 0.5;
            let row_odd = (y >= dest.y && y < dest.y + dest.height).then(|| odd(y, dest.y));
            for (px, column) in row.as_chunks_mut::<4>().0.iter_mut().zip(&columns) {
                // an opaque pixel hides whatever is under it
                if px[3] != 255 {
                    let under = match (row_odd, column) {
                        (Some(a), Column::Square(b)) if a == *b => backdrop.light,
                        (Some(_), Column::Square(_)) => backdrop.dark,
                        _ => backdrop.background,
                    };
                    let keep = 255 - u32::from(px[3]);
                    for c in 0..3 {
                        px[c] = (u32::from(px[c]) + (u32::from(under[c]) * keep + 127) / 255).min(255) as u8;
                    }
                    px[3] = 255;
                }
                if bgra {
                    px.swap(0, 2);
                }
            }
        }
    };
    let pixels = rgba.len() / 4;
    let threads = if pixels < PARALLEL_MIN_PIXELS {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
    };
    if threads == 1 {
        return rows(0, rgba);
    }
    let band_rows = (pixels / width).div_ceil(threads);
    std::thread::scope(|scope| {
        for (i, band) in rgba.chunks_mut(band_rows * width * 4).enumerate() {
            let rows = &rows;
            scope.spawn(move || rows(i * band_rows, band));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Backdrop = Backdrop {
        background: [10, 20, 30],
        light: [200, 200, 200],
        dark: [100, 100, 100],
        cell: 2.0,
    };

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(x, y, w, h)
    }

    fn px(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        buf[(y * w + x) * 4..][..4].try_into().unwrap()
    }

    #[test]
    fn config_switches_the_checkerboard_off() {
        let mut c = iv_config::Config { background: Some([1, 2, 3]), ..Default::default() };
        let on = Backdrop::from_config(&c, [9, 9, 9]);
        assert_eq!((on.background, on.light), ([1, 2, 3], Backdrop::default().light));
        c.show_checkerboard = false;
        let off = Backdrop::from_config(&c, [9, 9, 9]);
        assert_eq!((off.light, off.dark), ([1, 2, 3], [1, 2, 3]));
    }

    #[test]
    fn transparent_pixels_show_the_checker_inside_and_background_outside() {
        let mut buf = vec![0u8; 8 * 4 * 4];
        composite(&mut buf, 8, rect(2.0, 0.0, 4.0, 4.0), 1.0, &B);
        assert_eq!(px(&buf, 8, 0, 0), [10, 20, 30, 255], "left of the image");
        assert_eq!(
            px(&buf, 8, 2, 0),
            [200, 200, 200, 255],
            "first light cell at the corner"
        );
        assert_eq!(px(&buf, 8, 4, 0), [100, 100, 100, 255], "next cell is dark");
        assert_eq!(px(&buf, 8, 2, 2), [100, 100, 100, 255], "next row flips");
        assert_eq!(px(&buf, 8, 6, 0), [10, 20, 30, 255], "right of the image");
    }

    #[test]
    fn opaque_pixels_are_untouched() {
        let mut buf = [50, 60, 70, 255].repeat(4);
        composite(&mut buf, 2, rect(0.0, 0.0, 2.0, 2.0), 1.0, &B);
        assert_eq!(px(&buf, 2, 1, 1), [50, 60, 70, 255]);
    }

    #[test]
    fn half_transparent_premultiplied_pixels_blend_with_the_checker() {
        // premultiplied: straight red at 50% is (128, 0, 0, 128)
        let mut buf = [128, 0, 0, 128];
        composite(&mut buf, 1, rect(0.0, 0.0, 1.0, 1.0), 1.0, &B);
        let [r, g, _, a] = px(&buf, 1, 0, 0);
        assert_eq!(a, 255);
        assert_eq!(
            r,
            128 + 100,
            "red keeps its half, plus half of light grey 200"
        );
        assert_eq!(g, 100);
    }

    #[test]
    fn cell_size_follows_the_display_scale() {
        let mut buf = vec![0u8; 8 * 4];
        composite(&mut buf, 8, rect(0.0, 0.0, 8.0, 1.0), 2.0, &B); // 2 logical px = 4 device px
        assert_eq!(px(&buf, 8, 3, 0), [200, 200, 200, 255]);
        assert_eq!(px(&buf, 8, 4, 0), [100, 100, 100, 255]);
    }

    /// The definition, pixel by pixel, to hold the row-wise version to.
    fn by_the_book(rgba: &mut [u8], width: usize, dest: Rect, scale: f64, b: &Backdrop) {
        let cell = (b.cell * scale).max(1.0);
        for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i % width) as f64 + 0.5, (i / width) as f64 + 0.5);
            let inside = x >= dest.x && x < dest.x + dest.width && y >= dest.y && y < dest.y + dest.height;
            let under = if !inside {
                b.background
            } else if ((((x - dest.x) / cell) as i64) + (((y - dest.y) / cell) as i64)) % 2 == 0 {
                b.light
            } else {
                b.dark
            };
            let keep = 255 - u32::from(px[3]);
            for c in 0..3 {
                px[c] = (u32::from(px[c]) + (u32::from(under[c]) * keep + 127) / 255).min(255) as u8;
            }
            px[3] = 255;
        }
    }

    #[test]
    fn rows_in_parallel_match_the_pixel_by_pixel_definition() {
        let mut seed = 7u32;
        let mut noise = |n: usize| -> Vec<u8> {
            (0..n)
                .map(|i| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    // half the pixels opaque
                    if i % 4 == 3 && seed & 1 == 0 { 255 } else { (seed >> 16) as u8 }
                })
                .collect()
        };
        // one frame small enough for one thread, one that is split
        for (w, h) in [(37usize, 23usize), (1001, 601)] {
            for scale in [1.0, 1.25, 1.5] {
                for dest in [rect(-13.3, -7.7, 500.2, 311.1), rect(5.5, 9.25, w as f64, 17.0), rect(0.0, 0.0, 0.0, 0.0)] {
                    let source = noise(w * h * 4);
                    let mut expected = source.clone();
                    by_the_book(&mut expected, w, dest, scale, &B);
                    let mut rgba = source.clone();
                    composite(&mut rgba, w as u32, dest, scale, &B);
                    assert!(rgba == expected, "{w}x{h} at {scale} over {dest:?}");
                    let mut bgra = source;
                    composite_to_bgra(&mut bgra, w as u32, dest, scale, &B);
                    expected.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
                    assert!(bgra == expected, "bgra {w}x{h} at {scale} over {dest:?}");
                }
            }
        }
    }
}
