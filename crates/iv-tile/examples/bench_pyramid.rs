//! Wall-clock timing of the first mip levels: `cargo run --release -p iv-tile --example bench_pyramid -- 10000 10000`.
use iv_core::{PixelBuffer, PixelFormat};
use iv_tile::Pyramid;
use std::{sync::Arc, time::Instant};

fn main() {
    let args: Vec<u32> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let (w, h) = (args.first().copied().unwrap_or(4000), args.get(1).copied().unwrap_or(4000));
    for format in [PixelFormat::Rgba8, PixelFormat::Rgba16F] {
        let data = (0..w as usize * h as usize * format.bytes_per_pixel()).map(|i| (i * 31 % 251) as u8).collect();
        let base = Arc::new(PixelBuffer::new(w, h, format, data).unwrap());
        let mut pyramid = Pyramid::new(base.clone(), 6);
        let t = Instant::now();
        pyramid.level(1);
        let l1 = t.elapsed();
        pyramid.level(5);
        println!("{format:?} {w}x{h}: level1 {l1:?}, levels1-5 {:?}", t.elapsed());
        let checksum: u64 = pyramid.level(3).data().iter().map(|&b| b as u64).sum();
        println!("  level3 checksum {checksum}");
    }
}
