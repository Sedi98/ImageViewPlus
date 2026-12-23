//! The decoders for the formats the viewer opens, and saving.
mod apng;
mod colour;
mod encode;
mod exif;
mod float;
mod jxl;
mod raster;
mod svg;

pub use encode::{JPEG_QUALITY, SaveFormat, encode, overwrite_format};
pub use float::{FloatCodec, HdrPngCodec};
pub use jxl::JxlCodec;
pub use raster::RasterCodec;
pub use svg::SvgCodec;

use iv_core::{Decoders, Error, PixelFormat, Result, fits};

/// Every built-in decoder. SVG and HDR PNG must come before raster.
pub fn default_decoders() -> Result<Decoders> {
    let mut decoders = Decoders::new();
    decoders.add(Box::new(SvgCodec))?;
    decoders.add(Box::new(FloatCodec))?;
    decoders.add(Box::new(HdrPngCodec))?;
    decoders.add(Box::new(JxlCodec))?;
    decoders.add(Box::new(RasterCodec))?;
    Ok(decoders)
}

/// Refuse a picture too large to decode, before anything is allocated for it.
pub(crate) fn ensure_fits(width: u32, height: u32, format: PixelFormat) -> Result<()> {
    if fits(width, height, format) {
        return Ok(());
    }
    Err(Error::Other(format!(
        "image is too large to open ({width}x{height}); it cannot be decoded at a reduced size"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_oversized_picture_is_refused_with_its_size() {
        assert!(ensure_fits(1, 1, PixelFormat::Rgba8).is_ok());
        let message = ensure_fits(u32::MAX, u32::MAX, PixelFormat::Rgba32F).unwrap_err().to_string();
        assert_eq!(
            message,
            "image is too large to open (4294967295x4294967295); it cannot be decoded at a reduced size"
        );
    }

    #[test]
    fn content_picks_the_decoder_and_unknown_content_has_none() {
        let decoders = default_decoders().unwrap();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
        assert_eq!(decoders.decode(svg).unwrap().decoder, "resvg");
        assert!(matches!(decoders.decode(b"plain text"), Err(Error::Unsupported)));
        assert!(matches!(decoders.decode(b""), Err(Error::Unsupported)));
        for extension in [".svg", ".HDR", ".exr", ".png", ".jxl", ".bmp", ".gif", ".jpg", ".jpeg", ".webp"] {
            assert!(decoders.supports_extension(extension), "{extension}");
        }
        assert!(!decoders.supports_extension(".txt"));
    }
}
