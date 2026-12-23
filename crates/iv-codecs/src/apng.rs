//! APNG frames composited onto the canvas. `image`'s own APNG decoder refuses 16-bit files; reading
//! through `png` with 8-bit output gives every bit depth the same path.

use image::{Delay, Frame, Pixel, Rgba, RgbaImage, imageops};
use png::{BlendOp, DecodingError, DisposeOp};
use std::io::Cursor;
use std::num::NonZeroU32;

pub(crate) struct Apng<'a> {
    reader: png::Reader<Cursor<&'a [u8]>>,
    canvas: RgbaImage,
    buffer: Vec<u8>,
    remaining: u32,
    /// `None` means forever.
    pub(crate) plays: Option<NonZeroU32>,
    /// The default picture (IDAT) is not one of the frames.
    pub(crate) separate_default: bool,
}

/// `None` when the PNG has no animation.
pub(crate) fn open(bytes: &[u8]) -> Result<Option<Apng<'_>>, DecodingError> {
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: usize::MAX });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    let Some(control) = info.animation_control else { return Ok(None) };
    let separate_default = info.frame_control.is_none();
    let (width, height) = info.size();
    let size = reader.output_buffer_size().ok_or(DecodingError::LimitsExceeded)?;
    let mut buffer = vec![0; size];
    if separate_default {
        reader.next_frame(&mut buffer)?;
    }
    Ok(Some(Apng {
        reader,
        canvas: RgbaImage::new(width, height),
        buffer,
        remaining: control.num_frames,
        plays: NonZeroU32::new(control.num_plays),
        separate_default,
    }))
}

impl Apng<'_> {
    fn compose(&mut self) -> Result<Frame, DecodingError> {
        let output = self.reader.next_frame(&mut self.buffer)?;
        // the decoder has checked that the region lies inside the canvas
        let control = self.reader.info().frame_control.unwrap_or_default();
        let channels = output.color_type.samples();
        let region = RgbaImage::from_fn(output.width, output.height, |x, y| {
            let at = (y as usize * output.width as usize + x as usize) * channels;
            let p = &self.buffer[at..at + channels];
            Rgba(match channels {
                1 => [p[0], p[0], p[0], 255],
                2 => [p[0], p[0], p[0], p[1]],
                3 => [p[0], p[1], p[2], 255],
                _ => [p[0], p[1], p[2], p[3]],
            })
        });
        let (x, y) = (control.x_offset, control.y_offset);
        let previous = (control.dispose_op == DisposeOp::Previous)
            .then(|| imageops::crop_imm(&self.canvas, x, y, output.width, output.height).to_image());
        for (dx, dy, pixel) in region.enumerate_pixels() {
            let under = self.canvas.get_pixel_mut(x + dx, y + dy);
            match control.blend_op {
                BlendOp::Source => *under = *pixel,
                BlendOp::Over => under.blend(pixel),
            }
        }
        let shown = self.canvas.clone();
        match control.dispose_op {
            DisposeOp::None => {}
            DisposeOp::Background => {
                let clear = RgbaImage::new(output.width, output.height);
                imageops::replace(&mut self.canvas, &clear, x.into(), y.into());
            }
            DisposeOp::Previous => {
                if let Some(previous) = previous {
                    imageops::replace(&mut self.canvas, &previous, x.into(), y.into());
                }
            }
        }
        // the delay is a fraction of a second; a zero denominator stands for 100
        let denominator = match control.delay_den {
            0 => 100,
            d => u32::from(d),
        };
        let delay = Delay::from_numer_denom_ms(u32::from(control.delay_num) * 1000, denominator);
        Ok(Frame::from_parts(shown, 0, 0, delay))
    }
}

impl Iterator for Apng<'_> {
    type Item = Result<Frame, DecodingError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining = self.remaining.checked_sub(1)?;
        let frame = self.compose();
        if frame.is_err() {
            self.remaining = 0;
        }
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{AnimationDecoder, codecs::png::PngDecoder};

    /// Full 4x4 first frame, then 2x2 regions at (1,1) with each dispose and blend, half
    /// transparent so that Over and Source differ.
    fn regions(depth: png::BitDepth, dispose: DisposeOp, blend: BlendOp) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 4, 4);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(depth);
        encoder.set_animated(3, 0).unwrap();
        let mut writer = encoder.write_header().unwrap();
        let wide = if depth == png::BitDepth::Sixteen { 2 } else { 1 };
        let fill = |pixel: [u8; 4], n: usize| {
            pixel.iter().flat_map(|&v| vec![v; wide]).collect::<Vec<u8>>().repeat(n)
        };
        writer.write_image_data(&fill([200, 0, 0, 255], 16)).unwrap();
        writer.set_frame_dimension(2, 2).unwrap();
        writer.set_frame_position(1, 1).unwrap();
        writer.set_dispose_op(dispose).unwrap();
        writer.set_blend_op(blend).unwrap();
        writer.write_image_data(&fill([0, 200, 0, 128], 4)).unwrap();
        writer.set_frame_position(2, 2).unwrap();
        writer.set_blend_op(BlendOp::Over).unwrap();
        writer.write_image_data(&fill([0, 0, 200, 128], 4)).unwrap();
        writer.finish().unwrap();
        out
    }

    fn ours(bytes: &[u8]) -> Vec<RgbaImage> {
        open(bytes).unwrap().unwrap().map(|f| f.unwrap().into_buffer()).collect()
    }

    #[test]
    fn regions_compose_like_the_reference_decoder_at_both_depths() {
        for dispose in [DisposeOp::None, DisposeOp::Background, DisposeOp::Previous] {
            for blend in [BlendOp::Source, BlendOp::Over] {
                let eight = regions(png::BitDepth::Eight, dispose, blend);
                let reference: Vec<RgbaImage> = PngDecoder::new(Cursor::new(&eight))
                    .unwrap()
                    .apng()
                    .unwrap()
                    .into_frames()
                    .map(|f| f.unwrap().into_buffer())
                    .collect();
                assert_eq!(ours(&eight), reference, "{dispose:?} {blend:?}");
                let sixteen = regions(png::BitDepth::Sixteen, dispose, blend);
                assert_eq!(ours(&sixteen), reference, "16-bit {dispose:?} {blend:?}");
            }
        }
    }
}
