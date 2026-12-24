use iv_i18n::{t, tf};
use crate::ensure_fits;
use iv_core::{Decoded, Decoder, Error, PixelBuffer, PixelFormat, Result};
use resvg::{tiny_skia, usvg};

/// `.svg`, rasterized at its intrinsic size.
pub struct SvgCodec;

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(2048)];
    head.windows(4).any(|w| w.eq_ignore_ascii_case(b"<svg"))
}

impl Decoder for SvgCodec {
    fn name(&self) -> &'static str { "resvg" }
    fn extensions(&self) -> &[&'static str] { &[".svg"] }

    fn decode(&self, bytes: &[u8]) -> Result<Decoded> {
        if !looks_like_svg(bytes) {
            return Err(Error::NotThisFormat);
        }
        let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &usvg::Resolvers::default())
            .map_err(|e| Error::Other(tf("codec.cannot_parse_svg", &[("error", &e)])))?;
        let size = tree.size().to_int_size();
        let (w, h) = (size.width(), size.height());
        ensure_fits(w, h, PixelFormat::Rgba8)?;
        let mut pixmap = tiny_skia::Pixmap::new(w, h)
            .ok_or_else(|| Error::Other(t("codec.empty_svg").into()))?;
        resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
        // tiny-skia stores premultiplied alpha; the rest of the pipeline is straight alpha.
        let buffer = PixelBuffer::new(w, h, PixelFormat::Rgba8, pixmap.take_demultiplied())?;
        Ok(Decoded::new(self.name(), buffer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"><rect width="4" height="2" fill="#ff0000"/></svg>"##;
    const HALF: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
    fn run(b: &[u8]) -> Result<Decoded> {
        SvgCodec.decode(b)
    }

    #[test]
    fn renders_at_intrinsic_size() {
        let r = run(RED).unwrap();
        assert_eq!((r.pixels.width(), r.pixels.height()), (4, 2));
        assert_eq!(&r.pixels.data()[..4], &[255, 0, 0, 255]);
        assert!(r.animation.is_none() && r.hdr.is_none());
    }

    #[test]
    fn output_is_straight_alpha() {
        let r = run(HALF).unwrap();
        let p = r.pixels.data();
        assert!(p[0] >= 253 && p[3].abs_diff(128) <= 1, "{p:?}");
    }

    #[test]
    fn declines_what_is_not_svg() {
        assert!(matches!(run(b"\x89PNG"), Err(Error::NotThisFormat)));
    }

    #[test]
    fn broken_svg_is_an_error_not_a_decline() {
        assert!(matches!(run(b"<svg><rect"), Err(Error::Other(_))));
    }
}
