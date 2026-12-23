//! Order of the file names in a folder.

use std::cmp::Ordering;

use alphanumeric_sort::compare_str;

/// Ascending order: runs of digits compare as numbers, letter case is ignored,
/// and the name without its extension decides before the extension.
///
/// Only identical names are `Equal`, so a list sorts the same way on every scan.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (stem_a, ext_a) = split_name(a);
    let (stem_b, ext_b) = split_name(b);
    compare_folded(stem_a, stem_b)
        .then_with(|| compare_folded(ext_a, ext_b))
        .then_with(|| a.cmp(b))
}

fn compare_folded(a: &str, b: &str) -> Ordering {
    compare_str(a.to_lowercase(), b.to_lowercase())
}

/// Stem and extension. A leading dot belongs to the stem.
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot + 1..]),
        _ => (name, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_ascending(names: &[&str]) {
        for (i, a) in names.iter().enumerate() {
            for (j, b) in names.iter().enumerate() {
                assert_eq!(compare_names(a, b), i.cmp(&j), "{a:?} against {b:?}");
            }
        }
    }

    #[test]
    fn digit_runs_compare_as_numbers() {
        assert_ascending(&["img1", "img2", "img002b", "img10"]);
        assert_ascending(&["img1.png", "img002.png", "img10.png"]);
    }

    #[test]
    fn digit_runs_of_any_length() {
        let big = "9".repeat(60);
        let bigger = format!("1{}", "0".repeat(60));
        assert_ascending(&[&format!("a{big}"), &format!("a{bigger}")]);
    }

    #[test]
    fn letter_case_is_ignored() {
        assert_ascending(&["a.png", "B.png", "c.png"]);
        assert_ascending(&["a.bmp", "A.png"]);
    }

    #[test]
    fn stem_decides_before_extension() {
        assert_ascending(&["map.png", "map (1).bmp"]);
        assert_ascending(&["map.bmp", "map.png"]);
    }

    #[test]
    fn leading_dot_is_part_of_the_stem() {
        assert_eq!(split_name(".hidden"), (".hidden", ""));
        assert_eq!(split_name(".hidden.png"), (".hidden", "png"));
        assert_ascending(&[".b", ".hidden", "a.png"]);
    }

    #[test]
    fn order_is_total() {
        let sample = [
            "", "a", "A", "a01", "a1", "A1", "a001", "a1.png", "a1.PNG", "a01.png", "a.", "1",
            "01", "1-2", "1a", "1ə", "a01b1", "a1b01", ".a",
        ];
        for a in sample {
            for b in sample {
                let ab = compare_names(a, b);
                assert_eq!(ab, compare_names(b, a).reverse(), "{a:?} against {b:?}");
                assert_eq!(ab == Ordering::Equal, a == b, "{a:?} against {b:?}");
                for c in sample {
                    if ab.is_le() && compare_names(b, c).is_le() {
                        assert!(compare_names(a, c).is_le(), "{a:?} {b:?} {c:?}");
                    }
                }
            }
        }
    }
}
