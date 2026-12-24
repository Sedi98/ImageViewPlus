//! Printing through CUPS (Linux, macOS): its own `lpstat` and `lp` programs, run without a shell,
//! so no printer or file name is ever read as a command.
//!
//! `lp` hands the PDF to the print queue, which takes a copy; "sent" means queued, not printed. The
//! job takes the queue's default settings.

use iv_i18n::{t, tf};
use iv_core::{Error, PrintBackend, Result, printer_names};
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const MISSING: &str = "print.no_cups";

#[derive(Debug, Default, Clone, Copy)]
pub struct CupsPrintProvider;

fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    // messages in English, like the rest of the program
    command.env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    command
}

/// The command that lists the destinations, one name per line.
pub fn list_command() -> Command {
    let mut list = command("lpstat");
    list.arg("-e");
    list
}

/// The command that queues `pdf` for `printer`.
pub fn print_command(printer: &str, pdf: &Path) -> Command {
    let mut print = command("lp");
    // `--`: a file name that starts with a dash is still a file name
    print.arg("-d").arg(printer).arg("--").arg(pdf);
    print
}

fn run(what: &str, mut command: Command) -> Result<Output> {
    let out = command.output().map_err(|e| match e.kind() {
        ErrorKind::NotFound => Error::Other(format!("{what}: {}", t(MISSING))),
        _ => Error::Other(format!("{what}: {e}")),
    })?;
    if out.status.success() {
        return Ok(out);
    }
    let detail = String::from_utf8_lossy(&out.stderr);
    let detail = match detail.trim().lines().next() {
        Some(line) => line.to_owned(),
        None => format!("exit code {:?}", out.status.code()),
    };
    Err(Error::Other(format!("{what}: {detail}")))
}

impl PrintBackend for CupsPrintProvider {
    fn printers(&self) -> Result<Vec<String>> {
        let out = run(t("print.cannot_list"), list_command())?;
        Ok(printer_names(&String::from_utf8_lossy(&out.stdout)))
    }

    fn print_pdf(&self, printer: &str, pdf: &Path) -> Result<()> {
        if printer.trim().is_empty() || printer.chars().any(char::is_control) {
            return Err(Error::Other(tf("print.bad_printer", &[("name", &format!("{printer:?}"))])));
        }
        if !pdf.is_file() {
            return Err(Error::Other(tf("print.missing_file", &[("path", &pdf.display())])));
        }
        run(t("print.cannot_print"), print_command(printer, pdf)).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(command: &Command) -> Vec<String> {
        command.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn names_and_paths_are_arguments_of_their_own() {
        let print = print_command("Office; rm -rf /", Path::new("-o a b.pdf"));
        assert_eq!(print.get_program(), "lp");
        assert_eq!(args(&print), ["-d", "Office; rm -rf /", "--", "-o a b.pdf"]);
        assert_eq!(args(&list_command()), ["-e"]);
    }

    #[test]
    fn a_missing_program_says_what_to_install() {
        let error = run("cannot print", command("iv-no-such-program")).unwrap_err();
        assert!(error.to_string().contains(t(MISSING)), "{error}");
    }

    #[test]
    fn a_bad_name_or_a_missing_file_is_refused_before_anything_runs() {
        let printer = CupsPrintProvider;
        assert!(printer.print_pdf("a\nb", Path::new("Cargo.toml")).unwrap_err().to_string().contains("usable"));
        assert!(printer.print_pdf("p", Path::new("no-such.pdf")).unwrap_err().to_string().contains("does not exist"));
    }
}
