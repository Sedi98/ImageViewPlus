//! What a print job looks like on paper: the settings the user chooses and the sheets they give.
//! Pure arithmetic, in points (72 per inch) with the origin at the top left of the sheet.

mod plan;
mod range;
mod settings;

pub use plan::{Cell, Plan, PlanError, Rect, Sheet, plan};
pub use settings::{Layout, MAX_COPIES, Margins, Orientation, Paper, PrintSettings, Scaling};

#[cfg(test)]
mod tests;
