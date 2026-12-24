//! Codecs whose output is linear float: Radiance `.hdr`, OpenEXR, and PNG tagged HLG (cICP). PQ pictures
//! are refused: see `iv-hdr`.

use iv_i18n::tf;
use crate::ensure_fits;
use half::f16;
use exr::meta::MetaData;
use image::{ColorType, ImageDecoder as _, ImageFormat, ImageReader};
use iv_color::Chromaticities;
use iv_core::{
    Decoded, Decoder, Error, HdrInfo, PixelBuffer, PixelFormat, Result, TransferFunction,
};
use std::borrow::Cow;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read as _, Seek};
use std::path::Path;

/// Luminance that a linear 1.0 stands for in HLG output (BT.2408 reference white).
const WHITE_NITS: f32 = 203.0;

fn cannot(e: impl std::fmt::Display) -> Error {
    Error::Other(tf("codec.cannot_decode", &[("error", &e)]))
}

/// Half floats hold every value a display path needs and let a 16384x8192 panorama fit under the
/// per-image ceiling.
const FORMAT: PixelFormat = PixelFormat::Rgba16F;

/// Samples the renderer and the peak meter can rely on: no NaN, no infinity.
fn finite(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(-65504.0, 65504.0) }
}

fn linear_result(
    id: &'static str,
    width: u32,
    height: u32,
    samples: impl Iterator<Item = f32>,
    hdr: HdrInfo,
) -> Result<Decoded> {
    let mut data = Vec::with_capacity(width as usize * height as usize * FORMAT.bytes_per_pixel());
    samples.for_each(|v| data.extend_from_slice(&f16::from_f32(finite(v)).to_le_bytes()));
    let buffer = PixelBuffer::new(width, height, FORMAT, data)?;
    let mut result = Decoded::new(id, buffer);
    result.hdr = Some(hdr);
    Ok(result)
}

/// The EXR header's `chromaticities` as a matrix to linear sRGB; `None` when absent or sRGB.
fn exr_matrix(meta: &MetaData) -> Option<Matrix> {
    let c = meta.headers.first()?.shared_attributes.chromaticities?;
    let point = |v: exr::math::Vec2<f32>| [v.0, v.1];
    Chromaticities { red: point(c.red), green: point(c.green), blue: point(c.blue), white: point(c.white) }
        .to_srgb_matrix()
}

/// OpenEXR, decompressed block by block straight into half floats: no `f32` copy of the picture
/// is ever held. `open` gives the file from its start.
fn decode_exr<R: BufRead + Seek>(id: &'static str, open: impl Fn() -> Result<R>) -> Result<Decoded> {
    use exr::prelude::{ReadChannels as _, ReadLayers as _, Text, Vec2, read};

    let meta = MetaData::read_from_buffered(open()?, false).map_err(cannot)?;
    // the first flat layer with colour, the one the reader below picks
    let has = |h: &exr::meta::header::Header, name: &str| h.channels.find_index_of_channel(&Text::from(name)).is_some();
    let header = meta
        .headers
        .iter()
        .find(|h| !h.deep && ["R", "G", "B"].iter().all(|c| has(h, c)))
        .ok_or_else(|| cannot("image does not contain non-deep rgb channels"))?;
    let display = header.shared_attributes.display_window;
    let (width, height) = (display.size.width(), display.size.height());
    let (w, h) = (u32::try_from(width).map_err(cannot)?, u32::try_from(height).map_err(cannot)?);
    ensure_fits(w, h, FORMAT)?;
    let offset = header.own_attributes.layer_position - display.position;
    let opaque = !has(header, "A");
    let matrix = exr_matrix(&meta);

    let image = read()
        .no_deep_data()
        .largest_resolution_level()
        .rgba_channels(
            move |_, _| {
                let mut data = vec![0u8; width * height * FORMAT.bytes_per_pixel()];
                // without an alpha channel even what the data window leaves out is opaque
                if opaque {
                    let one = f16::from_f32(1.0).to_le_bytes();
                    data.as_chunks_mut::<8>().0.iter_mut().for_each(|px| px[6..].copy_from_slice(&one));
                }
                data
            },
            move |data: &mut Vec<u8>, at: Vec2<usize>, (r, g, b, a): (f32, f32, f32, f32)| {
                let (x, y) = (i64::from(offset.x()) + at.x() as i64, i64::from(offset.y()) + at.y() as i64);
                if x < 0 || y < 0 || x >= width as i64 || y >= height as i64 {
                    return;
                }
                // EXR stores colour already multiplied by alpha; the viewer wants it straight.
                let [r, g, b] = if a > 0.0 && a < 1.0 { [r / a, g / a, b / a] } else { [r, g, b] };
                // out of gamut goes negative, which every display path clamps
                let [r, g, b] = match matrix {
                    None => [r, g, b],
                    Some(m) => {
                        // cleaned first: infinity minus infinity would be NaN
                        let rgb = [r, g, b].map(finite);
                        m.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2])
                    }
                };
                let start = (y as usize * width + x as usize) * 8;
                for (to, v) in data[start..start + 8].as_chunks_mut::<2>().0.iter_mut().zip([r, g, b, a]) {
                    to.copy_from_slice(&f16::from_f32(finite(v)).to_le_bytes());
                }
            },
        )
        .first_valid_layer()
        .all_attributes()
        .from_buffered(open()?)
        .map_err(cannot)?;

    linear(id, w, h, image.layer_data.channel_data.pixels)
}

/// Radiance HDR: the RGB `f32` samples are narrowed to RGBA half floats inside their own buffer.
fn decode_hdr<R: BufRead + Seek>(id: &'static str, reader: R) -> Result<Decoded> {
    let mut reader = ImageReader::with_format(reader, ImageFormat::Hdr);
    reader.no_limits();
    let decoder = reader.into_decoder().map_err(cannot)?;
    let (w, h) = decoder.dimensions();
    ensure_fits(w, h, FORMAT)?;
    if decoder.color_type() != ColorType::Rgb32F {
        return Err(cannot("unexpected sample type"));
    }
    let pixels = w as usize * h as usize;
    let mut data = vec![0u8; pixels * 12];
    decoder.read_image(&mut data).map_err(cannot)?;
    let one = f16::from_f32(1.0).to_le_bytes();
    // 8 bytes written never reach past the 12 just read, so front to back is safe
    for i in 0..pixels {
        let rgb: [u8; 12] = data[i * 12..i * 12 + 12].try_into().expect("12 bytes");
        for (c, from) in rgb.as_chunks::<4>().0.iter().enumerate() {
            let v = f16::from_f32(finite(f32::from_ne_bytes(*from))).to_le_bytes();
            data[i * 8 + c * 2..i * 8 + c * 2 + 2].copy_from_slice(&v);
        }
        data[i * 8 + 6..i * 8 + 8].copy_from_slice(&one);
    }
    data.truncate(pixels * 8);
    data.shrink_to_fit();
    linear(id, w, h, data)
}

fn linear(id: &'static str, width: u32, height: u32, half_floats: Vec<u8>) -> Result<Decoded> {
    let mut result = Decoded::new(id, PixelBuffer::new(width, height, FORMAT, half_floats)?);
    result.hdr = Some(HdrInfo { transfer: TransferFunction::Linear, peak_nits: 0.0 });
    Ok(result)
}

/// Radiance HDR and OpenEXR: linear light, brought to sRGB primaries when an EXR names others.
pub struct FloatCodec;

impl Decoder for FloatCodec {
    fn name(&self) -> &'static str { "float-image" }
    fn extensions(&self) -> &[&'static str] { &[".hdr", ".exr"] }

    fn decode(&self, bytes: &[u8]) -> Result<Decoded> {
        // Some tools sign Radiance files `#?RGBE`; `image` only knows `#?RADIANCE`.
        let bytes = match bytes.strip_prefix(b"#?RGBE") {
            Some(rest) => Cow::Owned([b"#?RADIANCE".as_slice(), rest].concat()),
            None => Cow::Borrowed(bytes),
        };
        match image::guess_format(&bytes) {
            Ok(ImageFormat::Hdr) => decode_hdr(self.name(), Cursor::new(&*bytes)),
            Ok(ImageFormat::OpenExr) => decode_exr(self.name(), || Ok(Cursor::new(&*bytes))),
            _ => Err(Error::NotThisFormat),
        }
    }

    /// `#?RGBE` files are declined here: their signature has to be rewritten in memory.
    fn decode_file(&self, path: &Path) -> Result<Decoded> {
        let open = || File::open(path).map(BufReader::new).map_err(cannot);
        // a file that cannot be read at all is left to the caller's own read, which reports it
        let mut start = Vec::with_capacity(16);
        File::open(path)
            .and_then(|f| f.take(16).read_to_end(&mut start))
            .map_err(|_| Error::NotThisFormat)?;
        match image::guess_format(&start) {
            Ok(ImageFormat::Hdr) => decode_hdr(self.name(), open()?),
            Ok(ImageFormat::OpenExr) => decode_exr(self.name(), open),
            _ => Err(Error::NotThisFormat),
        }
    }
}

type Matrix = [[f32; 3]; 3];
const M709_TO_2020: Matrix =
    [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0114], [0.0164, 0.0880, 0.8956]];
const MP3_TO_2020: Matrix =
    [[0.7538, 0.1986, 0.0476], [0.0457, 0.9418, 0.0125], [-0.0012, 0.0176, 0.9836]];

/// cICP primaries as a conversion to Rec.2020; `Err` for primaries we do not know.
fn to_2020(primaries: u8) -> std::result::Result<Option<Matrix>, ()> {
    match primaries {
        9 => Ok(None),
        1 => Ok(Some(M709_TO_2020)),
        12 => Ok(Some(MP3_TO_2020)),
        _ => Err(()),
    }
}

/// What a PQ picture is refused with.
pub(crate) const PQ_REFUSED: &str = "PQ (ST 2084) HDR pictures are not supported";

/// BT.2100 HLG inverse OETF: signal 0..=1 to scene light 0..=1.
fn hlg_to_scene(e: f32) -> f32 {
    let a = 0.178_832_77_f32;
    let (b, c) = (1.0 - 4.0 * a, 0.5 - a * (4.0 * a).ln());
    if e <= 0.5 { e * e / 3.0 } else { (((e - c) / a).exp() + b) / 12.0 }
}

/// The peak the file declares, in nits: MaxCLL, else the mastering maximum. 0 when there is none;
/// a declared 10000 is the format's ceiling rather than a measurement, so it counts as none.
fn declared_peak(info: &png::Info<'_>) -> f64 {
    let cll = info.content_light_level.map(|c| c.max_content_light_level);
    let mastering = info.mastering_display_color_volume.map(|m| m.max_luminance);
    [cll, mastering]
        .into_iter()
        .flatten()
        .map(|v| f64::from(v) / 10_000.0)
        .find(|&nits| nits > 0.0 && nits < 10_000.0)
        .unwrap_or(0.0)
}

/// PNG carrying HLG signal (cICP transfer 18), made linear Rec.2020; PQ (16) is refused. Every other
/// PNG is declined and left to the raster codec, which also applies its ICC profile. An animated
/// one shows its first picture.
pub struct HdrPngCodec;

impl Decoder for HdrPngCodec {
    fn name(&self) -> &'static str { "hdr-png" }
    fn extensions(&self) -> &[&'static str] { &[".png"] }

    fn decode(&self, bytes: &[u8]) -> Result<Decoded> {
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(Error::NotThisFormat);
        }
        let mut decoder =
            png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: usize::MAX });
        decoder.set_transformations(png::Transformations::EXPAND);
        // A header we cannot read is for the raster codec to report.
        let Ok(mut reader) = decoder.read_info() else { return Err(Error::NotThisFormat) };
        let info = reader.info();
        let Some(cicp) = info.coding_independent_code_points else {
            return Err(Error::NotThisFormat);
        };
        match cicp.transfer_function {
            // shown as plain PNG it would look washed out without a word why
            16 => return Err(cannot(PQ_REFUSED)),
            18 => {}
            _ => return Err(Error::NotThisFormat),
        }
        if to_2020(cicp.color_primaries).is_err() {
            return Err(Error::NotThisFormat);
        }
        let peak_nits = declared_peak(info);
        let (w, h) = info.size();
        ensure_fits(w, h, FORMAT)?;
        let size = reader.output_buffer_size().ok_or_else(|| cannot("size overflow"))?;
        let mut raw = vec![0; size];
        let frame = reader.next_frame(&mut raw).map_err(cannot)?;

        let deep = frame.bit_depth == png::BitDepth::Sixteen;
        let channels = frame.color_type.samples();
        let sample_bytes = if deep { 2 } else { 1 };
        let code = |b: &[u8]| if deep { u16::from_be_bytes([b[0], b[1]]) } else { u16::from(b[0]) };
        let max = if deep { u16::MAX } else { u16::from(u8::MAX) };
        let codes = raw[..frame.buffer_size()].chunks_exact(channels * sample_bytes).map(|px| {
            let at = |i: usize| code(&px[i * sample_bytes..]);
            let [r, g, b] = if channels >= 3 { [at(0), at(1), at(2)] } else { [at(0); 3] };
            let alpha = if channels % 2 == 0 { at(channels - 1) } else { max };
            [r, g, b, alpha]
        });
        let signal = Signal {
            primaries: cicp.color_primaries,
            bits: if deep { 16 } else { 8 },
            full_range: cicp.is_video_full_range_image,
            peak_nits,
        };
        signal_result(self.name(), (w, h), signal, codes)
    }
}

/// How the integer codes of an HDR picture are to be read.
#[derive(Clone, Copy)]
pub(crate) struct Signal {
    /// cICP code.
    pub primaries: u8,
    /// Of one code.
    pub bits: u8,
    /// Otherwise black is at 16 and white at 235 of an 8-bit scale; alpha stays full range.
    pub full_range: bool,
    pub peak_nits: f64,
}

/// HLG codes (red, green, blue, alpha) made linear Rec.2020, 1.0 = 203 nits. Codes outside
/// a narrow range are clipped.
pub(crate) fn signal_result(
    id: &'static str,
    (width, height): (u32, u32),
    signal: Signal,
    codes: impl Iterator<Item = [u16; 4]>,
) -> Result<Decoded> {
    let matrix = to_2020(signal.primaries).map_err(|()| cannot("unknown HDR colour primaries"))?;
    let max = ((1u32 << signal.bits.clamp(8, 16)) - 1) as u16;
    let (black, span) = if signal.full_range {
        (0.0, f32::from(max))
    } else {
        let unit = f32::from(1u16 << (signal.bits.clamp(8, 16) - 8));
        (16.0 * unit, 219.0 * unit)
    };
    let table: Vec<f32> = (0..=max)
        .map(|code| {
            let e = ((f32::from(code) - black) / span).clamp(0.0, 1.0);
            hlg_to_scene(e)
        })
        .collect();
    let samples = codes.flat_map(move |[r, g, b, a]| {
        let mut rgb = [r, g, b].map(|c| table[usize::from(c.min(max))]);
        // primaries first: the OOTF weights below are Rec.2020 luma
        if let Some(m) = matrix {
            rgb = m.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]);
        }
        // BT.2100 OOTF for a 1000 nit display (system gamma 1.2)
        let y = 0.2627 * rgb[0] + 0.6780 * rgb[1] + 0.0593 * rgb[2];
        let gain = 1000.0 / WHITE_NITS * y.powf(0.2);
        rgb = rgb.map(|c| c * gain);
        [rgb[0], rgb[1], rgb[2], f32::from(a.min(max)) / f32::from(max)]
    });
    let hdr = HdrInfo { transfer: TransferFunction::Hlg, peak_nits: signal.peak_nits };
    linear_result(id, width, height, samples, hdr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;
    use crate::default_decoders;
    use image::{ImageEncoder, Rgb, Rgba, RgbaImage};

    fn open(bytes: &[u8]) -> Decoded {
        default_decoders().unwrap().decode(bytes).unwrap()
    }
    fn pixel(r: &Decoded, i: usize) -> [f32; 4] {
        std::array::from_fn(|c| {
            let at = i * 8 + c * 2;
            f16::from_le_bytes(r.pixels.data()[at..at + 2].try_into().unwrap()).to_f32()
        })
    }
    fn close(got: f32, want: f32) -> bool {
        (got - want).abs() <= 0.01 * want.abs().max(1.0)
    }

    #[test]
    fn radiance_hdr_keeps_linear_range() {
        let mut bytes = Vec::new();
        image::codecs::hdr::HdrEncoder::new(&mut bytes)
            .encode(&[Rgb([4.0f32, 1.0, 0.25]), Rgb([0.0, 0.0, 0.0])], 2, 1)
            .unwrap();
        let r = open(&bytes);
        assert_eq!((r.decoder, r.pixels.format()), ("float-image", PixelFormat::Rgba16F));
        assert_eq!(r.hdr, Some(HdrInfo { transfer: TransferFunction::Linear, peak_nits: 0.0 }));
        let p = pixel(&r, 0);
        assert!(close(p[0], 4.0) && close(p[1], 1.0) && close(p[2], 0.25) && p[3] == 1.0, "{p:?}");
    }

    #[test]
    fn a_16k_panorama_fits_and_a_bigger_one_does_not() {
        assert!(ensure_fits(16384, 8192, FORMAT).is_ok());
        assert!(ensure_fits(32768, 16384, FORMAT).is_err());
    }

    #[test]
    fn the_rgbe_signature_is_radiance_too() {
        let mut bytes = Vec::new();
        image::codecs::hdr::HdrEncoder::new(&mut bytes).encode(&[Rgb([2.0f32, 2.0, 2.0])], 1, 1).unwrap();
        let rest = bytes.strip_prefix(b"#?RADIANCE").expect("the encoder's signature");
        let old = [b"#?RGBE".as_slice(), rest].concat();
        assert!(close(pixel(&open(&old), 0)[0], 2.0));
    }

    #[test]
    fn exr_alpha_is_made_straight_and_bad_samples_are_removed() {
        let img = image::ImageBuffer::from_fn(3, 1, |x, _| match x {
            0 => Rgba([1.0f32, 0.5, 0.0, 0.5]),
            1 => Rgba([f32::NAN, f32::INFINITY, -1.0, 1.0]),
            _ => Rgba([6.0, 6.0, 6.0, 1.0]),
        });
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgba32F(img).write_to(&mut bytes, ImageFormat::OpenExr).unwrap();
        let r = open(bytes.get_ref());
        assert_eq!(pixel(&r, 0), [2.0, 1.0, 0.0, 0.5]);
        assert_eq!(pixel(&r, 1), [0.0, 65504.0, -1.0, 1.0]);
        assert_eq!(pixel(&r, 2)[0], 6.0);
    }

    /// A one-pixel EXR, with chromaticities when given.
    fn exr_bytes(rgb: [f32; 3], primaries: Option<[[f32; 2]; 4]>) -> Vec<u8> {
        use exr::prelude::*;
        let channels = SpecificChannels::rgb(move |_: Vec2<usize>| (rgb[0], rgb[1], rgb[2]));
        let mut image = Image::from_channels((1, 1), channels);
        image.attributes.chromaticities = primaries.map(|[r, g, b, w]| {
            let point = |p: [f32; 2]| Vec2(p[0], p[1]);
            attribute::Chromaticities { red: point(r), green: point(g), blue: point(b), white: point(w) }
        });
        let mut out = Cursor::new(Vec::new());
        image.write().to_buffered(&mut out).unwrap();
        out.into_inner()
    }

    #[test]
    fn exr_chromaticities_are_converted_to_srgb_primaries() {
        let third = 1.0 / 3.0;
        let xyz = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [third, third]];
        // D65 white as XYZ values is (1, 1, 1) in sRGB
        let p = pixel(&open(&exr_bytes([0.9505, 1.0, 1.089], Some(xyz))), 0);
        assert!(close(p[0], 1.0) && close(p[1], 1.0) && close(p[2], 1.0), "{p:?}");
        let srgb = [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06], [0.3127, 0.329]];
        for primaries in [None, Some(srgb)] {
            assert_eq!(pixel(&open(&exr_bytes([0.5, 0.25, 2.0], primaries)), 0), [0.5, 0.25, 2.0, 1.0]);
        }
        // infinity must not become NaN on the way through the matrix
        let p = pixel(&open(&exr_bytes([f32::INFINITY; 3], Some(xyz))), 0);
        assert!(p.iter().all(|v| v.is_finite()), "{p:?}");
    }

    #[test]
    fn narrow_range_black_and_white_are_the_full_range_ends() {
        let r = open(&hdr_png([9, 18, 0, 0], &[4096, 60160, 0, 65535], None, None));
        assert_eq!(r.decoder, "hdr-png");
        assert_eq!([pixel(&r, 0)[0], pixel(&r, 2)[0]], [0.0, 0.0]);
        for i in [1, 3] {
            assert!(close(pixel(&r, i)[0], 1000.0 / 203.0), "{:?}", pixel(&r, i));
        }
        assert_eq!(pixel(&r, 0)[3], 1.0);
    }

    fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        let mut crc = !0u32;
        for &byte in &out[4..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 };
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
        out
    }

    /// One row of 16-bit RGB with a cICP tag, and optionally cLLI / mDCV peaks in nits. The `png`
    /// encoder writes none of these chunks, so they are spliced in after IHDR.
    fn hdr_png(cicp: [u8; 4], codes: &[u16], cll: Option<u32>, mastering: Option<u32>) -> Vec<u8> {
        let grey: Vec<[u16; 3]> = codes.iter().map(|&c| [c; 3]).collect();
        hdr_png_rgb(cicp, &grey, cll, mastering)
    }

    fn hdr_png_rgb(cicp: [u8; 4], codes: &[[u16; 3]], cll: Option<u32>, mastering: Option<u32>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, codes.len() as u32, 1);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Sixteen);
        let mut writer = enc.write_header().unwrap();
        let data: Vec<u8> = codes.iter().flatten().flat_map(|c| c.to_be_bytes()).collect();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();

        let mut extra = chunk(b"cICP", &cicp);
        if let Some(n) = cll {
            extra.extend(chunk(b"cLLI", &[(n * 10_000).to_be_bytes(), [0; 4]].concat()));
        }
        if let Some(n) = mastering {
            let mut body = vec![0x40; 16]; // chromaticities, unused here
            body.extend((n * 10_000).to_be_bytes());
            body.extend(1u32.to_be_bytes());
            extra.extend(chunk(b"mDCV", &body));
        }
        const AFTER_IHDR: usize = 8 + 25;
        out.splice(AFTER_IHDR..AFTER_IHDR, extra);
        out
    }

    #[test]
    fn pq_is_refused_and_not_shown_as_something_else() {
        let got = default_decoders().unwrap().decode(&hdr_png([9, 16, 0, 1], &[38055], None, None));
        let Err(e) = got else { panic!("a PQ picture was opened") };
        assert!(e.to_string().contains(PQ_REFUSED), "{e}");
    }

    #[test]
    fn hlg_75_percent_decodes_to_reference_white() {
        // BT.2408: HLG 75% on a 1000 nit display is 203 nits
        let r = open(&hdr_png([9, 18, 0, 1], &[49151], None, None));
        assert_eq!(r.hdr.unwrap().transfer, TransferFunction::Hlg);
        assert!(close(pixel(&r, 0)[0], 1.0), "{:?}", pixel(&r, 0));
    }

    #[test]
    fn hlg_converts_primaries_before_the_ootf() {
        // P3 red at full signal: scene light 1.0 -> Rec.2020 (0.7538, 0.0457, -0.0012),
        // Y = 0.2292, gain = 1000/203 * Y^0.2 = 3.669
        let r = open(&hdr_png_rgb([12, 18, 0, 1], &[[65535, 0, 0]], None, None));
        let p = pixel(&r, 0);
        assert!(close(p[0], 2.766) && (p[1] - 0.1677).abs() < 0.002, "{p:?}");
    }

    #[test]
    fn narrower_primaries_are_converted_and_grey_stays_grey() {
        for primaries in [1, 12] {
            let p = pixel(&open(&hdr_png([primaries, 18, 0, 1], &[49151], None, None)), 0);
            assert!(close(p[0], 1.0) && close(p[1], 1.0) && close(p[2], 1.0), "{p:?}");
        }
    }

    #[test]
    fn peak_is_max_cll_then_mastering_and_never_ten_thousand() {
        let peak = |cll, mastering| {
            open(&hdr_png([9, 18, 0, 1], &[0], cll, mastering)).hdr.unwrap().peak_nits
        };
        assert_eq!(peak(Some(600), Some(1000)), 600.0);
        assert_eq!(peak(None, Some(1000)), 1000.0);
        assert_eq!(peak(Some(10_000), Some(4000)), 4000.0);
        assert_eq!(peak(Some(0), None), 0.0);
        assert_eq!(peak(None, Some(10_000)), 0.0);
    }

    #[test]
    fn other_pngs_stay_with_the_raster_codec() {
        // sRGB transfer, unknown primaries
        for cicp in [[1, 13, 0, 1], [22, 18, 0, 1]] {
            assert_eq!(open(&hdr_png(cicp, &[100], None, None)).decoder, "image-rs", "{cicp:?}");
        }
        let mut plain = Vec::new();
        image::codecs::png::PngEncoder::new(&mut plain)
            .write_image(RgbaImage::new(1, 1).as_raw(), 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        assert_eq!(open(&plain).decoder, "image-rs");
    }
}
