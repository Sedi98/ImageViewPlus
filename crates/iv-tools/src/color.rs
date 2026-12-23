//! The pixel under the colour picker and its colour written in six notations.
use iv_core::{PixelBuffer, PixelFormat};

/// An 8-bit sRGB colour with straight alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The pixel at `(x, y)`; `None` outside the image and for float buffers.
pub fn pick(buffer: &PixelBuffer, x: u32, y: u32) -> Option<Rgba> {
    if buffer.format() != PixelFormat::Rgba8 || x >= buffer.width() || y >= buffer.height() {
        return None;
    }
    let at = (y as usize * buffer.width() as usize + x as usize) * 4;
    let p = &buffer.data()[at..at + 4];
    Some(Rgba { r: p[0], g: p[1], b: p[2], a: p[3] })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorCodes {
    /// `#RRGGBBAA`
    pub hex: String,
    /// `r, g, b, a`
    pub rgb: String,
    /// `h, s%, l%, a`
    pub hsl: String,
    /// `h, s%, v%, a`
    pub hsv: String,
    /// `c%, m%, y%, k%`, without alpha
    pub cmyk: String,
    /// CIE 1976 `L, a, b` with a D65 white, without alpha
    pub cielab: String,
}

pub fn codes(colour: Rgba) -> ColorCodes {
    let Rgba { r, g, b, a } = colour;
    let alpha = number(f64::from(a) / 255.0, 2);
    let [rf, gf, bf] = [r, g, b].map(|c| f64::from(c) / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let chroma = max - min;

    let sector = if chroma == 0.0 {
        0.0
    } else if max == rf {
        ((gf - bf) / chroma).rem_euclid(6.0)
    } else if max == gf {
        (bf - rf) / chroma + 2.0
    } else {
        (rf - gf) / chroma + 4.0
    };
    let hue = (sector * 60.0).round() as u32 % 360;
    let light = (max + min) / 2.0;
    let sat_l = if chroma == 0.0 { 0.0 } else { chroma / (1.0 - (2.0 * light - 1.0).abs()) };
    let sat_v = if max == 0.0 { 0.0 } else { chroma / max };

    // black has no ink ratios of its own: only the key is printed
    let [c, m, y] = [rf, gf, bf].map(|v| if max == 0.0 { 0.0 } else { (max - v) / max });
    let [c, m, y, k] = [c, m, y, 1.0 - max].map(percent);

    let [l, la, lb] = cielab([rf, gf, bf]).map(|v| number(v, 2));
    ColorCodes {
        hex: format!("#{r:02X}{g:02X}{b:02X}{a:02X}"),
        rgb: format!("{r}, {g}, {b}, {alpha}"),
        hsl: format!("{hue}, {}, {}, {alpha}", percent(sat_l), percent(light)),
        hsv: format!("{hue}, {}, {}, {alpha}", percent(sat_v), percent(max)),
        cmyk: format!("{c}, {m}, {y}, {k}"),
        cielab: format!("{l}, {la}, {lb}"),
    }
}

fn percent(v: f64) -> String {
    format!("{}%", number(v * 100.0, 0))
}

/// At most `decimals` decimals, no trailing zeros and no `-0`.
fn number(v: f64, decimals: usize) -> String {
    let mut text = format!("{v:.decimals$}");
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    if text == "-0" { "0".into() } else { text }
}

/// sRGB (0..1) to CIE L*a*b*.
fn cielab(rgb: [f64; 3]) -> [f64; 3] {
    // IEC 61966-2-1: the transfer function and the RGB to XYZ matrix
    const TO_XYZ: [[f64; 3]; 3] = [[0.4124, 0.3576, 0.1805], [0.2126, 0.7152, 0.0722], [0.0193, 0.1192, 0.9505]];
    let linear = rgb.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    let [x, y, z] = TO_XYZ.map(|row| {
        // relative to the white of the same matrix, so that white is exactly 100, 0, 0
        let white: f64 = row.iter().sum();
        let t = row.iter().zip(linear).map(|(k, c)| k * c).sum::<f64>() / white;
        const D: f64 = 6.0 / 29.0;
        if t > D * D * D { t.cbrt() } else { t / (3.0 * D * D) + 4.0 / 29.0 }
    });
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(r: u8, g: u8, b: u8, a: u8) -> ColorCodes {
        codes(Rgba { r, g, b, a })
    }

    #[test]
    fn every_notation_of_one_colour() {
        let c = of(255, 0, 0, 255);
        assert_eq!(c.hex, "#FF0000FF");
        assert_eq!(c.rgb, "255, 0, 0, 1");
        assert_eq!(c.hsl, "0, 100%, 50%, 1");
        assert_eq!(c.hsv, "0, 100%, 100%, 1");
        assert_eq!(c.cmyk, "0%, 100%, 100%, 0%");
        assert_eq!(c.cielab, "53.23, 80.11, 67.22");
        let c = of(10, 171, 205, 128);
        assert_eq!(c.hex, "#0AABCD80");
        assert_eq!(c.rgb, "10, 171, 205, 0.5");
        assert_eq!(c.hsl, "190, 91%, 42%, 0.5");
        assert_eq!(c.hsv, "190, 95%, 80%, 0.5");
        assert_eq!(c.cmyk, "95%, 17%, 0%, 20%");
    }

    #[test]
    fn black_white_and_grey_have_no_hue_and_no_negative_zero() {
        let black = of(0, 0, 0, 0);
        assert_eq!(black.cmyk, "0%, 0%, 0%, 100%");
        assert_eq!(black.hsl, "0, 0%, 0%, 0");
        assert_eq!(black.cielab, "0, 0, 0");
        let white = of(255, 255, 255, 255);
        assert_eq!(white.hsl, "0, 0%, 100%, 1");
        assert_eq!(white.cielab, "100, 0, 0");
        assert!(of(119, 119, 119, 255).cielab.ends_with(", 0, 0"));
    }

    #[test]
    fn a_hue_that_rounds_to_a_full_turn_is_zero() {
        assert!(of(255, 0, 1, 255).hsv.starts_with("0, "));
    }

    #[test]
    fn pick_reads_8_bit_pixels_inside_the_image_only() {
        let b = PixelBuffer::new(2, 1, PixelFormat::Rgba8, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(pick(&b, 1, 0), Some(Rgba { r: 5, g: 6, b: 7, a: 8 }));
        assert_eq!(pick(&b, 2, 0), None);
        assert_eq!(pick(&b, 0, 1), None);
        let f = PixelBuffer::new(1, 1, PixelFormat::Rgba16F, vec![0; 8]).unwrap();
        assert_eq!(pick(&f, 0, 0), None);
    }
}
