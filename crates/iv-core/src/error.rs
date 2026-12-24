//! The error type the whole workspace shares.

use std::fmt;
use std::io;

#[derive(Debug)]
pub enum Error {
    /// The bytes are not of this decoder's format; the next one may take them.
    NotThisFormat,
    /// No decoder understands the file.
    Unsupported,
    /// A pixel buffer whose sides and data do not agree.
    InvalidBuffer(String),
    Io(io::Error),
    /// The message is shown to the user as it is.
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotThisFormat => f.write_str("not the format of this decoder"),
            Self::Unsupported => f.write_str(iv_i18n::t("codec.no_decoder")),
            Self::InvalidBuffer(why) => write!(f, "bad pixel buffer: {why}"),
            Self::Io(e) => e.fmt(f),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_shown_without_a_prefix() {
        assert_eq!(Error::Other("name: reason".into()).to_string(), "name: reason");
        assert_eq!(Error::Unsupported.to_string(), "no decoder for this file");
        assert!(Error::InvalidBuffer("short".into()).to_string().ends_with("short"));
    }

    #[test]
    fn io_errors_convert_and_keep_their_message() {
        let e = Error::from(io::Error::other("disk gone"));
        assert!(matches!(e, Error::Io(_)));
        assert_eq!(e.to_string(), "disk gone");
        assert!(std::error::Error::source(&e).is_some());
    }
}
