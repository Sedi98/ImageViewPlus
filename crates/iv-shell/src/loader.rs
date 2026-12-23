use std::path::{Path, PathBuf};
use std::sync::Arc;

use iv_core::{Animation, Decoders, HdrInfo, PixelBuffer, PixelFormat};
use iv_hdr::Levels;
use iv_render::BackgroundPyramid;

use crate::FolderList;

/// Error text of a load that stopped because a newer request replaced it.
pub const CANCELLED: &str = "cancelled";

/// A decoded file together with its folder, ready to hand to the UI thread.
#[derive(Debug)]
pub struct Loaded {
    pub path: PathBuf,
    pub folder: FolderList,
    /// Size of the file on disk.
    pub bytes: u64,
    /// The image; the first frame when animated.
    pub buffer: Arc<PixelBuffer>,
    pub animation: Option<Animation>,
    /// How to read a float buffer; the default for 8-bit, which ignores it.
    pub hdr: HdrInfo,
    /// Brightness of a float buffer, measured here so the UI thread does not have to.
    pub peak: Option<Levels>,
    /// Mip levels of a still picture, built here too.
    pub pyramid: Option<BackgroundPyramid>,
}

/// Read and decode `path`. Runs off the UI thread. `folder` is the list the file belongs to;
/// pass `None` for a file opened from outside it and the folder is scanned here.
/// `superseded` is polled between steps (read, decode, folder scan); once it says yes the work
/// stops with `Err(CANCELLED)`. A decode already running is not interrupted (the codecs cannot be).
/// A failure leaves everything as it was, so a bad file never loses the current image.
pub fn load(
    decoders: &Decoders,
    path: &Path,
    folder: Option<FolderList>,
    superseded: &dyn Fn() -> bool,
) -> Result<Loaded, String> {
    if superseded() {
        return Err(CANCELLED.into());
    }
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let decoded = match decoders.decode_file(path).map_err(|e| e.to_string())? {
        Some(decoded) => decoded,
        None => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            if superseded() {
                return Err(CANCELLED.into());
            }
            decoders.decode(&bytes).map_err(|e| e.to_string())?
        }
    };
    if superseded() {
        return Err(CANCELLED.into());
    }
    let folder = folder
        .and_then(|mut f| f.select(path).then_some(f))
        .unwrap_or_else(|| {
            FolderList::scan(path, |ext| decoders.supports_extension(ext))
                .unwrap_or_else(|_| FolderList::single(path))
        });
    let peak = (decoded.pixels.format() != PixelFormat::Rgba8)
        .then(|| iv_render::measure_levels(&decoded.pixels));
    // share frame 0 instead of keeping it twice
    let buffer = match &decoded.animation {
        Some(a) => a.frames[0].buffer.clone(),
        None => Arc::new(decoded.pixels),
    };
    // an animation is drawn without mips
    let pyramid = (decoded.animation.is_none() && !superseded()).then(|| iv_render::prepare_pyramid(&buffer)).flatten();
    Ok(Loaded {
        peak,
        pyramid,
        path: path.to_path_buf(),
        bytes: size,
        folder,
        buffer,
        animation: decoded.animation,
        hdr: decoded.hdr.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_superseded_load_stops_before_touching_the_file() {
        let decoders = Decoders::new();
        let r = load(&decoders, Path::new("does-not-exist.png"), None, &|| true);
        assert_eq!(r.unwrap_err(), CANCELLED);
    }

    #[test]
    fn supersession_is_checked_again_after_the_read() {
        let dir = std::env::temp_dir().join("iv-loader-cancel-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.bin");
        std::fs::write(&file, b"x").unwrap();
        let polls = Cell::new(0);
        // first poll (before the read) says no, the second (after it) says yes
        let r = load(&Decoders::new(), &file, None, &|| {
            polls.set(polls.get() + 1);
            polls.get() > 1
        });
        assert_eq!(r.unwrap_err(), CANCELLED);
        assert_eq!(polls.get(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }
}
