//! The numbers behind the resize sheet.
use iv_tools::resize::Resample;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Pixels,
    Percent,
}

/// The wanted size in the chosen unit. Kept unrounded: only the texts and the result are rounded.
#[derive(Debug, Clone)]
pub struct ResizeModel {
    image: (u32, u32),
    width: f64,
    height: f64,
    pub unit: Unit,
    pub keep_ratio: bool,
    pub filter: Resample,
}

impl ResizeModel {
    pub fn new(image: (u32, u32)) -> Self {
        let image = (image.0.max(1), image.1.max(1));
        Self {
            image,
            width: image.0.into(),
            height: image.1.into(),
            unit: Unit::Pixels,
            keep_ratio: true,
            filter: Resample::default(),
        }
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    /// Returns whether the height changed with it. Anything but a positive number is ignored.
    pub fn set_width(&mut self, value: f64) -> bool {
        if !(value.is_finite() && value > 0.0) {
            return false;
        }
        self.width = value;
        if !self.keep_ratio {
            return false;
        }
        let other = match self.unit {
            Unit::Pixels => value * f64::from(self.image.1) / f64::from(self.image.0),
            Unit::Percent => value,
        };
        std::mem::replace(&mut self.height, other) != other
    }

    /// Like [`Self::set_width`], the other way round.
    pub fn set_height(&mut self, value: f64) -> bool {
        if !(value.is_finite() && value > 0.0) {
            return false;
        }
        self.height = value;
        if !self.keep_ratio {
            return false;
        }
        let other = match self.unit {
            Unit::Pixels => value * f64::from(self.image.0) / f64::from(self.image.1),
            Unit::Percent => value,
        };
        std::mem::replace(&mut self.width, other) != other
    }

    /// The same size, written in `unit`.
    pub fn set_unit(&mut self, unit: Unit) {
        if unit == self.unit {
            return;
        }
        let convert = |value: f64, full: u32| match unit {
            Unit::Percent => value * 100.0 / f64::from(full),
            Unit::Pixels => value * f64::from(full) / 100.0,
        };
        self.width = convert(self.width, self.image.0);
        self.height = convert(self.height, self.image.1);
        self.unit = unit;
    }

    /// The size in whole pixels, each side at least 1.
    pub fn pixels(&self) -> (u32, u32) {
        let side = |value: f64, full: u32| {
            let px = match self.unit {
                Unit::Pixels => value,
                Unit::Percent => value * f64::from(full) / 100.0,
            };
            px.round().max(1.0) as u32
        };
        (side(self.width, self.image.0), side(self.height, self.image.1))
    }
}

/// A field's text: at most 2 decimals, no trailing zeros.
pub fn field_text(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_the_image_size() {
        let m = ResizeModel::new((400, 300));
        assert_eq!((m.width(), m.height(), m.pixels()), (400.0, 300.0, (400, 300)));
        assert_eq!((m.unit, m.keep_ratio, m.filter), (Unit::Pixels, true, Resample::Lanczos3));
    }

    #[test]
    fn the_other_side_follows_the_image_ratio_without_drifting() {
        let mut m = ResizeModel::new((400, 300));
        assert!(m.set_width(333.0));
        assert_eq!(field_text(m.height()), "249.75");
        assert_eq!(m.pixels(), (333, 250));
        assert!(m.set_width(400.0));
        assert_eq!(m.height(), 300.0);
        assert!(m.set_height(30.0));
        assert_eq!(m.width(), 40.0);
        m.keep_ratio = false;
        assert!(!m.set_width(7.0));
        assert_eq!(m.pixels(), (7, 30));
    }

    #[test]
    fn switching_the_unit_keeps_the_size() {
        let mut m = ResizeModel::new((400, 300));
        m.set_width(100.0);
        m.set_unit(Unit::Percent);
        assert_eq!((m.width(), m.height()), (25.0, 25.0));
        assert!(m.set_height(50.0));
        assert_eq!((m.width(), m.pixels()), (50.0, (200, 150)));
        m.set_unit(Unit::Pixels);
        assert_eq!((m.width(), m.height()), (200.0, 150.0));
    }

    #[test]
    fn what_is_not_a_positive_number_changes_nothing() {
        let mut m = ResizeModel::new((400, 300));
        for bad in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            assert!(!m.set_width(bad) && !m.set_height(bad));
        }
        assert_eq!(m.pixels(), (400, 300));
    }

    #[test]
    fn the_result_is_at_least_one_pixel_and_the_text_is_short() {
        let mut m = ResizeModel::new((400, 300));
        m.set_width(0.001);
        assert_eq!(m.pixels(), (1, 1));
        assert_eq!(field_text(100.0), "100");
        assert_eq!(field_text(12.5), "12.5");
        assert_eq!(field_text(1.0 / 3.0), "0.33");
    }
}
