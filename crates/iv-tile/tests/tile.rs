use iv_core::{PixelBuffer, PixelFormat};
use iv_tile::{BackgroundPyramid, GUTTER, Pyramid, TileCache, TileGrid, TileKey, extract_tile};
use iv_view::Rect;
use std::sync::Arc;

fn key(level: u32, tx: u32, ty: u32) -> TileKey {
    TileKey { level, tx, ty }
}

fn gradient(w: u32, h: u32) -> PixelBuffer {
    let mut d = Vec::new();
    for y in 0..h {
        for x in 0..w {
            d.extend_from_slice(&[(x % 251) as u8, (y % 251) as u8, ((x + y) % 251) as u8, 255]);
        }
    }
    PixelBuffer::new(w, h, PixelFormat::Rgba8, d).unwrap()
}

#[test]
fn level_sizes_round_up_and_stop_at_one_texel() {
    let g = TileGrid::new(1000, 300, 256);
    assert_eq!(g.level_count(), 10); // 1000 -> 1 needs 9 halvings
    assert_eq!(g.level_size(0), (1000, 300));
    assert_eq!(g.level_size(1), (500, 150));
    assert_eq!(g.level_size(3), (125, 38)); // 300/8 = 37.5 rounds up
    assert_eq!(g.level_size(9), (2, 1));
    assert_eq!(g.tiles(0), (4, 2));
    assert_eq!(TileGrid::new(1, 1, 512).level_count(), 1);
}

#[test]
fn edge_tiles_are_smaller_and_outside_keys_do_not_exist() {
    let g = TileGrid::new(1000, 300, 256);
    assert_eq!(g.tile_rect(key(0, 0, 0)), Some((0, 0, 256, 256)));
    assert_eq!(g.tile_rect(key(0, 3, 1)), Some((768, 256, 232, 44)));
    assert_eq!(g.tile_rect(key(0, 4, 0)), None);
    assert_eq!(g.tile_rect(key(0, 0, 2)), None);
    assert_eq!(g.tile_rect(key(10, 0, 0)), None);
}

#[test]
fn level_follows_the_scale_at_exact_powers_of_two() {
    let g = TileGrid::new(4096, 4096, 512);
    for (scale, level) in [(1.0, 0), (2.0, 0), (0.99, 0), (0.5, 1), (0.51, 0), (0.26, 1), (0.25, 2), (1.0 / 32.0, 5), (1e-9, 12), (0.0, 0), (f64::NAN, 0)] {
        assert_eq!(g.level_for_scale(scale), level, "scale {scale}");
    }
}

#[test]
fn plan_at_one_to_one_places_tiles_edge_to_edge() {
    let g = TileGrid::new(1000, 300, 256);
    let plan = g.plan(Rect::new(0.0, 0.0, 1000.0, 300.0), Rect::new(0.0, 0.0, 1000.0, 300.0), 0);
    assert_eq!(plan.len(), 8);
    // dest areas tile the image exactly: no gaps, no overlap
    let area: f64 = plan.iter().map(|d| d.dest.width * d.dest.height).sum();
    assert_eq!(area, 1000.0 * 300.0);
    let first = plan[0];
    assert_eq!(first.dest, Rect::new(0.0, 0.0, 256.0, 256.0));
    // uv skips the gutter: 1/258 .. 257/258
    assert_eq!(first.uv, [1.0 / 258.0, 1.0 / 258.0, 257.0 / 258.0, 257.0 / 258.0]);
}

#[test]
fn plan_clips_to_the_visible_region_and_scales_by_dest() {
    let g = TileGrid::new(1000, 300, 256);
    // src (200..300, 0..50) shown 4x bigger at (10, 20): spans tile columns 0 and 1
    let plan = g.plan(Rect::new(200.0, 0.0, 100.0, 50.0), Rect::new(10.0, 20.0, 400.0, 200.0), 0);
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].key, key(0, 0, 0));
    assert_eq!(plan[0].dest, Rect::new(10.0, 20.0, 224.0, 200.0)); // texels 200..256
    assert_eq!(plan[1].key, key(0, 1, 0));
    assert_eq!(plan[1].dest, Rect::new(234.0, 20.0, 176.0, 200.0)); // texels 256..300
    assert_eq!(plan[0].dest.right(), plan[1].dest.x);
    // uv of the clipped part of tile 0: texels 200..256 of 256 (+gutter)
    assert_eq!(plan[0].uv[0], (1.0 + 200.0) / 258.0);
    assert_eq!(plan[0].uv[2], 257.0 / 258.0);
}

#[test]
fn plan_on_a_coarser_level_uses_that_levels_texels() {
    let g = TileGrid::new(1024, 1024, 256);
    let plan = g.plan(Rect::new(0.0, 0.0, 1024.0, 1024.0), Rect::new(0.0, 0.0, 256.0, 256.0), 2);
    assert_eq!(plan.len(), 1); // level 2 is 256x256: one tile
    assert_eq!(plan[0].key, key(2, 0, 0));
    assert_eq!(plan[0].dest, Rect::new(0.0, 0.0, 256.0, 256.0));
}

#[test]
fn plan_ignores_empty_and_out_of_image_regions() {
    let g = TileGrid::new(100, 100, 64);
    assert!(g.plan(Rect::new(0.0, 0.0, 0.0, 10.0), Rect::new(0.0, 0.0, 10.0, 10.0), 0).is_empty());
    assert!(g.plan(Rect::new(0.0, 0.0, 10.0, 10.0), Rect::new(0.0, 0.0, 0.0, 10.0), 0).is_empty());
    assert!(g.plan(Rect::new(500.0, 500.0, 10.0, 10.0), Rect::new(0.0, 0.0, 10.0, 10.0), 0).is_empty());
    assert!(g.plan(Rect::new(-50.0, 0.0, 10.0, 10.0), Rect::new(0.0, 0.0, 10.0, 10.0), 0).is_empty());
}

#[test]
fn extract_pads_with_neighbours_and_replicates_the_border() {
    let img = gradient(10, 6);
    let g = TileGrid::new(10, 6, 4);
    let at = |t: &iv_tile::TileData, x: u32, y: u32| -> [u8; 4] {
        let i = ((y * t.width + x) * 4) as usize;
        t.data[i..i + 4].try_into().unwrap()
    };
    let px = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 10 + x) * 4) as usize;
        img.data()[i..i + 4].try_into().unwrap()
    };
    // interior tile (1, 0): content x 4..8, y 0..4
    let t = extract_tile(&img, key(0, 1, 0), &g).unwrap();
    assert_eq!((t.width, t.height), (4 + 2 * GUTTER, 4 + 2 * GUTTER));
    assert_eq!(at(&t, 1, 1), px(4, 0)); // first content texel
    assert_eq!(at(&t, 0, 1), px(3, 0)); // left gutter = neighbour tile's texel
    assert_eq!(at(&t, 5, 1), px(8, 0)); // right gutter
    assert_eq!(at(&t, 1, 0), px(4, 0)); // top gutter at the image border repeats row 0
    assert_eq!(at(&t, 1, 5), px(4, 4)); // bottom gutter = next tile row
    // corner tile (2, 1): content x 8..10, y 4..6, clipped at the right/bottom border
    let c = extract_tile(&img, key(0, 2, 1), &g).unwrap();
    assert_eq!((c.width, c.height), (4, 4));
    assert_eq!(at(&c, 3, 3), px(9, 5)); // right/bottom gutter repeats the corner
    assert_eq!(at(&c, 0, 0), px(7, 3));
}

#[test]
fn extract_rejects_a_level_of_the_wrong_size() {
    let g = TileGrid::new(10, 6, 4);
    assert!(extract_tile(&gradient(10, 6), key(1, 0, 0), &g).is_none());
    assert!(extract_tile(&gradient(10, 6), key(0, 9, 0), &g).is_none());
}

#[test]
fn pyramid_averages_boxes_and_builds_lazily() {
    // 4x2: left half black, right half white -> level 1 is (black, white) per 2x2 box
    let (k, w) = ([0, 0, 0, 255], [255, 255, 255, 255]);
    let data = [k, k, w, w, k, k, w, w].concat();
    let base = Arc::new(PixelBuffer::new(4, 2, PixelFormat::Rgba8, data).unwrap());
    let grid = TileGrid::new(4, 2, 4);
    let mut p = Pyramid::new(base, grid.level_count());
    assert_eq!(p.built(), 0);
    assert_eq!(p.level(0).width(), 4);
    assert_eq!(p.built(), 0);
    let l2 = p.level(2);
    assert_eq!((l2.width(), l2.height()), (1, 1));
    assert_eq!(l2.data(), [128, 128, 128, 255]); // 127.5 rounds up
    assert_eq!(p.built(), 2);
    assert_eq!(p.level(99).width(), 1); // clamps to the last level
}

#[test]
fn pyramid_does_not_bleed_colour_from_transparent_texels() {
    // red opaque + a transparent texel that carries green: result stays red at half alpha
    let data = vec![255, 0, 0, 255, 0, 255, 0, 0];
    let base = Arc::new(PixelBuffer::new(2, 1, PixelFormat::Rgba8, data).unwrap());
    let mut p = Pyramid::new(base, 2);
    assert_eq!(p.level(1).data(), [255, 0, 0, 128]);
}

#[test]
fn pyramid_odd_edges_replicate_and_half_floats_average() {
    let base = Arc::new(gradient(5, 3));
    let mut p = Pyramid::new(base, TileGrid::new(5, 3, 8).level_count());
    assert_eq!((p.level(1).width(), p.level(1).height()), (3, 2));
    // half float: 1.0 and 0.0 average to 0.5 (0x3800)
    let h = |v: u16| v.to_le_bytes();
    let mut d = Vec::new();
    for v in [0x3C00u16, 0, 0, 0x3C00, 0, 0, 0, 0x3C00] {
        d.extend_from_slice(&h(v));
    }
    let base = Arc::new(PixelBuffer::new(2, 1, PixelFormat::Rgba16F, d).unwrap());
    let mut p = Pyramid::new(base, 2);
    let out = p.level(1).data().to_vec();
    assert_eq!(u16::from_le_bytes([out[0], out[1]]), 0x3800);
    assert_eq!(u16::from_le_bytes([out[6], out[7]]), 0x3C00);
}

#[test]
fn cache_evicts_least_recently_used_over_budget() {
    let mut c = TileCache::new(100);
    c.begin_frame();
    c.insert(key(0, 0, 0), "a", 40);
    c.insert(key(0, 1, 0), "b", 40);
    c.begin_frame();
    assert!(c.touch(&key(0, 0, 0))); // a is now newer than b
    c.insert(key(0, 2, 0), "c", 40); // 120 > 100: b (oldest, earlier frame) goes
    assert!(c.contains(&key(0, 0, 0)) && c.contains(&key(0, 2, 0)));
    assert!(!c.contains(&key(0, 1, 0)));
    assert_eq!(c.used_bytes(), 80);
    assert_eq!(c.get(&key(0, 2, 0)), Some(&"c"));
}

#[test]
fn cache_never_evicts_the_current_frame_and_shrinks_next_frame() {
    let mut c = TileCache::new(50);
    c.begin_frame();
    for x in 0..3 {
        c.insert(key(0, x, 0), x, 30);
    }
    assert_eq!((c.len(), c.used_bytes()), (3, 90)); // over budget, all in use
    c.begin_frame();
    assert!(c.touch(&key(0, 2, 0)));
    c.trim();
    assert_eq!((c.len(), c.used_bytes()), (1, 30));
    assert!(c.contains(&key(0, 2, 0)));
}

#[test]
fn cache_replacing_a_key_adjusts_bytes_and_a_zero_budget_keeps_only_the_frame() {
    let mut c = TileCache::new(0);
    c.begin_frame();
    c.insert(key(0, 0, 0), 1, 10);
    c.insert(key(0, 0, 0), 2, 25);
    assert_eq!((c.len(), c.used_bytes()), (1, 25));
    c.begin_frame();
    c.trim();
    assert!(c.is_empty());
    assert_eq!(c.used_bytes(), 0);
}

#[test]
fn background_pyramid_matches_the_lazy_one_and_never_returns_a_coarser_level_than_asked() {
    let base = Arc::new(gradient(300, 170));
    let count = TileGrid::new(300, 170, 64).level_count();
    let mut lazy = Pyramid::new(base.clone(), count);
    let mut bg = BackgroundPyramid::spawn(base.clone(), count);
    // whatever is ready right now is a real level no coarser than asked
    let (level, pixels) = bg.best(count - 1);
    assert!(level < count);
    assert_eq!(pixels.data(), lazy.level(level).data());
    assert_eq!(bg.best(0).0, 0, "level 0 is always the source");
    bg.wait();
    assert!(bg.is_complete());
    for n in 0..count {
        let (got, pixels) = bg.best(n);
        assert_eq!(got, n);
        assert_eq!(pixels.data(), lazy.level(n).data(), "level {n}");
    }
    assert_eq!(bg.best(99).0, count - 1, "asking past the end clamps");
}

#[test]
fn retain_drops_the_refused_tiles_and_their_bytes() {
    let mut cache = iv_tile::TileCache::new(1000);
    let key = |level| iv_tile::TileKey { level, tx: 0, ty: 0 };
    cache.insert(key(0), 'a', 30);
    cache.insert(key(1), 'b', 20);
    cache.insert(key(2), 'c', 10);
    cache.retain(|k| k.level >= 1);
    assert_eq!((cache.len(), cache.used_bytes()), (2, 30));
    assert!(!cache.contains(&key(0)));
}

/// The definition: every texel of the tile and its gutter is the nearest one inside the level.
fn texel_by_texel(level: &iv_core::PixelBuffer, key: iv_tile::TileKey, grid: &iv_tile::TileGrid) -> Vec<u8> {
    let (x0, y0, w, h) = grid.tile_rect(key).unwrap();
    let bpp = level.format().bytes_per_pixel();
    let g = i64::from(iv_tile::GUTTER);
    let (lw, lh) = (i64::from(level.width()), i64::from(level.height()));
    let mut out = Vec::new();
    for j in 0..i64::from(h) + 2 * g {
        let y = (i64::from(y0) - g + j).clamp(0, lh - 1);
        for i in 0..i64::from(w) + 2 * g {
            let x = (i64::from(x0) - g + i).clamp(0, lw - 1);
            let at = (y * lw + x) as usize * bpp;
            out.extend_from_slice(&level.data()[at..at + bpp]);
        }
    }
    out
}

#[test]
fn every_tile_equals_the_texel_by_texel_definition() {
    use iv_core::{PixelBuffer, PixelFormat};
    for (w, h, tile) in [(1u32, 1u32, 4u32), (7, 5, 1), (9, 9, 4), (511, 3, 512), (512, 512, 512), (513, 2, 512), (1025, 7, 512), (33, 17, 8)] {
        for format in [PixelFormat::Rgba8, PixelFormat::Rgba16F] {
            let grid = iv_tile::TileGrid::new(w, h, tile);
            for level in 0..grid.level_count().min(2) {
                let (lw, lh) = grid.level_size(level);
                let data = (0..lw as usize * lh as usize * format.bytes_per_pixel()).map(|i| (i * 31 % 251) as u8).collect();
                let pixels = PixelBuffer::new(lw, lh, format, data).unwrap();
                let (nx, ny) = grid.tiles(level);
                for ty in 0..ny {
                    for tx in 0..nx {
                        let key = iv_tile::TileKey { level, tx, ty };
                        let made = iv_tile::extract_tile(&pixels, key, &grid).unwrap();
                        assert!(made.data == texel_by_texel(&pixels, key, &grid), "{w}x{h}/{tile} {format:?} {key:?}");
                    }
                }
            }
        }
    }
}
