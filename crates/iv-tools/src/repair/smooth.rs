//! The smoothest values over an area that agree with the ones pinned on its rim (Laplace's
//! equation), solved coarse to fine.

/// Sweeps at each size; the coarsest, which starts from nothing, gets more.
const SWEEPS: (usize, usize) = (40, 200);
/// Over-relaxation.
const OMEGA: f32 = 1.7;

#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Out,
    Open,
    Pinned,
}

pub(super) struct Plane {
    width: usize,
    cells: Vec<Cell>,
    values: Vec<[f32; 4]>,
}

impl Plane {
    pub(super) fn new(width: usize, height: usize) -> Self {
        let n = width * height;
        Self { width, cells: vec![Cell::Out; n], values: vec![[0.0; 4]; n] }
    }

    pub(super) fn open(&mut self, i: usize) {
        self.cells[i] = Cell::Open;
    }

    pub(super) fn pin(&mut self, i: usize, value: [f32; 4]) {
        (self.cells[i], self.values[i]) = (Cell::Pinned, value);
    }

    pub(super) fn solve(mut self) -> Vec<[f32; 4]> {
        self.relax();
        self.values
    }

    fn relax(&mut self) {
        let (w, h) = (self.width, self.cells.len() / self.width);
        let sweeps = if w.max(h) > 16 {
            let mut small = self.half();
            small.relax();
            for i in 0..w * h {
                if self.cells[i] == Cell::Open {
                    self.values[i] = small.values[(i / w / 2) * small.width + i % w / 2];
                }
            }
            SWEEPS.0
        } else {
            SWEEPS.1
        };
        let open: Vec<usize> = (0..w * h).filter(|&i| self.cells[i] == Cell::Open).collect();
        for _ in 0..sweeps {
            for &i in &open {
                let (x, y) = (i % w, i / w);
                let near = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
                let (mut sum, mut n) = ([0.0f32; 4], 0.0f32);
                for j in near.into_iter().flatten().filter(|&j| self.cells[j] != Cell::Out) {
                    n += 1.0;
                    for (sum, v) in sum.iter_mut().zip(self.values[j]) {
                        *sum += v;
                    }
                }
                if n > 0.0 {
                    for (v, sum) in self.values[i].iter_mut().zip(sum) {
                        *v += OMEGA * (sum / n - *v);
                    }
                }
            }
        }
    }

    /// Half the size: a cell is pinned to the mean of the pinned ones of its four, else open if
    /// any is.
    fn half(&self) -> Plane {
        let (w, h) = (self.width, self.cells.len() / self.width);
        let mut out = Plane::new(w.div_ceil(2), h.div_ceil(2));
        let mut pinned = vec![0.0f32; out.cells.len()];
        for i in 0..w * h {
            let to = (i / w / 2) * out.width + i % w / 2;
            match self.cells[i] {
                Cell::Pinned => {
                    pinned[to] += 1.0;
                    out.cells[to] = Cell::Pinned;
                    for (sum, v) in out.values[to].iter_mut().zip(self.values[i]) {
                        *sum += v;
                    }
                }
                Cell::Open if out.cells[to] == Cell::Out => out.cells[to] = Cell::Open,
                _ => {}
            }
        }
        for (value, n) in out.values.iter_mut().zip(pinned) {
            if n > 0.0 {
                *value = value.map(|c| c / n);
            }
        }
        out
    }
}
