//! Decoders and the ordered list that picks the one for a file.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use iv_hdr::TransferFunction;

use crate::{Animation, Error, PixelBuffer, Result};

/// Turns the bytes of one family of formats into pixels.
pub trait Decoder: Send + Sync {
    /// Unique within a list.
    fn name(&self) -> &'static str;
    /// Lower case with the dot, `".png"`.
    fn extensions(&self) -> &[&'static str];
    /// [`Error::NotThisFormat`] only for bytes of another format; a damaged file of this
    /// decoder's format is an ordinary error.
    fn decode(&self, bytes: &[u8]) -> Result<Decoded>;
    /// [`decode`](Self::decode) straight from the disk, for formats whose files are too big to hold
    /// in memory beside their pixels. [`Error::NotThisFormat`] (the default) leaves the file to
    /// `decode`.
    fn decode_file(&self, _path: &Path) -> Result<Decoded> {
        Err(Error::NotThisFormat)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    /// [`Decoder::name`] of the one that read it.
    pub decoder: &'static str,
    /// The first frame of an animation.
    pub pixels: PixelBuffer,
    /// `Some` for float output.
    pub hdr: Option<HdrInfo>,
    /// The embedded profile has been applied already and must not be applied again.
    pub colour_converted: bool,
    /// `Some` when there is more than one frame.
    pub animation: Option<Animation>,
}

impl Decoded {
    /// A still 8-bit picture with nothing converted; the other fields are set by whoever differs.
    pub fn new(decoder: &'static str, pixels: PixelBuffer) -> Self {
        Self { decoder, pixels, hdr: None, colour_converted: false, animation: None }
    }
}

/// How to read float pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HdrInfo {
    pub transfer: TransferFunction,
    /// 0 when the file declares none.
    pub peak_nits: f64,
}

/// Decoders in the order they are asked.
#[derive(Default)]
pub struct Decoders {
    list: Vec<Box<dyn Decoder>>,
}

impl Decoders {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, decoder: Box<dyn Decoder>) -> Result<()> {
        if self.list.iter().any(|d| d.name() == decoder.name()) {
            return Err(Error::Other(format!("a decoder named {} is already there", decoder.name())));
        }
        self.list.push(decoder);
        Ok(())
    }

    /// The first decoder that does not answer [`Error::NotThisFormat`] decides.
    pub fn decode(&self, bytes: &[u8]) -> Result<Decoded> {
        self.ask(|decoder| decoder.decode(bytes))
    }

    /// The file at `path` through a decoder that reads it piece by piece; `None` when none does,
    /// and its bytes are for [`decode`](Self::decode).
    pub fn decode_file(&self, path: &Path) -> Result<Option<Decoded>> {
        match self.ask(|decoder| decoder.decode_file(path)) {
            Err(Error::Unsupported) => Ok(None),
            decided => decided.map(Some),
        }
    }

    fn ask(&self, read: impl Fn(&dyn Decoder) -> Result<Decoded>) -> Result<Decoded> {
        for decoder in &self.list {
            // a decoder holds no state that a panic could leave half changed
            match catch_unwind(AssertUnwindSafe(|| read(decoder.as_ref()))) {
                Ok(Err(Error::NotThisFormat)) => {}
                Ok(decided) => return decided,
                Err(_) => return Err(Error::Other("the decoder failed on this file".into())),
            }
        }
        Err(Error::Unsupported)
    }

    /// Whether some decoder reads files with this extension (with its dot, any case).
    pub fn supports_extension(&self, extension: &str) -> bool {
        self.list.iter().flat_map(|d| d.extensions()).any(|e| e.eq_ignore_ascii_case(extension))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PixelFormat;

    #[derive(Clone, Copy)]
    enum Answer {
        Decline,
        Read,
        Fail,
        Panic,
    }

    struct Fake(&'static str, Answer);

    impl Decoder for Fake {
        fn name(&self) -> &'static str {
            self.0
        }
        fn extensions(&self) -> &[&'static str] {
            &[".fake"]
        }
        fn decode(&self, _: &[u8]) -> Result<Decoded> {
            match self.1 {
                Answer::Decline => Err(Error::NotThisFormat),
                Answer::Read => Ok(Decoded::new(self.0, PixelBuffer::new(1, 1, PixelFormat::Rgba8, vec![0; 4])?)),
                Answer::Fail => Err(Error::Other("damaged".into())),
                Answer::Panic => panic!("boom"),
            }
        }
    }

    fn list(fakes: &[(&'static str, Answer)]) -> Decoders {
        let mut all = Decoders::new();
        for &(name, answer) in fakes {
            all.add(Box::new(Fake(name, answer))).unwrap();
        }
        all
    }

    #[test]
    fn the_first_that_does_not_decline_decides_in_the_order_added() {
        use Answer::*;
        assert_eq!(list(&[("a", Decline), ("b", Read), ("c", Read)]).decode(b"").unwrap().decoder, "b");
        assert!(matches!(list(&[("a", Fail), ("b", Read)]).decode(b""), Err(Error::Other(m)) if m == "damaged"));
    }

    #[test]
    fn a_panic_is_a_failed_open_and_ends_the_search() {
        use Answer::*;
        let r = list(&[("a", Panic), ("b", Read)]).decode(b"");
        assert!(matches!(r, Err(Error::Other(m)) if m == "the decoder failed on this file"));
    }

    #[test]
    fn nobody_answering_is_unsupported() {
        assert!(matches!(list(&[("a", Answer::Decline)]).decode(b""), Err(Error::Unsupported)));
        assert!(matches!(Decoders::new().decode(b""), Err(Error::Unsupported)));
    }

    #[test]
    fn names_are_unique_and_extensions_ignore_case() {
        let mut all = list(&[("a", Answer::Read)]);
        assert!(all.add(Box::new(Fake("a", Answer::Read))).is_err());
        assert!(all.supports_extension(".FAKE") && all.supports_extension(".fake"));
        assert!(!all.supports_extension("fake") && !all.supports_extension(".png"));
    }
}
