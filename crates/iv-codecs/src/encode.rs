//! Writing an edited 8-bit picture back to a file: which formats can be written, when a file
//! may be replaced by its own picture without losing something, and what metadata goes along.
//! Bytes in, bytes out; nothing here touches the disk.
//!
//! The decoder has applied the EXIF orientation, so the pixels here are upright and the tag of
//! the carried EXIF block is reset: other programs must not turn them a second time.

use std::io::Cursor;

use image::codecs::bmp::BmpEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::{WebPDecoder, WebPEncoder};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, RgbaImage};
use iv_core::{PixelBuffer, PixelFormat};

use crate::{apng, exif};

/// The JPEG quality when none is asked for: high enough that one more generation is hard to see.
pub const JPEG_QUALITY: u8 = 92;
/// What one JPEG segment holds after its length and the `Exif\0\0` header. The encoder does not
/// check, and writes a damaged file beyond it.
const JPEG_EXIF_LIMIT: usize = 0xFFFF - 2 - 6;

/// A format an image can be saved in. WebP is written lossless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    Png,
    Jpeg,
    Bmp,
    WebP,
}

impl SaveFormat {
    /// `extension` without the dot, any case.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "bmp" => Some(Self::Bmp),
            "webp" => Some(Self::WebP),
            _ => None,
        }
    }

    fn from_content(bytes: &[u8]) -> Option<Self> {
        match image::guess_format(bytes).ok()? {
            ImageFormat::Png => Some(Self::Png),
            ImageFormat::Jpeg => Some(Self::Jpeg),
            ImageFormat::Bmp => Some(Self::Bmp),
            ImageFormat::WebP => Some(Self::WebP),
            _ => None,
        }
    }
}

/// The format to write when the file with these bytes is replaced by an edit of itself, or why
/// it must not be: what the new file could not hold would be gone for good.
pub fn overwrite_format(source: &[u8]) -> Result<SaveFormat, String> {
    let format = SaveFormat::from_content(source)
        .ok_or_else(|| "this format cannot be written".to_owned())?;
    if is_animated(format, source)? {
        return Err("it is animated, and only one frame would be kept".to_owned());
    }
    if format == SaveFormat::Jpeg && has_gain_map(source) {
        return Err("it has an HDR gain map, which would be lost".to_owned());
    }
    let mut decoder = decoder(source)?;
    let color = decoder.color_type();
    if color.bytes_per_pixel() / color.channel_count() > 1 {
        return Err("it has more than 8 bits per channel, and they would be lost".to_owned());
    }
    // pixels converted to sRGB are written as sRGB; unconverted ones would change colour
    let icc = decoder.icc_profile().map_err(|e| e.to_string())?;
    if icc.is_some_and(|icc| !converts_to_srgb(&icc)) {
        return Err("its colour profile could not be applied, so the colours would change".to_owned());
    }
    Ok(format)
}

/// Whether a JPEG carries an HDR gain map (Ultra HDR, or ISO 21496-1), told by the namespace in
/// its XMP or by the marker of its own segment.
fn has_gain_map(source: &[u8]) -> bool {
    let marks: [&[u8]; 2] = [b"http://ns.adobe.com/hdr-gain-map/1.0/", b"urn:iso:std:iso:ts:21496:-1"];
    marks.iter().any(|mark| source.windows(mark.len()).any(|w| w == *mark))
}

/// File bytes of an 8-bit image (straight alpha) in `format`. `source` are the bytes of the file
/// the picture came from, if any: its EXIF block is carried over. Float images are refused:
/// quietly clipping HDR values would lose the picture without a word. `quality` (1 to 100) is
/// read for JPEG only.
pub fn encode(buffer: &PixelBuffer, format: SaveFormat, quality: u8, source: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if buffer.format() != PixelFormat::Rgba8 {
        return Err("only 8-bit images can be saved".to_owned());
    }
    let rgba = RgbaImage::from_raw(buffer.width(), buffer.height(), buffer.data().to_vec())
        .ok_or_else(|| "the image buffer is damaged".to_owned())?;
    let mut meta = source.and_then(carried_exif);
    if format == SaveFormat::Jpeg && meta.as_ref().is_some_and(|m| m.len() > JPEG_EXIF_LIMIT) {
        // without the camera maker's private part it usually fits
        meta = meta.map(|m| exif::compact(&m).unwrap_or(m));
    }
    if format == SaveFormat::Jpeg && meta.as_ref().is_some_and(|m| m.len() > JPEG_EXIF_LIMIT) {
        return Err("the photo's metadata is too large for JPEG; save as PNG or WebP".to_owned());
    }
    // what the formats themselves cannot hold, said plainly instead of the encoder's words
    let side = buffer.width().max(buffer.height());
    let limit = match format {
        SaveFormat::Jpeg => Some(("JPEG", 65_535)),
        SaveFormat::WebP => Some(("WebP", 16_383)),
        SaveFormat::Png | SaveFormat::Bmp => None,
    };
    if let Some((name, limit)) = limit.filter(|&(_, limit)| side > limit) {
        return Err(format!("{name} holds at most {limit} pixels a side; save as PNG"));
    }
    let mut image = DynamicImage::ImageRgba8(rgba);
    let opaque = buffer.data().as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    if format == SaveFormat::Jpeg {
        image = DynamicImage::ImageRgb8(on_white(&image.into_rgba8()));
    } else if opaque {
        image = DynamicImage::ImageRgb8(image.into_rgb8());
    }
    let mut out = Vec::new();
    match format {
        SaveFormat::Png => write(&image, PngEncoder::new(&mut out), meta)?,
        SaveFormat::Jpeg => write(&image, JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)), meta)?,
        SaveFormat::WebP => write(&image, WebPEncoder::new_lossless(&mut out), meta)?,
        SaveFormat::Bmp => {
            image
                .write_with_encoder(BmpEncoder::new(&mut out))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

fn write(image: &DynamicImage, mut encoder: impl ImageEncoder, meta: Option<Vec<u8>>) -> Result<(), String> {
    if let Some(meta) = meta {
        encoder
            .set_exif_metadata(meta)
            .map_err(|e| format!("cannot keep the photo's metadata: {e}"))?;
    }
    image.write_with_encoder(encoder).map_err(|e| e.to_string())
}

/// JPEG has no alpha: transparent parts become white, not whatever colour hides behind them.
fn on_white(rgba: &RgbaImage) -> image::RgbImage {
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a)) + 127) / 255) as u8;
        image::Rgb([over(r), over(g), over(b)])
    })
}

fn decoder(source: &[u8]) -> Result<impl ImageDecoder + '_, String> {
    let fail = |e: image::ImageError| format!("cannot read the file: {e}");
    let mut reader = ImageReader::new(Cursor::new(source))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    reader.no_limits();
    reader.into_decoder().map_err(fail)
}

/// Asked of the file itself: a long animation is opened as a still picture.
fn is_animated(format: SaveFormat, source: &[u8]) -> Result<bool, String> {
    let fail = |e: String| format!("cannot read the file: {e}");
    match format {
        SaveFormat::Png => apng::open(source).map(|a| a.is_some()).map_err(|e| fail(e.to_string())),
        SaveFormat::WebP => WebPDecoder::new(Cursor::new(source))
            .map(|d| d.has_animation())
            .map_err(|e| fail(e.to_string())),
        SaveFormat::Jpeg | SaveFormat::Bmp => Ok(false),
    }
}

fn converts_to_srgb(icc: &[u8]) -> bool {
    PixelBuffer::new(1, 1, PixelFormat::Rgba8, vec![128, 128, 128, 255])
        .is_ok_and(|probe| iv_color::convert_to_srgb(&probe, icc).is_ok())
}

/// The EXIF block of `source`, fit for the new pixels.
fn carried_exif(source: &[u8]) -> Option<Vec<u8>> {
    // JPEG XL the `image` decoder below does not read; its pixels came out as sRGB
    if let Some(mut meta) = crate::jxl::exif(source) {
        exif::drop_thumbnail(&mut meta);
        let _ = Orientation::remove_from_exif_chunk(&mut meta);
        exif::mark_srgb(&mut meta);
        return Some(meta);
    }
    let mut decoder = decoder(source).ok()?;
    let mut meta = decoder.exif_metadata().ok().flatten()?;
    exif::drop_thumbnail(&mut meta);
    // the decoder has already turned the pixels upright
    let _ = Orientation::remove_from_exif_chunk(&mut meta);
    if decoder.icc_profile().ok().flatten().is_some_and(|icc| converts_to_srgb(&icc)) {
        exif::mark_srgb(&mut meta);
    }
    Some(meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_decoders;
    use std::path::Path;

    const ALL: [SaveFormat; 4] = [SaveFormat::Png, SaveFormat::Jpeg, SaveFormat::Bmp, SaveFormat::WebP];

    fn rgba(w: u32, h: u32, pixel: [u8; 4]) -> PixelBuffer {
        let data = pixel.iter().copied().cycle().take((w * h * 4) as usize).collect();
        PixelBuffer::new(w, h, PixelFormat::Rgba8, data).unwrap()
    }

    fn decoded(bytes: &[u8]) -> PixelBuffer {
        default_decoders().unwrap().decode(bytes).unwrap().pixels
    }

    /// Little-endian TIFF: IFD0 with orientation 6, IFD1 pointing at a "thumbnail".
    fn exif_block() -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        t.extend([1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        t.extend(26u32.to_le_bytes()); // IFD1
        t.extend([2, 0]);
        for (tag, value) in [(0x0201u16, 56u32), (0x0202, 6)] {
            t.extend(tag.to_le_bytes());
            t.extend([4, 0, 1, 0, 0, 0]);
            t.extend(value.to_le_bytes());
        }
        t.extend(0u32.to_le_bytes());
        t.extend(b"SECRET");
        t
    }

    fn jpeg_with_exif() -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = JpegEncoder::new(&mut out);
        encoder.set_exif_metadata(exif_block()).unwrap();
        image::RgbImage::from_pixel(4, 2, image::Rgb([200, 40, 40])).write_with_encoder(encoder).unwrap();
        out
    }

    #[test]
    fn every_format_round_trips_and_is_recognised_as_writable() {
        let src = rgba(5, 3, [10, 120, 200, 255]);
        for format in ALL {
            let bytes = encode(&src, format, JPEG_QUALITY, None).unwrap();
            assert_eq!(overwrite_format(&bytes), Ok(format));
            let back = decoded(&bytes);
            assert_eq!((back.width(), back.height()), (5, 3));
            if format == SaveFormat::Jpeg {
                assert!(back.data().iter().zip(src.data()).all(|(a, b)| a.abs_diff(*b) <= 3));
            } else {
                assert_eq!(back.data(), src.data(), "{format:?}");
            }
        }
    }

    #[test]
    fn transparency_stays_or_becomes_white() {
        let clear = rgba(2, 2, [200, 0, 0, 0]);
        for format in [SaveFormat::Png, SaveFormat::WebP] {
            assert_eq!(decoded(&encode(&clear, format, JPEG_QUALITY, None).unwrap()).data()[3], 0, "{format:?}");
        }
        let flat = decoded(&encode(&clear, SaveFormat::Jpeg, JPEG_QUALITY, None).unwrap());
        assert!(flat.data()[..3].iter().all(|c| *c > 250), "{:?}", &flat.data()[..4]);
    }

    #[test]
    fn exif_loses_the_applied_orientation_and_the_old_thumbnail() {
        let source = jpeg_with_exif();
        let edit = rgba(4, 2, [1, 2, 3, 255]);
        for format in [SaveFormat::Jpeg, SaveFormat::Png, SaveFormat::WebP] {
            let bytes = encode(&edit, format, JPEG_QUALITY, Some(&source)).unwrap();
            let meta = decoder(&bytes).unwrap().exif_metadata().unwrap().expect("exif kept");
            assert!(meta.starts_with(b"II*\0"), "{format:?}: {:?}", &meta[..8]);
            assert_eq!(Orientation::from_exif_chunk(&meta), Some(Orientation::NoTransforms), "{format:?}");
            assert!(!bytes.windows(6).any(|w| w == b"SECRET"), "{format:?}");
        }
        // BMP has no EXIF: the pixels are written as they are, already upright
        let back = decoded(&encode(&edit, SaveFormat::Bmp, JPEG_QUALITY, Some(&source)).unwrap());
        assert_eq!((back.width(), back.height()), (4, 2));
    }

    #[test]
    fn a_turned_photo_is_decoded_upright_and_stays_so_after_saving() {
        // stored 4x2 with "turn a quarter": shown as 2x4
        let source = jpeg_with_exif();
        let shown = decoded(&source);
        assert_eq!((shown.width(), shown.height()), (2, 4));
        let saved = decoded(&encode(&shown, SaveFormat::Png, JPEG_QUALITY, Some(&source)).unwrap());
        assert_eq!((saved.width(), saved.height()), (2, 4));
        assert_eq!(saved.data(), shown.data());
    }

    #[test]
    fn exif_too_large_for_a_jpeg_segment_is_compacted_or_an_error() {
        let edit = rgba(1, 1, [1, 2, 3, 255]);
        let with = |meta: Vec<u8>| {
            let mut source = Vec::new();
            let mut encoder = PngEncoder::new(&mut source);
            encoder.set_exif_metadata(meta).unwrap();
            image::RgbImage::new(1, 1).write_with_encoder(encoder).unwrap();
            source
        };
        let mut meta = exif_block();
        meta.resize(70_000, 0);
        // bytes nothing points to are left behind
        assert!(encode(&edit, SaveFormat::Jpeg, JPEG_QUALITY, Some(&with(meta.clone()))).is_ok());
        // a block that cannot be read cannot be made smaller
        meta[..4].fill(0);
        let source = with(meta);
        assert!(encode(&edit, SaveFormat::Jpeg, JPEG_QUALITY, Some(&source)).unwrap_err().contains("too large"));
        assert!(encode(&edit, SaveFormat::Png, JPEG_QUALITY, Some(&source)).is_ok());
    }

    #[test]
    fn a_photo_with_a_gain_map_is_not_overwritten() {
        let jpeg = jpeg_with_exif();
        assert_eq!(overwrite_format(&jpeg), Ok(SaveFormat::Jpeg));
        for mark in ["http://ns.adobe.com/hdr-gain-map/1.0/", "urn:iso:std:iso:ts:21496:-1"] {
            let mut with_map = jpeg.clone();
            with_map.extend_from_slice(mark.as_bytes());
            assert!(overwrite_format(&with_map).unwrap_err().contains("gain map"), "{mark}");
        }
    }

    /// The downloaded samples of the formats we read but cannot write.
    #[test]
    fn downloaded_files_of_new_formats_are_never_overwritten() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-files");
        for folder in ["jxl"] {
            let Ok(files) = std::fs::read_dir(dir.join(folder)) else { continue };
            for path in files.filter_map(|f| Some(f.ok()?.path())) {
                assert!(overwrite_format(&std::fs::read(&path).unwrap()).is_err(), "{path:?}");
            }
        }
    }

    #[test]
    fn what_a_new_file_could_not_hold_is_refused() {
        let mut deep = Vec::new();
        image::ImageBuffer::<image::Rgb<u16>, _>::from_pixel(2, 2, image::Rgb([1000, 2, 3]))
            .write_with_encoder(PngEncoder::new(&mut deep))
            .unwrap();
        assert!(overwrite_format(&deep).unwrap_err().contains("8 bits"));

        let mut animated = Vec::new();
        let mut encoder = png::Encoder::new(&mut animated, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_animated(2, 0).unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[1, 2, 3, 255]).unwrap();
        writer.write_image_data(&[4, 5, 6, 255]).unwrap();
        writer.finish().unwrap();
        assert!(overwrite_format(&animated).unwrap_err().contains("animated"));

        let mut broken_profile = Vec::new();
        let mut encoder = PngEncoder::new(&mut broken_profile);
        encoder.set_icc_profile(b"not a profile".to_vec()).unwrap();
        image::RgbImage::new(1, 1).write_with_encoder(encoder).unwrap();
        assert!(overwrite_format(&broken_profile).unwrap_err().contains("colour profile"));

        assert!(overwrite_format(b"GIF89a\x01\0\x01\0\0\0\0").unwrap_err().contains("format"));
        assert!(overwrite_format(b"<svg/>").is_err());
    }

    #[test]
    fn float_images_are_refused() {
        let f = PixelBuffer::new(1, 1, PixelFormat::Rgba16F, vec![0; 8]).unwrap();
        assert!(encode(&f, SaveFormat::Png, JPEG_QUALITY, None).is_err());
    }

    #[test]
    fn extensions_name_the_format() {
        assert_eq!(SaveFormat::from_extension("JPG"), Some(SaveFormat::Jpeg));
        assert_eq!(SaveFormat::from_extension("jpeg"), Some(SaveFormat::Jpeg));
        assert_eq!(SaveFormat::from_extension("webp"), Some(SaveFormat::WebP));
        assert_eq!(SaveFormat::from_extension("gif"), None);
    }

    #[test]
    fn a_lower_quality_makes_a_smaller_jpeg_that_still_opens() {
        let data = (0..64u32 * 64).flat_map(|i| [(i * 7) as u8, (i * 13) as u8, (i / 5) as u8, 255]).collect();
        let noisy = PixelBuffer::new(64, 64, PixelFormat::Rgba8, data).unwrap();
        let at = |quality| encode(&noisy, SaveFormat::Jpeg, quality, None).unwrap();
        assert!(at(40).len() < at(95).len());
        assert_eq!(decoded(&at(40)).width(), 64);
        // out of range is clamped, not a failure
        assert_eq!(at(0), at(1));
        assert_eq!(at(255), at(100));
    }

    #[test]
    fn a_side_too_long_for_the_format_is_said_plainly() {
        let wide = rgba(16_384, 1, [1, 2, 3, 255]);
        let error = encode(&wide, SaveFormat::WebP, JPEG_QUALITY, None).unwrap_err();
        assert!(error.contains("16383"), "{error}");
        assert!(encode(&wide, SaveFormat::Png, JPEG_QUALITY, None).is_ok());
    }
}
