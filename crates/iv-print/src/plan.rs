//! From settings and a picture's size to the rectangles on each sheet.

use std::fmt;

use crate::settings::Arrangement;
use crate::{Orientation, PrintSettings, Scaling, range};

/// Height of the band a name is printed in.
const BAND: f32 = 13.0;
/// A cell lower than this keeps all of its height for the picture.
const LOWEST_NAMED_CELL: f32 = 3.0 * BAND;
/// Between the cells of an N-per-page grid and of a contact sheet.
const GUTTER: f32 = 8.0;
/// Contact sheet cells along the shorter and the longer side of the page.
const CONTACT: (u32, u32) = (4, 6);
/// Points per pixel at 96 pixels to the inch.
const ACTUAL: f32 = 72.0 / 96.0;
/// What float rounding may take from a print that fits exactly.
const SLACK: f32 = 0.01;
/// True-size prints along one side of a sheet; only absurdly large paper reaches it.
const MOST_PER_SIDE: u32 = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// A `w` x `h` rectangle with the same centre.
    fn centred(self, w: f32, h: f32) -> Self {
        Self::new(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }

    fn overlap(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (r, b) = ((self.x + self.w).min(other.x + other.w), (self.y + self.h).min(other.y + other.h));
        Self::new(x, y, (r - x).max(0.0), (b - y).max(0.0))
    }
}

/// One print.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// The part of `picture` that is printed.
    pub clip: Rect,
    /// Where the whole picture goes; larger than `clip` when it is cropped.
    pub picture: Rect,
    /// The picture is given a quarter turn.
    pub turned: bool,
    pub name_band: Option<Rect>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Width and height of every sheet.
    pub page: (f32, f32),
    /// The selected sheets, in order.
    pub sheets: Vec<Sheet>,
    pub grayscale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    NothingToPrint,
    /// The page range is bad or selects none of this many sheets.
    Range(usize),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NothingToPrint => f.write_str("nothing to print"),
            Self::Range(1) => f.write_str("the page range selects none of the 1 sheet"),
            Self::Range(n) => write!(f, "the page range selects none of the {n} sheets"),
        }
    }
}

impl std::error::Error for PlanError {}

pub fn plan(settings: &PrintSettings, image_size: (u32, u32)) -> Result<Plan, PlanError> {
    plan_on(settings.paper.size(), settings, image_size)
}

/// The places on one sheet, all the same size.
struct Arranged {
    page: (f32, f32),
    cells: Vec<Rect>,
    /// Area the picture covers in one cell: what "larger prints" compares.
    size: f32,
}

pub(crate) fn plan_on(paper: (f32, f32), settings: &PrintSettings, image: (u32, u32)) -> Result<Plan, PlanError> {
    if image.0 == 0 || image.1 == 0 {
        return Err(PlanError::NothingToPrint);
    }
    let upright = (paper.0.min(paper.1), paper.0.max(paper.1));
    let lying = (upright.1, upright.0);
    let arranged = match (settings.orientation, settings.layout.arrangement()) {
        (Orientation::Portrait, _) => arrange(upright, settings, image),
        (Orientation::Landscape, _) => arrange(lying, settings, image),
        (Orientation::Auto, Arrangement::Full) => arrange(if image.0 > image.1 { lying } else { upright }, settings, image),
        (Orientation::Auto, _) => match (arrange(upright, settings, image), arrange(lying, settings, image)) {
            (Some(a), Some(b)) => Some(if better(&b, &a) { b } else { a }),
            (a, b) => a.or(b),
        },
    }
    .ok_or(PlanError::NothingToPrint)?;

    let per_sheet = arranged.cells.len();
    let mut prints = settings.copies.clamp(1, crate::MAX_COPIES) as usize;
    if settings.fill_sheet {
        prints = prints.next_multiple_of(per_sheet);
    }
    let total = prints.div_ceil(per_sheet);
    let selected = range::select(&settings.sheets, total).ok_or(PlanError::Range(total))?;

    let cells: Vec<Cell> = arranged.cells.iter().map(|&at| place(at, settings, image)).collect();
    let sheets = selected
        .into_iter()
        .map(|i| Sheet { cells: cells[..(prints - i * per_sheet).min(per_sheet)].to_vec() })
        .collect();
    Ok(Plan { page: arranged.page, sheets, grayscale: settings.grayscale })
}

/// More prints, then larger ones.
fn better(a: &Arranged, b: &Arranged) -> bool {
    a.cells.len() > b.cells.len() || (a.cells.len() == b.cells.len() && a.size > b.size + SLACK)
}

/// The cells on a `page`; `None` when the margins leave no room.
fn arrange(page: (f32, f32), settings: &PrintSettings, image: (u32, u32)) -> Option<Arranged> {
    let margin = settings.margins.width();
    let area = Rect::new(margin, margin, page.0 - 2.0 * margin, page.1 - 2.0 * margin);
    if !(area.w >= 1.0 && area.h >= 1.0 && area.w.is_finite() && area.h.is_finite()) {
        return None;
    }
    let finish = |cells: Vec<Rect>| {
        let size = covered(cells[0], settings, image);
        Arranged { page, cells, size }
    };
    match settings.layout.arrangement() {
        Arrangement::Full => Some(finish(vec![area])),
        Arrangement::Grid(n) => (1..=n)
            .filter(|cols| n % cols == 0)
            .filter_map(|cols| grid(area, cols, n / cols))
            .map(finish)
            .reduce(|best, next| if better(&next, &best) { next } else { best }),
        Arrangement::Contact => {
            let (cols, rows) = if page.0 > page.1 { (CONTACT.1, CONTACT.0) } else { CONTACT };
            grid(area, cols, rows).map(finish)
        }
        Arrangement::Fixed { w, h, gap } => {
            let ways = [(w, h), (h, w)];
            let count = |side: f32, one: f32| (((side + gap + SLACK) / (one + gap)).floor().max(0.0) as u32).min(MOST_PER_SIDE);
            let fitting = ways
                .iter()
                .filter_map(|&(w, h)| {
                    let (cols, rows) = (count(area.w, w), count(area.h, h));
                    (cols > 0 && rows > 0).then(|| finish(block(area, (w, h), gap, cols, rows)))
                })
                .reduce(|best, next| if better(&next, &best) { next } else { best });
            fitting.or_else(|| {
                // not even one: a single print of the same shape, as large as there is room for
                ways.iter()
                    .map(|&(w, h)| {
                        let scale = (area.w / w).min(area.h / h);
                        finish(vec![area.centred(w * scale, h * scale)])
                    })
                    .reduce(|best, next| if better(&next, &best) { next } else { best })
            })
        }
    }
}

/// `cols` x `rows` equal cells filling `area`.
fn grid(area: Rect, cols: u32, rows: u32) -> Option<Vec<Rect>> {
    let gap = GUTTER.min(area.w.min(area.h) * 0.02);
    let w = (area.w - gap * (cols - 1) as f32) / cols as f32;
    let h = (area.h - gap * (rows - 1) as f32) / rows as f32;
    (w >= 1.0 && h >= 1.0).then(|| block(area, (w, h), gap, cols, rows))
}

/// `cols` x `rows` cells of one size, centred in `area`, row by row.
fn block(area: Rect, (w, h): (f32, f32), gap: f32, cols: u32, rows: u32) -> Vec<Rect> {
    let all = area.centred(cols as f32 * (w + gap) - gap, rows as f32 * (h + gap) - gap);
    (0..rows)
        .flat_map(|row| (0..cols).map(move |col| Rect::new(all.x + col as f32 * (w + gap), all.y + row as f32 * (h + gap), w, h)))
        .collect()
}

/// The cell without the band for the name, and the band.
fn split(cell: Rect, settings: &PrintSettings) -> (Rect, Option<Rect>) {
    if !settings.prints_names() || cell.h < LOWEST_NAMED_CELL {
        return (cell, None);
    }
    let room = Rect { h: cell.h - BAND, ..cell };
    (room, Some(Rect::new(cell.x, room.y + room.h, cell.w, BAND)))
}

fn place(cell: Rect, settings: &PrintSettings, image: (u32, u32)) -> Cell {
    let (room, name_band) = split(cell, settings);
    let (iw, ih) = (image.0 as f32, image.1 as f32);
    let turned = settings.auto_turn && ((iw > ih && room.w < room.h) || (iw < ih && room.w > room.h));
    let (w, h) = if turned { (ih, iw) } else { (iw, ih) };
    let scale = match settings.scaling {
        Scaling::Fit => (room.w / w).min(room.h / h),
        Scaling::Fill => (room.w / w).max(room.h / h),
        Scaling::ActualSize => ACTUAL,
    };
    let picture = room.centred(w * scale, h * scale);
    Cell { clip: picture.overlap(room), picture, turned, name_band }
}

/// The area of the whole picture fitted into `cell`: a measure that does not depend on cropping.
fn covered(cell: Rect, settings: &PrintSettings, image: (u32, u32)) -> f32 {
    let fitted = PrintSettings { scaling: Scaling::Fit, ..settings.clone() };
    let picture = place(cell, &fitted, image).picture;
    picture.w * picture.h
}
