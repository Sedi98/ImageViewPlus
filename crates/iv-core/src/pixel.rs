//! Decoded pixels: straight alpha, row by row without padding, floats little endian.

use crate::{Error, Result};

/// The most one decoded picture may take. A 16384x8192 half-float panorama is 1 GiB.
pub const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba8,
    Rgba16F,
    Rgba32F,
}

impl PixelFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8 => 4,
            Self::Rgba16F => 8,
            Self::Rgba32F => 16,
        }
    }
}

/// Bytes of a `width` x `height` picture; `None` when that passes `u64`.
fn byte_len(width: u32, height: u32, format: PixelFormat) -> Option<u64> {
    (u64::from(width) * u64::from(height)).checked_mul(format.bytes_per_pixel() as u64)
}

/// Whether a picture of this size is within [`MAX_IMAGE_BYTES`].
pub fn fits(width: u32, height: u32, format: PixelFormat) -> bool {
    byte_len(width, height, format).is_some_and(|bytes| bytes <= MAX_IMAGE_BYTES)
}

/// A picture whose data length always matches its sides and format.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PixelBuffer {
    width: u32,
    height: u32,
    format: PixelFormat,
    data: Vec<u8>,
}

impl PixelBuffer {
    pub fn new(width: u32, height: u32, format: PixelFormat, data: Vec<u8>) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidBuffer(format!("{width}x{height} has no pixels")));
        }
        let wanted = byte_len(width, height, format)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| Error::InvalidBuffer(format!("{width}x{height} is too large")))?;
        if data.len() != wanted {
            return Err(Error::InvalidBuffer(format!("{width}x{height} needs {wanted} bytes, got {}", data.len())));
        }
        Ok(Self { width, height, format, data })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn format(&self) -> PixelFormat {
        self.format
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_must_match_its_sides() {
        let ok = PixelBuffer::new(2, 3, PixelFormat::Rgba16F, vec![0; 48]).unwrap();
        assert_eq!((ok.width(), ok.height(), ok.format(), ok.data().len()), (2, 3, PixelFormat::Rgba16F, 48));
        assert_eq!(ok, ok.clone());
        for (w, h, len) in [(0, 1, 0), (1, 0, 0), (2, 2, 15), (2, 2, 17), (u32::MAX, u32::MAX, 4)] {
            let r = PixelBuffer::new(w, h, PixelFormat::Rgba32F, vec![0; len]);
            assert!(matches!(r, Err(Error::InvalidBuffer(_))), "{w}x{h} {len}");
        }
    }

    #[test]
    fn the_ceiling_is_exact_and_never_overflows() {
        let side = (MAX_IMAGE_BYTES / 4) as u32;
        assert!(fits(side, 1, PixelFormat::Rgba8));
        assert!(!fits(side + 1, 1, PixelFormat::Rgba8));
        assert!(fits(16384, 8192, PixelFormat::Rgba16F));
        for format in [PixelFormat::Rgba8, PixelFormat::Rgba16F, PixelFormat::Rgba32F] {
            assert!(!fits(u32::MAX, u32::MAX, format));
        }
        const { assert!(MAX_IMAGE_BYTES >= 1280 * 1024 * 1024 && MAX_IMAGE_BYTES < 1 << 32) };
    }
}
