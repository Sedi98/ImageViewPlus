use std::fmt;

#[derive(Debug)]
pub enum RenderError {
    /// No GPU adapter, not even the software fallback.
    NoAdapter,
    Device(String),
    /// The render target would be re-encoded by the hardware (sRGB formats).
    UnsupportedTarget(String),
    /// `render` before any `set_image`.
    NoImage,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no GPU adapter available"),
            Self::Device(m) => write!(f, "GPU device error: {m}"),
            Self::UnsupportedTarget(m) => write!(f, "unsupported render target: {m}"),
            Self::NoImage => write!(f, "no image uploaded"),
        }
    }
}

impl std::error::Error for RenderError {}
