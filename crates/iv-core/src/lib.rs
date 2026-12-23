//! Domain types and abstractions. Depends on nothing else in the workspace except `iv-hdr`.
pub mod animation;
pub mod codec;
pub mod error;
pub mod pixel;
pub mod print;
pub mod trash;

pub use animation::{Animation, AnimationFrame};
pub use codec::{Decoded, Decoder, Decoders, HdrInfo};
pub use error::{Error, Result};
pub use pixel::{MAX_IMAGE_BYTES, PixelBuffer, PixelFormat, fits};
pub use print::{PrintBackend, printer_names};
pub use trash::FileTrash;
pub use iv_hdr::TransferFunction;
