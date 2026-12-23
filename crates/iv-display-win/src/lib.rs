//! What Windows knows about a monitor's colour: the ICC profile associated with it.
//!
//! With Advanced Color (HDR or automatic colour management) on, Windows converts application
//! output itself and reports "no profile" or sRGB here, so nothing is corrected twice.

#[cfg(windows)]
#[allow(unsafe_code)]
mod ffi;

use std::path::PathBuf;

/// Real display profiles are a few KB to a few MB.
const MAX_PROFILE_BYTES: u64 = 16 * 1024 * 1024;

/// The file of the ICC profile of the monitor `monitor` (an `HMONITOR`). `None` when there is
/// none, the handle is stale, or the platform is not Windows.
pub fn profile_path(monitor: u64) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        ffi::profile_path(monitor)
    }
    #[cfg(not(windows))]
    {
        let _ = monitor;
        None
    }
}

/// The contents of [`profile_path`].
pub fn profile(monitor: u64) -> Option<Vec<u8>> {
    let path = profile_path(monitor)?;
    let size = std::fs::metadata(&path).ok()?.len();
    (size <= MAX_PROFILE_BYTES).then(|| std::fs::read(path).ok())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_handle_that_is_no_monitor_has_no_profile() {
        assert_eq!(super::profile(0), None);
        assert_eq!(super::profile(u64::MAX), None);
    }

    /// Prints what this machine reports: `cargo test -p iv-display-win -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "depends on the monitor"]
    fn report_primary_monitor() {
        let monitor = super::ffi::primary_monitor();
        let path = super::profile_path(monitor);
        println!("monitor {monitor:#x}: {path:?}, {:?} bytes", super::profile(monitor).map(|p| p.len()));
    }
}
