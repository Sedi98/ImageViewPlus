//! Windows printing without FFI (the workspace forbids `unsafe`): printers come from PowerShell,
//! a job is a PDF handed to the program Windows has registered for PDF with the `PrintTo` verb.
//!
//! Consequences, by design: the job takes the printer's default settings (no duplex, tray or
//! per-job colour), it needs a PDF program that supports `PrintTo`, and "sent" means handed over,
//! not printed. Nothing is interpolated into a script: the printer name and file path travel in
//! environment variables, so no name can inject a command.

use iv_i18n::{t, tf};
use iv_core::{Error, PrintBackend, Result, printer_names};
use std::path::Path;
use std::process::{Command, Output, Stdio};

const LIST_SCRIPT: &str = "Get-Printer | ForEach-Object { $_.Name }";
const PRINT_SCRIPT: &str = "Start-Process -FilePath $env:IV_PDF -Verb PrintTo -ArgumentList ('\"' + $env:IV_PRINTER + '\"') -WindowStyle Hidden -ErrorAction Stop";
const PRINTER_ENV: &str = "IV_PRINTER";
const PDF_ENV: &str = "IV_PDF";

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsPrintProvider;

fn powershell(script: &str) -> Command {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        // the viewer has no console; without this PowerShell would open (flash) its own
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// The command that lists printer names, one per line.
pub fn list_command() -> Command {
    powershell(LIST_SCRIPT)
}

/// The command that sends `pdf` to `printer`.
pub fn print_command(printer: &str, pdf: &Path) -> Command {
    let mut c = powershell(PRINT_SCRIPT);
    c.env(PRINTER_ENV, printer).env(PDF_ENV, pdf);
    c
}

/// A printer name the script may carry: non-empty, no control characters, no double quote
/// (it is wrapped in quotes for the PDF program).
pub fn valid_printer_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(|c| c.is_control() || c == '"')
}

fn failure(what: &str, out: &Output) -> Error {
    let detail = String::from_utf8_lossy(&out.stderr);
    let detail = detail.trim();
    let detail = if detail.is_empty() { format!("exit code {:?}", out.status.code()) } else { detail.lines().next().unwrap_or("").to_owned() };
    Error::Other(format!("{what}: {detail}"))
}

impl PrintBackend for WindowsPrintProvider {
    fn printers(&self) -> Result<Vec<String>> {
        let out = list_command().output().map_err(|e| Error::Other(format!("{}: {e}", t("print.cannot_list"))))?;
        if !out.status.success() {
            return Err(failure(t("print.cannot_list"), &out));
        }
        Ok(printer_names(&String::from_utf8_lossy(&out.stdout)))
    }

    fn print_pdf(&self, printer: &str, pdf: &Path) -> Result<()> {
        if !valid_printer_name(printer) {
            return Err(Error::Other(tf("print.bad_printer", &[("name", &format!("{printer:?}"))])));
        }
        if !pdf.is_file() {
            return Err(Error::Other(tf("print.missing_file", &[("path", &pdf.display())])));
        }
        let out = print_command(printer, pdf).output().map_err(|e| Error::Other(tf("print.cannot_start", &[("error", &e)])))?;
        if out.status.success() { Ok(()) } else { Err(failure(t("print.needs_pdf_program"), &out)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn parses_names() {
        assert_eq!(printer_names("  HP LaserJet \r\n\r\nMicrosoft Print to PDF\nHP LaserJet\n"), ["HP LaserJet", "Microsoft Print to PDF"]);
        assert!(printer_names("\n  \n").is_empty());
    }

    #[test]
    fn names_are_checked() {
        assert!(valid_printer_name("Office \\\\server\\HP-1"));
        for bad in ["", "   ", "a\"b", "a\nb", "a\u{0}b"] {
            assert!(!valid_printer_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn name_and_path_never_enter_the_script() {
        let hostile = "x\"; Remove-Item C:\\ -Recurse; \"";
        let c = print_command(hostile, Path::new("C:\\a b\\p.pdf"));
        let args: Vec<_> = c.get_args().collect();
        assert!(args.iter().all(|a| !a.to_string_lossy().contains("Remove-Item")), "script is constant");
        let envs: Vec<_> = c.get_envs().collect();
        assert!(envs.contains(&(OsStr::new(PRINTER_ENV), Some(OsStr::new(hostile)))));
        assert!(envs.contains(&(OsStr::new(PDF_ENV), Some(OsStr::new("C:\\a b\\p.pdf")))));
    }

    #[test]
    fn hostile_name_is_refused_before_anything_runs() {
        let p = WindowsPrintProvider;
        let tmp = std::env::temp_dir().join("iv-print-win-test.pdf");
        std::fs::write(&tmp, b"%PDF-1.4").unwrap();
        assert!(p.print_pdf("a\"b", &tmp).is_err());
        assert!(p.print_pdf("Printer", Path::new("Z:\\no\\such.pdf")).is_err());
        let _ = std::fs::remove_file(tmp);
    }
}
