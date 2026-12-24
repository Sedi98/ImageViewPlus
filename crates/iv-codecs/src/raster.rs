use iv_i18n::{t, tf};
use crate::{apng, colour, ensure_fits};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::metadata::{LoopCount, Orientation};
use image::{
    AnimationDecoder, ColorType, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage,
};
use iv_core::{
    Animation, AnimationFrame, Decoded, Decoder, Error, PixelBuffer, PixelFormat, Result,
};
use std::borrow::Cow;
use std::io::Cursor;
use std::num::NonZeroU32;
use std::sync::Arc;

/// All frames of one animation together; a bigger one opens as its first frame only.
pub(crate) const ANIMATION_BYTE_CEILING: u64 = 512 * 1024 * 1024;
/// Delays below this are not meant literally (browsers do the same) ...
const MIN_DELAY_MS: u32 = 20;
/// ... and are replaced by this.
const SLOW_DELAY_MS: u32 = 100;

/// bmp, gif, jpeg, png, webp. Claims files by content, not extension.
pub struct RasterCodec;

const SUPPORTED: [ImageFormat; 5] =
    [ImageFormat::Bmp, ImageFormat::Gif, ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP];

impl Decoder for RasterCodec {
    fn name(&self) -> &'static str { "image-rs" }
    fn extensions(&self) -> &[&'static str] { &[".bmp", ".gif", ".jpg", ".jpeg", ".png", ".webp"] }

    fn decode(&self, bytes: &[u8]) -> Result<Decoded> {
        let format = match image::guess_format(bytes) {
            Ok(f) if SUPPORTED.contains(&f) => f,
            _ => return Err(Error::NotThisFormat),
        };
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        // Header-only size check so a huge image fails before allocating.
        let (w, h) = ImageReader::with_format(Cursor::new(bytes), format)
            .into_dimensions()
            .map_err(|e| Error::Other(tf("codec.cannot_read_header", &[("error", &e)])))?;
        ensure_fits(w, h, PixelFormat::Rgba8)?;
        reader.no_limits();
        let mut decoder =
            reader.into_decoder().map_err(|e| Error::Other(tf("codec.cannot_decode", &[("error", &e)])))?;
        let icc = decoder.icc_profile().ok().flatten();
        // cameras store the sensor's picture and say how to turn it; the rest of the program
        // (and saving, which resets the tag) only ever sees it upright
        let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let fail = |e: image::ImageError| Error::Other(tf("codec.cannot_decode", &[("error", &e)]));
        let mut image = if decoder.color_type() == ColorType::Rgb8 && turn == Orientation::NoTransforms {
            DynamicImage::ImageRgba8(decode_rgb_as_rgba(decoder).map_err(fail)?)
        } else {
            DynamicImage::from_decoder(decoder).map_err(fail)?
        };
        image.apply_orientation(turn);
        let png_colour = if format == ImageFormat::Png { colour::png_colour(bytes) } else { None };
        // 16-bit samples are converted before they are narrowed
        let deep = image.color().bytes_per_pixel() / image.color().channel_count() == 2;
        let (buffer, icc_applied) = match &png_colour {
            Some(c) if deep => {
                let rgba = image.into_rgba16();
                (c.apply_deep(rgba.width(), rgba.height(), rgba.as_raw())?, false)
            }
            _ => to_buffer(image.into_rgba8(), icc.as_deref())?,
        };
        let animation = decode_animation(format, bytes, icc.as_deref(), ANIMATION_BYTE_CEILING)?;
        let mut result = Decoded::new(self.name(), buffer);
        result.colour_converted = icc_applied;
        // animation frames are composited at 8 bits, so they are still to be converted
        let converted = deep && animation.is_none();
        if let Some(mut animation) = animation {
            orient_frames(&mut animation, turn)?;
            result.pixels = (*animation.frames[0].buffer).clone();
            // one frame is a still: an APNG whose default picture is not part of the animation
            if animation.frames.len() > 1 {
                result.animation = Some(animation);
            }
        }
        if let Some(c) = png_colour.filter(|_| !converted) {
            apply_colour(&mut result, &c)?;
        }
        Ok(result)
    }
}

/// An opaque picture decoded into the buffer it is shown from: three bytes per pixel at its
/// start, then spread to four from the back, so both layouts are never held side by side.
fn decode_rgb_as_rgba(decoder: impl ImageDecoder) -> image::ImageResult<RgbaImage> {
    let (w, h) = decoder.dimensions();
    let pixels = w as usize * h as usize;
    let mut data = vec![0u8; pixels * 4];
    decoder.read_image(&mut data[..pixels * 3])?;
    spread_to_rgba(&mut data);
    Ok(RgbaImage::from_raw(w, h, data).expect("four bytes per pixel"))
}

/// The first three quarters of `data` hold RGB pixels; make all of it RGBA.
fn spread_to_rgba(data: &mut [u8]) {
    // pixel `i` is written at `4i`, never below the `3j` of a pixel `j <= i` still to be read
    for i in (0..data.len() / 4).rev() {
        let [r, g, b] = [data[i * 3], data[i * 3 + 1], data[i * 3 + 2]];
        data[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, 255]);
    }
}

fn orient_frames(animation: &mut Animation, turn: Orientation) -> Result<()> {
    if turn == Orientation::NoTransforms {
        return Ok(());
    }
    for frame in &mut animation.frames {
        let b = &frame.buffer;
        let rgba = RgbaImage::from_raw(b.width(), b.height(), b.data().to_vec())
            .ok_or_else(|| Error::Other(t("codec.damaged_frame").to_owned()))?;
        let mut image = DynamicImage::ImageRgba8(rgba);
        image.apply_orientation(turn);
        let (w, h) = (image.width(), image.height());
        frame.buffer = Arc::new(PixelBuffer::new(w, h, PixelFormat::Rgba8, image.into_rgba8().into_raw())?);
    }
    Ok(())
}

/// Every picture of the file through its `gAMA` / `cHRM` (after APNG blending, which works on
/// the encoded samples).
fn apply_colour(result: &mut Decoded, colour: &colour::PngColour) -> Result<()> {
    result.pixels = colour.apply(&result.pixels)?;
    for frame in result.animation.iter_mut().flat_map(|a| &mut a.frames) {
        frame.buffer = Arc::new(colour.apply(&frame.buffer)?);
    }
    Ok(())
}

/// The pixels as a buffer, converted to sRGB when the profile is usable (the flag says so).
/// A profile we cannot use (gray, CMYK, damaged) leaves the pixels as they are.
fn to_buffer(rgba: RgbaImage, icc: Option<&[u8]>) -> Result<(PixelBuffer, bool)> {
    let (w, h) = (rgba.width(), rgba.height());
    let mut data = rgba.into_raw();
    let converted = icc.is_some_and(|p| iv_color::convert_in_place(&mut data, p).is_ok());
    Ok((PixelBuffer::new(w, h, PixelFormat::Rgba8, data)?, converted))
}

/// The time a frame stays up: one asking for next to none is shown slowly, as browsers do.
pub(crate) fn frame_delay(delay_ms: u32) -> u32 {
    if delay_ms < MIN_DELAY_MS { SLOW_DELAY_MS } else { delay_ms }
}

/// All frames of an animated GIF, PNG or WebP. `None` when there is nothing to animate: another format,
/// a single frame, or frames that together pass `ceiling` bytes. A damaged frame is an error.
fn decode_animation(
    format: ImageFormat,
    bytes: &[u8],
    icc: Option<&[u8]>,
    ceiling: u64,
) -> Result<Option<Animation>> {
    let fail = |e: image::ImageError| Error::Other(tf("codec.cannot_decode_animation", &[("error", &e)]));
    match format {
        ImageFormat::Gif => {
            // Many GIFs in the wild lack the final terminator byte; every frame is still whole.
            // Supplying it keeps those open, while a frame cut short stays an error.
            let bytes = match bytes.last() {
                Some(&0x3B) => Cow::Borrowed(bytes),
                _ => Cow::Owned([bytes, &[0x3B]].concat()),
            };
            let decoder = GifDecoder::new(Cursor::new(bytes)).map_err(fail)?;
            let plays = match decoder.loop_count() {
                // the GIF loop count is the number of repeats after the first play
                LoopCount::Finite(n) => Some(n.saturating_add(1)),
                LoopCount::Infinite => None,
            };
            collect(decoder.into_frames(), plays, icc, ceiling, 2)
        }
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(fail)?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            let plays = match decoder.loop_count() {
                LoopCount::Finite(n) => Some(n),
                LoopCount::Infinite => None,
            };
            collect(decoder.into_frames(), plays, icc, ceiling, 2)
        }
        ImageFormat::Png => {
            let Some(apng) = apng::open(bytes)
                .map_err(|e| Error::Other(tf("codec.cannot_decode_animation", &[("error", &e)])))?
            else {
                return Ok(None);
            };
            // With a default picture outside the animation even a single frame replaces it.
            let min_frames = if apng.separate_default { 1 } else { 2 };
            // unlike GIF, the APNG count is already the number of plays
            let plays = apng.plays;
            collect(apng, plays, icc, ceiling, min_frames)
        }
        _ => Ok(None),
    }
}

/// Frames are decoded one at a time, so an oversized animation stops at the ceiling.
fn collect<E: std::fmt::Display>(
    source: impl Iterator<Item = std::result::Result<image::Frame, E>>,
    plays: Option<NonZeroU32>,
    icc: Option<&[u8]>,
    ceiling: u64,
    min_frames: usize,
) -> Result<Option<Animation>> {
    let mut frames = Vec::new();
    let mut total = 0u64;
    for frame in source {
        let frame = frame.map_err(|e| Error::Other(tf("codec.cannot_decode_animation", &[("error", &e)])))?;
        total += frame.buffer().as_raw().len() as u64;
        if total > ceiling {
            return Ok(None);
        }
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = num / den.max(1);
        let delay_ms = frame_delay(delay_ms);
        let (buffer, _) = to_buffer(frame.into_buffer(), icc)?;
        frames.push(AnimationFrame { buffer: Arc::new(buffer), delay_ms });
    }
    Ok((frames.len() >= min_frames).then_some(Animation { frames, plays }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, codecs::png::PngEncoder};
    use image::codecs::gif::{GifEncoder, Repeat};

    fn png(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let data: Vec<u8> = px.iter().copied().cycle().take((w * h * 4) as usize).collect();
        let mut out = Vec::new();
        PngEncoder::new(&mut out).write_image(&data, w, h, image::ExtendedColorType::Rgba8).unwrap();
        out
    }
    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &byte in data {
            c ^= byte as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn run(bytes: &[u8]) -> Result<Decoded> {
        RasterCodec.decode(bytes)
    }

    /// One grey RGBA pixel (alpha 200) tagged with `gAMA`, scaled by 100000 as in the file.
    fn png_with_gamma(value: u8, gamma: u32, srgb: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_source_gamma(png::ScaledFloat::from_scaled(gamma));
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[value, value, value, 200]).unwrap();
        writer.finish().unwrap();
        if srgb {
            let mut chunk = 1u32.to_be_bytes().to_vec();
            chunk.extend_from_slice(b"sRGB\0");
            chunk.extend_from_slice(&crc32(&chunk[4..]).to_be_bytes());
            out.splice(33..33, chunk);
        }
        out
    }

    #[test]
    fn rgb_spread_in_its_own_buffer_is_the_rgba_picture() {
        for pixels in [1usize, 2, 3, 4, 5, 1001] {
            let rgb: Vec<u8> = (0..pixels * 3).map(|i| (i * 7 % 251) as u8).collect();
            let mut data = rgb.clone();
            data.resize(pixels * 4, 0);
            spread_to_rgba(&mut data);
            let expected: Vec<u8> = rgb.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            assert_eq!(data, expected, "{pixels}");
        }
    }

    #[test]
    fn an_unusual_gama_is_converted_to_srgb_and_alpha_is_not() {
        // gamma 1.0: the samples are linear light, so mid grey is bright in sRGB
        assert_eq!(run(&png_with_gamma(128, 100_000, false)).unwrap().pixels.data(), &[188, 188, 188, 200]);
        // the extreme value of the APNG test suite turns anything below full into black
        assert_eq!(run(&png_with_gamma(229, 45, false)).unwrap().pixels.data(), &[0, 0, 0, 200]);
    }

    /// One row of RGB or grey PNG with the given `gAMA` / `cHRM`.
    fn tagged_png(
        color: png::ColorType,
        depth: png::BitDepth,
        data: &[u8],
        gamma: Option<u32>,
        primaries: Option<[(f32, f32); 4]>,
        srgb: bool,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let width = data.len() / color.samples() / if depth == png::BitDepth::Sixteen { 2 } else { 1 };
        let mut encoder = png::Encoder::new(&mut out, width as u32, 1);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some(g) = gamma {
            encoder.set_source_gamma(png::ScaledFloat::from_scaled(g));
        }
        if let Some([w, r, g, b]) = primaries {
            encoder.set_source_chromaticities(png::SourceChromaticities::new(w, r, g, b));
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        if srgb {
            let mut chunk = 1u32.to_be_bytes().to_vec();
            chunk.extend_from_slice(b"sRGB\0");
            chunk.extend_from_slice(&crc32(&chunk[4..]).to_be_bytes());
            out.splice(33..33, chunk);
        }
        out
    }

    const P3: [(f32, f32); 4] = [(0.3127, 0.329), (0.68, 0.32), (0.265, 0.69), (0.15, 0.06)];
    const SRGB: [(f32, f32); 4] = [(0.3127, 0.329), (0.64, 0.33), (0.30, 0.60), (0.15, 0.06)];

    #[test]
    fn chrm_converts_colours_and_keeps_grey() {
        let pixels = [200, 100, 50, 128, 128, 128];
        let open = |primaries, srgb| {
            let bytes = tagged_png(png::ColorType::Rgb, png::BitDepth::Eight, &pixels, None, Some(primaries), srgb);
            run(&bytes).unwrap().pixels.data().to_vec()
        };
        let plain = vec![200, 100, 50, 255, 128, 128, 128, 255];
        assert_eq!(open(SRGB, false), plain);
        assert_eq!(open(P3, true), plain, "an sRGB chunk overrides cHRM");
        let wide = open(P3, false);
        assert!(wide[0] > 210 && wide[1] < 100 && wide[2] < 45, "{wide:?}");
        assert_eq!(&wide[4..], &plain[4..]);
    }

    #[test]
    fn dark_16_bit_linear_codes_stay_distinct() {
        // 0, 40, 80 and 120 of 65535 all become 0 when narrowed to 8 bits before the curve
        let data: Vec<u8> = [0u16, 40, 80, 120, 65535].iter().flat_map(|v| v.to_be_bytes()).collect();
        let bytes = tagged_png(png::ColorType::Grayscale, png::BitDepth::Sixteen, &data, Some(100_000), None, false);
        let out = run(&bytes).unwrap();
        let grey: Vec<u8> = out.pixels.data().iter().step_by(4).copied().collect();
        assert_eq!(grey, [0, 2, 4, 6, 255]);
    }

    #[test]
    fn the_usual_gama_and_an_srgb_chunk_leave_the_pixels() {
        for bytes in [png_with_gamma(128, 45_455, false), png_with_gamma(128, 100_000, true)] {
            assert_eq!(run(&bytes).unwrap().pixels.data(), &[128, 128, 128, 200]);
        }
    }

    #[test]
    fn animation_frames_are_turned_with_the_orientation() {
        let data: Vec<u8> = [[1, 0, 0, 255], [2, 0, 0, 255]].concat();
        let frame = PixelBuffer::new(2, 1, PixelFormat::Rgba8, data).unwrap();
        let mut animation = Animation { frames: vec![AnimationFrame { buffer: Arc::new(frame), delay_ms: 100 }], plays: None };
        orient_frames(&mut animation, Orientation::Rotate90).unwrap();
        let turned = &animation.frames[0].buffer;
        assert_eq!((turned.width(), turned.height()), (1, 2));
        assert_eq!((turned.data()[0], turned.data()[4]), (1, 2));
    }

    #[test]
    fn decodes_png_pixels_exactly() {
        let r = run(&png(3, 2, [10, 20, 30, 255])).unwrap();
        assert_eq!((r.pixels.width(), r.pixels.height()), (3, 2));
        assert_eq!(&r.pixels.data()[..4], &[10, 20, 30, 255]);
        assert!(r.animation.is_none() && r.hdr.is_none());
    }

    fn png_with_profile(px: [u8; 4], icc: Vec<u8>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = PngEncoder::new(&mut out);
        enc.set_icc_profile(icc).unwrap();
        enc.write_image(&px, 1, 1, image::ExtendedColorType::Rgba8).unwrap();
        out
    }

    #[test]
    fn embedded_profile_is_converted_to_srgb_once() {
        let p3 = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        let r = run(&png_with_profile([200, 100, 50, 255], p3)).unwrap();
        assert!(r.colour_converted);
        assert!(r.pixels.data()[0] > 200 && r.pixels.data()[2] < 50, "{:?}", r.pixels.data());
    }

    #[test]
    fn no_profile_means_untouched_pixels() {
        let r = run(&png(1, 1, [200, 100, 50, 255])).unwrap();
        assert!(!r.colour_converted);
        assert_eq!(r.pixels.data(), &[200, 100, 50, 255]);
    }

    #[test]
    fn an_unusable_profile_keeps_the_pixels() {
        let r = run(&png_with_profile([200, 100, 50, 255], b"junk junk junk".to_vec())).unwrap();
        assert!(!r.colour_converted);
        assert_eq!(r.pixels.data(), &[200, 100, 50, 255]);
    }

    /// A GIF of solid 4x4 frames: (grey level, delay in ms).
    fn gif(frames: &[(u8, u32)], repeat: Option<Repeat>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = GifEncoder::new(&mut out);
        if let Some(r) = repeat {
            enc.set_repeat(r).unwrap();
        }
        for &(v, ms) in frames {
            let img = RgbaImage::from_pixel(4, 4, image::Rgba([v, v, v, 255]));
            let delay = image::Delay::from_numer_denom_ms(ms, 1);
            enc.encode_frame(image::Frame::from_parts(img, 0, 0, delay)).unwrap();
        }
        drop(enc);
        out
    }

    /// An animated lossless WebP, assembled from single-frame encodes (there is no animation encoder).
    fn webp(frames: &[(u8, u32)], loops: u16) -> Vec<u8> {
        fn chunk(out: &mut Vec<u8>, name: &[u8; 4], body: &[u8]) {
            out.extend_from_slice(name);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
            if body.len() % 2 == 1 {
                out.push(0);
            }
        }
        let u24 = |v: u32| [v as u8, (v >> 8) as u8, (v >> 16) as u8];
        let mut body = b"WEBP".to_vec();
        let mut header = vec![0b0000_0010u8, 0, 0, 0]; // animation flag
        header.extend([u24(3), u24(3)].concat()); // canvas size minus one
        chunk(&mut body, b"VP8X", &header);
        let mut anim = vec![0, 0, 0, 0];
        anim.extend_from_slice(&loops.to_le_bytes());
        chunk(&mut body, b"ANIM", &anim);
        for &(v, ms) in frames {
            let mut one = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut one)
                .write_image(&[v, v, v, 255].repeat(16), 4, 4, image::ExtendedColorType::Rgba8)
                .unwrap();
            let mut frame = [u24(0), u24(0), u24(3), u24(3), u24(ms)].concat();
            frame.push(0b0000_0010); // do not blend
            frame.extend_from_slice(&one[12..]); // the VP8L chunk
            chunk(&mut body, b"ANMF", &frame);
        }
        let mut out = Vec::new();
        chunk(&mut out, b"RIFF", &body);
        out
    }

    /// An APNG of solid 4x4 grey frames: (grey level, delay in ms). `default_image` adds a picture
    /// that is not part of the animation.
    fn apng(frames: &[(u8, u32)], plays: u32, default_image: Option<u8>, depth: png::BitDepth) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 4, 4);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(depth);
        enc.set_animated(frames.len() as u32, plays).unwrap();
        enc.set_sep_def_img(default_image.is_some()).unwrap();
        let mut writer = enc.write_header().unwrap();
        let samples = if depth == png::BitDepth::Sixteen { 96 } else { 48 };
        if let Some(v) = default_image {
            writer.write_image_data(&vec![v; samples]).unwrap();
        }
        for &(v, ms) in frames {
            writer.set_frame_delay(ms as u16, 1000).unwrap();
            writer.write_image_data(&vec![v; samples]).unwrap();
        }
        writer.finish().unwrap();
        out
    }

    #[test]
    fn an_animated_png_gives_every_frame_and_its_plays() {
        let bytes = apng(&[(0, 50), (100, 200), (200, 0)], 2, None, png::BitDepth::Eight);
        let r = run(&bytes).unwrap();
        let a = r.animation.unwrap();
        assert_eq!(greys(&a), [(0, 50), (100, 200), (200, 100)]);
        assert_eq!(a.plays, NonZeroU32::new(2));
        assert_eq!(&r.pixels, &*a.frames[0].buffer);
        let forever = apng(&[(0, 50), (9, 50)], 0, None, png::BitDepth::Eight);
        assert_eq!(run(&forever).unwrap().animation.unwrap().plays, None);
    }

    #[test]
    fn png_delays_are_fractions_of_a_second() {
        // (numerator, denominator) -> milliseconds; a zero denominator stands for 100, and a
        // zero delay gets the floor
        let cases = [((50, 100), 500), ((10000, 20000), 500), ((32767, 65534), 500), ((65535, 65535), 1000), ((50, 0), 500), ((0, 0), 100)];
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 4, 4);
        enc.set_color(png::ColorType::Rgb);
        enc.set_animated(cases.len() as u32, 0).unwrap();
        let mut writer = enc.write_header().unwrap();
        for (i, ((num, den), _)) in cases.iter().enumerate() {
            writer.set_frame_delay(*num, *den).unwrap();
            writer.write_image_data(&[i as u8 * 30; 48]).unwrap();
        }
        writer.finish().unwrap();
        let got: Vec<u32> = run(&out).unwrap().animation.unwrap().frames.iter().map(|f| f.delay_ms).collect();
        assert_eq!(got, cases.map(|c| c.1));
    }

    #[test]
    fn a_default_image_outside_the_animation_is_not_a_frame() {
        let bytes = apng(&[(10, 50), (20, 50)], 0, Some(250), png::BitDepth::Eight);
        let r = run(&bytes).unwrap();
        assert_eq!(greys(r.animation.as_ref().unwrap()), [(10, 50), (20, 50)]);
        assert_eq!(r.pixels.data()[0], 10);
    }

    #[test]
    fn a_single_frame_replaces_a_default_image_outside_the_animation() {
        let r = run(&apng(&[(10, 50)], 0, Some(250), png::BitDepth::Eight)).unwrap();
        assert_eq!(r.pixels.data()[0], 10);
        assert!(r.animation.is_none());
    }

    #[test]
    fn a_16_bit_animated_png_plays_like_an_8_bit_one() {
        let r = run(&apng(&[(10, 50), (20, 50)], 0, None, png::BitDepth::Sixteen)).unwrap();
        assert_eq!(greys(r.animation.as_ref().unwrap()), [(10, 50), (20, 50)]);
        let separate = apng(&[(10, 50), (20, 50)], 0, Some(250), png::BitDepth::Sixteen);
        assert_eq!(run(&separate).unwrap().pixels.data()[0], 10);
    }

    #[test]
    fn a_damaged_later_png_frame_is_an_error() {
        let mut bytes = apng(&[(0, 50), (100, 50)], 0, None, png::BitDepth::Eight);
        let at = bytes.windows(4).rposition(|w| w == b"fdAT").unwrap();
        bytes[at + 10] ^= 0xFF;
        assert!(matches!(run(&bytes), Err(Error::Other(_))), "{:?}", run(&bytes));
    }

    fn greys(a: &Animation) -> Vec<(u8, u32)> {
        a.frames.iter().map(|f| (f.buffer.data()[0], f.delay_ms)).collect()
    }

    #[test]
    fn an_animated_gif_gives_every_frame_and_its_delay() {
        let r = run(&gif(&[(0, 50), (100, 200), (200, 0)], Some(Repeat::Infinite))).unwrap();
        let a = r.animation.unwrap();
        assert_eq!(greys(&a), [(0, 50), (100, 200), (200, 100)], "a 0 ms delay means 100 ms");
        assert_eq!(a.plays, None);
        assert_eq!(&r.pixels, &*a.frames[0].buffer);
    }

    #[test]
    fn a_gif_repeat_count_is_one_less_than_the_plays() {
        let a = run(&gif(&[(0, 50), (9, 50)], Some(Repeat::Finite(2)))).unwrap().animation.unwrap();
        assert_eq!(a.plays, NonZeroU32::new(3));
    }

    #[test]
    fn an_animated_webp_gives_every_frame() {
        let r = run(&webp(&[(10, 40), (250, 300)], 2)).unwrap();
        let a = r.animation.unwrap();
        assert_eq!(greys(&a), [(10, 40), (250, 300)]);
        assert_eq!(a.plays, NonZeroU32::new(2));
        assert_eq!(&r.pixels, &*a.frames[0].buffer);
    }

    #[test]
    fn a_single_frame_is_a_still_image() {
        for bytes in [gif(&[(7, 50)], None), png(2, 2, [1, 2, 3, 4])] {
            let r = run(&bytes).unwrap();
            assert!(r.animation.is_none());
        }
    }

    #[test]
    fn an_animation_over_the_ceiling_is_dropped_and_under_it_kept() {
        let bytes = gif(&[(0, 50), (100, 50), (200, 50)], None);
        let all = |ceiling| decode_animation(ImageFormat::Gif, &bytes, None, ceiling).unwrap();
        assert_eq!(all(3 * 64).map(|a| a.frames.len()), Some(3));
        assert!(all(3 * 64 - 1).is_none());
    }

    #[test]
    fn every_frame_gets_the_profile() {
        let p3 = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        let img = |c: [u8; 4]| image::Frame::new(RgbaImage::from_pixel(1, 1, image::Rgba(c)));
        let source = image::Frames::new(Box::new(
            [img([200, 100, 50, 255]), img([200, 100, 50, 255])].into_iter().map(Ok),
        ));
        let a = collect(source, None, Some(&p3), u64::MAX, 2).unwrap().unwrap();
        for f in &a.frames {
            assert!(f.buffer.data()[0] > 200 && f.buffer.data()[2] < 50, "{:?}", f.buffer.data());
        }
    }

    #[test]
    fn a_damaged_later_frame_is_an_error() {
        let mut bytes = gif(&[(0, 50), (100, 50)], None);
        bytes.truncate(bytes.len() - 6);
        assert!(matches!(run(&bytes), Err(Error::Other(_))), "{:?}", run(&bytes));
    }

    #[test]
    fn a_gif_without_its_trailer_byte_still_opens() {
        let mut bytes = gif(&[(0, 50), (100, 50)], None);
        assert_eq!(bytes.pop(), Some(0x3B));
        assert!(run(&bytes).is_ok(), "{:?}", run(&bytes));
    }

    #[test]
    fn declines_unknown_content_regardless_of_extension() {
        assert!(matches!(run(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), Err(Error::NotThisFormat)));
        assert!(matches!(run(&[]), Err(Error::NotThisFormat)));
    }

    #[test]
    fn truncated_png_is_an_error_not_a_decline() {
        let mut b = png(8, 8, [1, 2, 3, 4]);
        b.truncate(b.len() / 2);
        assert!(matches!(run(&b), Err(Error::Other(_))));
    }

    #[test]
    fn oversized_header_fails_before_decoding() {
        // PNG header declaring 60000x60000 (14.4 GB at 4 bpp); the pixel data is absent on purpose.
        let mut b = png(1, 1, [0, 0, 0, 255]);
        b[16..20].copy_from_slice(&60000u32.to_be_bytes());
        b[20..24].copy_from_slice(&60000u32.to_be_bytes());
        let crc = crc32(&b[12..29]); // IHDR type + data
        b[29..33].copy_from_slice(&crc.to_be_bytes());
        match run(&b) {
            Err(Error::Other(m)) => assert!(m.contains("too large"), "{m}"),
            other => panic!("{other:?}"),
        }
    }
}
