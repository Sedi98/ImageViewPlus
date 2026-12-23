//! Which pixels a brush stroke covers, within the part of the picture around it.

/// The part of the picture around a stroke, and which of its pixels are covered.
pub(super) struct Mask {
    pub(super) left: usize,
    pub(super) top: usize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) covered: Vec<bool>,
}

impl Mask {
    /// `None` when no pixel of the `size` picture is covered. The part reaches as far around the
    /// stroke as the stroke is long, within `context`.
    pub(super) fn of_stroke(
        size: (usize, usize),
        points: &[(f32, f32)],
        radius: f32,
        context: (usize, usize),
    ) -> Option<Self> {
        let radius = radius.max(0.5);
        let points: Vec<(f32, f32)> = points.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
        let first = *points.first()?;
        let (mut low, mut high) = (first, first);
        for &(x, y) in &points {
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x), high.1.max(y));
        }
        let clip = |v: f32, to: usize| (v.max(0.0) as usize).min(to);
        let (x0, y0) = (clip((low.0 - radius).floor(), size.0), clip((low.1 - radius).floor(), size.1));
        let (x1, y1) = (clip((high.0 + radius).ceil(), size.0), clip((high.1 + radius).ceil(), size.1));
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let margin = (x1 - x0).max(y1 - y0).clamp(context.0, context.1);
        let (left, top) = (x0.saturating_sub(margin), y0.saturating_sub(margin));
        let width = (x1 + margin).min(size.0) - left;
        let height = (y1 + margin).min(size.1) - top;
        let mut mask = Mask { left, top, width, height, covered: vec![false; width * height] };

        mask.line(first, first, radius);
        for pair in points.windows(2) {
            mask.line(pair[0], pair[1], radius);
        }
        // a loop whose ends nearly meet is meant to be closed
        let last = points[points.len() - 1];
        if (last.0 - first.0).hypot(last.1 - first.1) <= radius * 2.0 {
            mask.line(last, first, radius);
        }
        mask.cover_enclosed();
        mask.covered.contains(&true).then_some(mask)
    }

    /// Cover the pixels whose centre is within `radius` of the line from `a` to `b`.
    fn line(&mut self, a: (f32, f32), b: (f32, f32), radius: f32) {
        let (ax, ay) = (a.0 - self.left as f32, a.1 - self.top as f32);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx * dx + dy * dy;
        let span = |from: f32, to: f32, most: usize| {
            let low = (from.min(to) - radius).floor().max(0.0) as usize;
            let high = ((from.max(to) + radius).ceil().max(0.0) as usize).min(most);
            low..high
        };
        for y in span(ay, ay + dy, self.height) {
            for x in span(ax, ax + dx, self.width) {
                let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                let t = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
                if (px - t * dx).hypot(py - t * dy) <= radius {
                    self.covered[y * self.width + x] = true;
                }
            }
        }
    }

    /// Cover what cannot be reached from the border without crossing the stroke.
    fn cover_enclosed(&mut self) {
        let (w, h) = (self.width, self.height);
        let mut outside = vec![false; w * h];
        let mut open: Vec<usize> = (0..w * h)
            .filter(|&i| (i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1) && !self.covered[i])
            .collect();
        for &i in &open {
            outside[i] = true;
        }
        while let Some(i) = open.pop() {
            let (x, y) = (i % w, i / w);
            let next = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for n in next.into_iter().flatten() {
                if !outside[n] && !self.covered[n] {
                    outside[n] = true;
                    open.push(n);
                }
            }
        }
        // a region with no unreached border pixel at all is the whole picture, covered already
        if outside.contains(&true) {
            for (covered, outside) in self.covered.iter_mut().zip(outside) {
                *covered |= !outside;
            }
        }
    }
}
