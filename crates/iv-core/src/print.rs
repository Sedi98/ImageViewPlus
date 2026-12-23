//! The platform's printing, seen from the rest of the program.

use std::path::Path;

use crate::Result;

pub trait PrintBackend: Send + Sync {
    /// Names of the installed printers.
    fn printers(&self) -> Result<Vec<String>>;
    fn print_pdf(&self, printer: &str, pdf: &Path) -> Result<()>;
}

/// Printer names from a listing with one a line: trimmed, no blanks, no repeats, order kept.
pub fn printer_names(listing: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in listing.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if !names.iter().any(|name| name == line) {
            names.push(line.to_owned());
        }
    }
    names
}
