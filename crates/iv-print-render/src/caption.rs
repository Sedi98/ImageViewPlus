//! The file name under a print. `usvg` lays the line out with the system's fonts (another font
//! takes over for a character the first one lacks) and hands it back as outlines. The text is
//! measured in points, so the preview and the output cut a long name at the same character.

use std::sync::LazyLock;

use iv_core::{Error, Result};
use resvg::{tiny_skia, usvg};
use unicode_segmentation::UnicodeSegmentation as _;

const FONT_PT: f32 = 7.5;
/// Kept free at the two ends of the band together.
const PADDING_PT: f32 = 4.0;

/// Loaded when the first caption is drawn: reading the system's fonts takes a while.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(|| {
    usvg::FontdbResolver::new(|| {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        name_a_sans_serif(&mut fonts);
        fonts
    })
});

/// Where fontconfig is read, `sans-serif` ends up as the last alias it lists, installed or not,
/// and a line in a missing font is not drawn at all.
fn name_a_sans_serif(fonts: &mut usvg::fontdb::Database) {
    use usvg::fontdb::{Family, Query};

    let installed = |fonts: &usvg::fontdb::Database, family| fonts.query(&Query { families: &[family], ..Default::default() }).is_some();
    if installed(fonts, Family::SansSerif) {
        return;
    }
    let found = ["DejaVu Sans", "Liberation Sans", "Noto Sans"].into_iter().find(|name| installed(fonts, Family::Name(name)));
    if let Some(name) = found {
        fonts.set_sans_serif_family(name);
    }
}

/// A band of `width` x `height` points with `text` as its one line, placed by `x` and `anchor`.
fn line(text: &str, width: f32, height: f32, x: f32, anchor: &str) -> Result<usvg::Tree> {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            // what XML cannot hold at all
            c if c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}') => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    let baseline = height / 2.0 + FONT_PT * 0.35;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><text xml:space="preserve" x="{x}" y="{baseline}" text-anchor="{anchor}" font-family="'Segoe UI', Arial, sans-serif" font-size="{FONT_PT}" fill="#404040">{escaped}</text></svg>"##
    );
    let resolvers = usvg::Resolvers { font: &*FONTS, ..Default::default() };
    usvg::Tree::from_str(&svg, &usvg::Options::default(), &resolvers).map_err(|e| Error::Other(format!("cannot draw the caption: {e}")))
}

/// Width of `text` in points; 0 when no font can draw it.
fn measure(text: &str, height: f32) -> Result<f32> {
    // the canvas size does not clip the measured box
    let tree = line(text, 1.0, height, 0.0, "start")?;
    Ok(tree.root().abs_bounding_box().map_or(0.0, |measured| measured.width()))
}

/// `text`, or its longest start of whole characters that fits `max` points with an ellipsis.
fn fit(text: &str, max: f32, height: f32) -> Result<String> {
    if measure(text, height)? <= max {
        return Ok(text.to_owned());
    }
    let starts: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
    let cut = |count: usize| format!("{}\u{2026}", &text[..starts[count]]);
    let (mut low, mut high) = (0, starts.len().saturating_sub(1));
    while low < high {
        let middle = (low + high).div_ceil(2);
        if measure(&cut(middle), height)? <= max {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Ok(if starts.is_empty() { String::new() } else { cut(low) })
}

/// The band of `width` x `height` points at `scale` pixels a point: opaque, `name` centred on
/// white. `None` when there is nothing to draw.
pub(crate) fn band(name: &str, width: f32, height: f32, size: (u32, u32), scale: f32) -> Result<Option<tiny_skia::Pixmap>> {
    let name = name.trim();
    if name.is_empty() || width <= PADDING_PT {
        return Ok(None);
    }
    let Some(mut pixmap) = tiny_skia::Pixmap::new(size.0, size.1) else { return Ok(None) };
    pixmap.fill(tiny_skia::Color::WHITE);
    let text = fit(name, width - PADDING_PT, height)?;
    let tree = line(&text, width, height, width / 2.0, "middle")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Ok(Some(pixmap))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_at_a_whole_character_to_fit() {
        let long = "e\u{301}".repeat(200);
        let cut = fit(&long, 100.0, 13.0).unwrap();
        assert!(cut.ends_with('\u{2026}') && cut.len() < long.len(), "{cut}");
        // the accent stays with its letter
        assert!(cut.trim_end_matches('\u{2026}').ends_with('\u{301}'), "{cut}");
        assert!(measure(&cut, 13.0).unwrap() <= 100.0);
        assert_eq!(fit("short.jpg", 100.0, 13.0).unwrap(), "short.jpg");
        assert_eq!(fit(&long, 0.5, 13.0).unwrap(), "\u{2026}");
    }

    #[test]
    fn markup_and_other_letters_are_just_text() {
        for name in ["a&b <1>.png", "\u{259}\u{15f}ya.jpg", "\u{5199}\u{771f}.png", "tab\there\u{1}.png"] {
            assert!(measure(name, 13.0).unwrap() > 0.0, "{name:?}");
        }
    }

    #[test]
    fn nothing_to_say_draws_nothing() {
        assert!(band("  ", 100.0, 13.0, (100, 13), 1.0).unwrap().is_none());
        assert!(band("a", 2.0, 13.0, (2, 13), 1.0).unwrap().is_none());
    }
}
