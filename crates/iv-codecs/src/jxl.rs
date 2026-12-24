//! JPEG XL through `jxl-oxide`. The decoder turns the picture as its header says, and converts
//! its colours: to sRGB here, unless the file is HDR, whose signal goes the way an HDR PNG's does.

use iv_i18n::tf;
use std::sync::Arc;

use iv_core::{
    Animation, AnimationFrame, Decoded, Decoder, Error, PixelBuffer, PixelFormat, Result,
};
use jxl_oxide::{EnumColourEncoding, HdrType, JxlImage, Render, RenderingIntent};

use crate::float::{PQ_REFUSED, Signal, signal_result};
use crate::raster::{ANIMATION_BYTE_CEILING, frame_delay};
use crate::ensure_fits;

fn cannot(e: impl std::fmt::Display) -> Error {
    Error::Other(tf("codec.cannot_decode_jxl", &[("error", &e)]))
}

/// The bare codestream, or the box container around it.
fn is_jxl(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0x0A]) || bytes.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n")
}

/// The EXIF block of a JPEG XL file; only the box container has one.
pub(crate) fn exif(bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_jxl(bytes) {
        return None;
    }
    // the decoder reads a compressed box too, but refuses one without the offset below
    let image = JxlImage::builder().read(bytes).ok()?;
    if let Ok(jxl_oxide::AuxBoxData::Data(exif)) = image.aux_boxes().first_exif() {
        let start = usize::try_from(exif.tiff_header_offset()).ok()?;
        return exif.payload().get(start..).map(<[u8]>::to_vec);
    }
    let content = plain_box(bytes, b"Exif")?;
    // some writers leave out the offset the box should start with
    if content.starts_with(b"MM\0*") || content.starts_with(b"II*\0") {
        return Some(content.to_vec());
    }
    let start = usize::try_from(u32::from_be_bytes(content.get(..4)?.try_into().ok()?)).ok()?;
    content.get(4..)?.get(start..).map(<[u8]>::to_vec)
}

/// The content of the first top-level box of a type. Boxes with 64-bit sizes end the search.
fn plain_box<'a>(mut bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    loop {
        let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        // 0: the rest of the file
        let size = if size == 0 { bytes.len() } else { size };
        if size < 8 {
            return None;
        }
        if bytes.get(4..8)? == kind {
            return bytes.get(8..size);
        }
        bytes = bytes.get(size..)?;
    }
}

pub struct JxlCodec;

impl Decoder for JxlCodec {
    fn name(&self) -> &'static str { "jxl" }
    fn extensions(&self) -> &[&'static str] { &[".jxl"] }

    fn decode(&self, bytes: &[u8]) -> Result<Decoded> {
        if !is_jxl(bytes) {
            return Err(Error::NotThisFormat);
        }
        let mut image = JxlImage::builder().read(bytes).map_err(cannot)?;
        if !image.is_loading_done() {
            return Err(cannot("the file is cut short"));
        }
        let (w, h) = (image.width(), image.height());
        let hdr = image.hdr_type();
        // refused before anything is rendered, so no PQ code runs
        if matches!(hdr, Some(HdrType::Pq)) {
            return Err(cannot(PQ_REFUSED));
        }
        ensure_fits(w, h, if hdr.is_some() { PixelFormat::Rgba16F } else { PixelFormat::Rgba8 })?;
        if hdr.is_some() {
            return decode_hdr(&image, (w, h));
        }
        let gray = image.image_header().metadata.grayscale();
        image.request_color_encoding(if gray {
            EnumColourEncoding::gray_srgb(RenderingIntent::Relative)
        } else {
            EnumColourEncoding::srgb(RenderingIntent::Relative)
        });

        let first = buffer(&image.render_frame(0).map_err(cannot)?)?;
        let animation = animation(&image, &first)?;
        let mut result = Decoded::new(self.name(), first);
        result.colour_converted = true;
        result.animation = animation;
        Ok(result)
    }
}

/// Interleaved colour and alpha samples of a frame, widened to RGBA.
fn rgba<S: Copy + Default + jxl_oxide::FrameBufferSample>(render: &Render, opaque: S) -> Result<Vec<S>> {
    let mut stream = render.stream();
    let (w, h, channels) = (stream.width() as usize, stream.height() as usize, stream.channels() as usize);
    let mut samples = vec![S::default(); w * h * channels];
    stream.write_to_buffer(&mut samples);
    Ok(match channels {
        4 => samples,
        1..=3 => samples
            .chunks_exact(channels)
            .flat_map(|p| match *p {
                [v] => [v, v, v, opaque],
                [v, a] => [v, v, v, a],
                [r, g, b] => [r, g, b, opaque],
                _ => unreachable!("chunks of 1 to 3"),
            })
            .collect(),
        n => return Err(cannot(format!("{n} channels are not supported"))),
    })
}

fn buffer(render: &Render) -> Result<PixelBuffer> {
    let stream = render.stream();
    let (w, h) = (stream.width(), stream.height());
    PixelBuffer::new(w, h, PixelFormat::Rgba8, rgba::<u8>(render, u8::MAX)?)
}

/// `None` for a still picture, and for one whose frames would not fit in memory together.
fn animation(image: &JxlImage, first: &PixelBuffer) -> Result<Option<Animation>> {
    let count = image.num_loaded_keyframes();
    let Some(header) = &image.image_header().metadata.animation else { return Ok(None) };
    if count < 2 || (first.data().len() as u64).saturating_mul(count as u64) > ANIMATION_BYTE_CEILING {
        return Ok(None);
    }
    // a tick lasts denominator / numerator seconds
    let tick_ms = 1000.0 * f64::from(header.tps_denominator) / f64::from(header.tps_numerator.max(1));
    let frames = (0..count)
        .map(|i| {
            let render = image.render_frame(i).map_err(cannot)?;
            let delay_ms = frame_delay((f64::from(render.duration()) * tick_ms).min(f64::from(u32::MAX)) as u32);
            Ok(AnimationFrame { buffer: Arc::new(buffer(&render)?), delay_ms })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Some(Animation { frames, plays: std::num::NonZeroU32::new(header.num_loops) }))
}

fn decode_hdr(image: &JxlImage, size: (u32, u32)) -> Result<Decoded> {
    let primaries = image.rendered_cicp().ok_or_else(|| cannot("unknown HDR colour space"))?[0];
    let render = image.render_frame(0).map_err(cannot)?;
    let samples = rgba::<u16>(&render, u16::MAX)?;
    let signal = Signal {
        primaries,
        bits: 16,
        full_range: true,
        // the header's ceiling for the signal; 10000 is the format's own and says nothing
        peak_nits: Some(f64::from(image.image_header().metadata.tone_mapping.intensity_target))
            .filter(|&n| n > 0.0 && n < 10_000.0)
            .unwrap_or(0.0),
    };
    let codes = samples.as_chunks::<4>().0.iter().copied();
    signal_result("jxl", size, signal, codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // lossless 2x1: opaque red, then (0, 128, 255) half transparent; written by libjxl
    const RGBA: &[u8] = b"\xff\x0a\x00\x70\xb0\x12\x08\x00\x10\x00\x5c\x00\x4b\x18\x8b\x15\xc2\x09\x6c\xdc\x8f\xd5\x05\x44\x00\x88\xfe\x27\xf6\x0b\x49\x92\xbe\xe0\x53";
    // lossless 2x1 grey: 10, 200
    const GRAY: &[u8] = b"\xff\x0a\x00\x70\x10\x14\x37\x02\x08\x00\x01\x00\x28\x00\x4b\x18\x8b\x15\xc2\x49\x55\x0e\xca\x07";

    fn open(bytes: &[u8]) -> Result<Decoded> {
        JxlCodec.decode(bytes)
    }

    #[test]
    fn lossless_pixels_come_out_as_written() {
        let r = open(RGBA).unwrap();
        assert_eq!((r.pixels.width(), r.pixels.height(), r.pixels.format()), (2, 1, PixelFormat::Rgba8));
        assert_eq!(r.pixels.data(), [255, 0, 0, 255, 0, 128, 255, 128]);
        assert!(r.hdr.is_none() && r.animation.is_none());
        assert_eq!(open(GRAY).unwrap().pixels.data(), [10, 10, 10, 255, 200, 200, 200, 255]);
    }

    #[test]
    fn exif_is_read_with_or_without_the_offset_before_it() {
        // written by libjxl through Pillow, whose box has no offset field
        const WITH_EXIF: &[u8] = b"\x00\x00\x00\x0c\x4a\x58\x4c\x20\x0d\x0a\x87\x0a\x00\x00\x00\x14\x66\x74\x79\x70\x6a\x78\x6c\x20\x00\x00\x00\x00\x6a\x78\x6c\x20\x00\x00\x00\x10\x6a\x78\x6c\x70\x00\x00\x00\x00\xff\x0a\xcb\x06\x00\x00\x00\x6a\x45\x78\x69\x66\x4d\x4d\x00\x2a\x00\x00\x00\x08\x00\x03\x01\x0f\x00\x02\x00\x00\x00\x09\x00\x00\x00\x32\x01\x12\x00\x03\x00\x00\x00\x01\x00\x01\x00\x00\x87\x69\x00\x04\x00\x00\x00\x01\x00\x00\x00\x3c\x00\x00\x00\x00\x54\x65\x73\x74\x4d\x61\x6b\x65\x00\x00\x00\x01\x90\x03\x00\x02\x00\x00\x00\x14\x00\x00\x00\x4e\x00\x00\x00\x00\x32\x30\x32\x30\x3a\x30\x31\x3a\x30\x32\x20\x30\x33\x3a\x30\x34\x3a\x30\x35\x00\x00\x00\x00\x5e\x6a\x78\x6c\x70\x80\x00\x00\x01\x00\x13\x88\x02\x00\x2c\x01\xb5\x9f\x20\x00\x00\x15\x2a\xa3\x8c\x1b\xbc\x9c\xeb\xf9\xf2\x43\x87\xc5\xb4\x8d\xeb\x0c\x6d\xb5\x6d\x61\x09\x63\xb3\xbd\x30\x48\x08\x80\x0b\x78\x51\x54\x64\x8c\xd7\x18\x16\x84\x07\x00\xc1\x78\x23\x62\xf2\x02\xa8\xb2\x34\x15\x5e\x4e\x98\x3f\xe9\x0d\x00\x4b\x21\x14\x57\x93\xe6\xc2\xe4\xb7\x95\x24\x00";
        let block = exif(WITH_EXIF).unwrap();
        assert!(block.starts_with(b"MM\0*"));
        assert!(block.windows(8).any(|w| w == b"TestMake"));
        assert!(exif(RGBA).is_none());
    }

    /// libjxl's own sample is not ours to put in the source, so it is read from the downloaded
    /// files when it is there (`tools/fetch-test-files.py`).
    #[test]
    fn a_pq_file_is_refused() {
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-files/jxl/pq_gradient.jxl");
        let Ok(bytes) = std::fs::read(sample) else { return };
        let Err(e) = open(&bytes) else { panic!("a PQ file was opened") };
        assert!(e.to_string().contains(PQ_REFUSED), "{e}");
    }

    #[test]
    fn other_files_are_declined_and_broken_ones_are_errors() {
        assert!(matches!(open(b"\x89PNG\r\n"), Err(Error::NotThisFormat)));
        for cut in [2, 5, RGBA.len() - 3] {
            assert!(matches!(open(&RGBA[..cut]), Err(Error::Other(_))), "{cut}");
        }
    }
}
