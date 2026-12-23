//! Running the programs a user has configured. No shell is involved.
use std::io;
use std::process::{Command, Stdio};

/// Stands for the file's path in an argument template.
pub const FILE_PLACEHOLDER: &str = "{file}";

/// Splits `template` at whitespace (double quotes group, `""` is an empty argument) and then puts
/// `file` in place of the placeholder, so that a file name can never add arguments.
pub fn arguments(template: &str, file: &str) -> Vec<String> {
    let mut out = Vec::new();
    // `None` between arguments: an empty quoted one still has to be kept
    let mut current: Option<String> = None;
    let mut quoted = false;
    for c in template.chars() {
        if c == '"' {
            quoted = !quoted;
            current.get_or_insert_default();
        } else if c.is_whitespace() && !quoted {
            out.extend(current.take());
        } else {
            current.get_or_insert_default().push(c);
        }
    }
    out.extend(current);
    out.into_iter().map(|a| a.replace(FILE_PLACEHOLDER, file)).collect()
}

/// Starts `executable` detached, without standard streams, and does not wait for it.
pub fn start(executable: &str, arguments: &[String]) -> io::Result<()> {
    let child = Command::new(executable)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Unix keeps a finished child as a zombie until somebody collects it
    #[cfg(unix)]
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    #[cfg(not(unix))]
    drop(child);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_splits_and_quotes_group() {
        assert_eq!(arguments("  -a \t b  ", "f"), ["-a", "b"]);
        assert_eq!(arguments(r#""a b" --title="x y" """#, "f"), ["a b", "--title=x y", ""]);
        assert_eq!(arguments("", "f"), Vec::<String>::new());
    }

    #[test]
    fn the_file_never_adds_arguments() {
        let file = r#"C:\My "Photos"\a b.png"#;
        assert_eq!(arguments("{file}", file), [file]);
        assert_eq!(arguments("--in={file} -v", file), [format!("--in={file}"), "-v".into()]);
        assert_eq!(arguments("-x", file), ["-x"]);
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        assert!(start("definitely-not-a-program-iv", &[]).is_err());
    }
}
