//! Colour primaries named by a file (PNG `cHRM`, EXR `chromaticities`): the matrix that brings
//! linear RGB in those primaries to linear sRGB.

/// CIE xy coordinates of the three primaries and the white point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chromaticities {
    pub red: [f32; 2],
    pub green: [f32; 2],
    pub blue: [f32; 2],
    pub white: [f32; 2],
}

/// Row-major, applied to a column vector.
pub type Matrix3 = [[f32; 3]; 3];

const SRGB: Chromaticities = Chromaticities {
    red: [0.64, 0.33],
    green: [0.30, 0.60],
    blue: [0.15, 0.06],
    white: [0.3127, 0.3290],
};

/// Files write sRGB with rounded numbers; this close it is left alone.
const SAME: f32 = 0.002;

const BRADFORD: [[f64; 3]; 3] =
    [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];

type M = [[f64; 3]; 3];

fn mul(a: M, b: M) -> M {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn apply(m: M, v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn invert(m: M) -> Option<M> {
    let cofactor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * cofactor(0, c)).sum();
    (det.abs() > 1e-9).then(|| std::array::from_fn(|r| std::array::from_fn(|c| cofactor(c, r) / det)))
}

fn diagonal(v: [f64; 3]) -> M {
    std::array::from_fn(|r| std::array::from_fn(|c| if r == c { v[r] } else { 0.0 }))
}

impl Chromaticities {
    fn points(&self) -> [[f32; 2]; 4] {
        [self.red, self.green, self.blue, self.white]
    }

    /// The white point as XYZ with luminance 1.
    fn white_xyz(&self) -> Option<[f64; 3]> {
        let [x, y] = self.white.map(f64::from);
        (y > 1e-6).then_some([x / y, 1.0, (1.0 - x - y) / y])
    }

    /// Linear RGB to XYZ. Columns are built from x, y and z, not x/y: XYZ-like primaries have y=0.
    fn to_xyz(self) -> Option<M> {
        let primaries = [self.red, self.green, self.blue].map(|p| p.map(f64::from));
        let columns: M = std::array::from_fn(|r| {
            primaries.map(|[x, y]| [x, y, 1.0 - x - y][r])
        });
        let scale = apply(invert(columns)?, self.white_xyz()?);
        Some(mul(columns, diagonal(scale)))
    }

    /// Stored values that are CIE XYZ themselves.
    fn is_cie_xyz(&self) -> bool {
        [self.red, self.green, self.blue] == [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]]
    }

    /// Linear RGB in these primaries to linear sRGB, the white point adapted (Bradford) so that
    /// the file's neutrals stay neutral. CIE XYZ values are taken as they are: their white
    /// attribute only names the encoding (the OpenEXR `XYZ.exr` sample matches its Rec. 709
    /// twin only without adaptation). `None` when there is nothing to do: sRGB primaries, or
    /// numbers that describe no colour space.
    pub fn to_srgb_matrix(&self) -> Option<Matrix3> {
        let values = self.points();
        if values.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let same = values.iter().flatten().zip(SRGB.points().iter().flatten()).all(|(a, b)| (a - b).abs() <= SAME);
        if same {
            return None;
        }
        let mut source = self.to_xyz()?;
        if !self.is_cie_xyz() {
            let from = apply(BRADFORD, self.white_xyz()?);
            let to = apply(BRADFORD, SRGB.white_xyz()?);
            if from.iter().any(|v| v.abs() < 1e-9) {
                return None;
            }
            let gain = diagonal([to[0] / from[0], to[1] / from[1], to[2] / from[2]]);
            source = mul(mul(mul(invert(BRADFORD)?, gain), BRADFORD), source);
        }
        let m = mul(invert(SRGB.to_xyz()?)?, source);
        m.iter().flatten().all(|v| v.is_finite()).then(|| m.map(|row| row.map(|v| v as f32)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: Matrix3, want: Matrix3, within: f32) {
        for (g, w) in got.iter().flatten().zip(want.iter().flatten()) {
            assert!((g - w).abs() <= within, "{got:?} != {want:?}");
        }
    }

    const P3: Chromaticities =
        Chromaticities { red: [0.68, 0.32], green: [0.265, 0.69], blue: [0.15, 0.06], white: SRGB.white };

    #[test]
    fn srgb_primaries_need_nothing() {
        assert_eq!(SRGB.to_srgb_matrix(), None);
        let rounded = Chromaticities { white: [0.31271, 0.32902], ..SRGB };
        assert_eq!(rounded.to_srgb_matrix(), None);
    }

    #[test]
    fn display_p3_matches_the_published_matrix() {
        let want = [[1.2249, -0.2249, 0.0], [-0.0421, 1.0421, 0.0], [-0.0196, -0.0786, 1.0983]];
        close(P3.to_srgb_matrix().unwrap(), want, 0.001);
    }

    #[test]
    fn cie_xyz_primaries_give_the_xyz_to_srgb_matrix_without_adaptation() {
        let third = 1.0 / 3.0;
        let xyz = Chromaticities { red: [1.0, 0.0], green: [0.0, 1.0], blue: [0.0, 0.0], white: [third, third] };
        let want = [[3.2406, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570]];
        close(xyz.to_srgb_matrix().unwrap(), want, 0.001);
    }

    #[test]
    fn another_white_point_is_adapted_so_grey_stays_grey() {
        // ACEScg: AP1 primaries, D60
        let ap1 = Chromaticities {
            red: [0.713, 0.293],
            green: [0.165, 0.830],
            blue: [0.128, 0.044],
            white: [0.32168, 0.33767],
        };
        for row in ap1.to_srgb_matrix().unwrap() {
            assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{row:?}");
        }
    }

    #[test]
    fn numbers_that_describe_no_colour_space_are_ignored() {
        let zero = Chromaticities { red: [0.0; 2], green: [0.0; 2], blue: [0.0; 2], white: [0.0; 2] };
        assert_eq!(zero.to_srgb_matrix(), None);
        assert_eq!(Chromaticities { green: P3.red, ..P3 }.to_srgb_matrix(), None);
        assert_eq!(Chromaticities { red: [f32::NAN, 0.3], ..P3 }.to_srgb_matrix(), None);
    }
}
