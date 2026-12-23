//! Which colour conversion the window's monitor calls for.

use iv_color::DisplayTransform;

#[derive(Default)]
pub struct ScreenProfile {
    monitor: Option<u64>,
    stale: bool,
    icc: Option<Vec<u8>>,
}

impl ScreenProfile {
    /// Read the profile again at the next [`Self::poll`]. Windows announces no profile change to
    /// us, so this is called each time the window is activated.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// `Some` with the new conversion when the monitor's profile changed. The profile is read only
    /// for a new monitor or after [`Self::invalidate`].
    pub fn poll(&mut self, monitor: Option<u64>) -> Option<Option<DisplayTransform>> {
        self.poll_with(monitor, iv_display_win::profile)
    }

    fn poll_with(
        &mut self,
        monitor: Option<u64>,
        read: impl FnOnce(u64) -> Option<Vec<u8>>,
    ) -> Option<Option<DisplayTransform>> {
        let ask = std::mem::take(&mut self.stale) || monitor != self.monitor;
        self.monitor = monitor;
        if !ask {
            return None;
        }
        let icc = monitor.and_then(read);
        if icc == self.icc {
            return None;
        }
        // an unusable profile is treated as sRGB
        let display = icc.as_deref().and_then(|p| DisplayTransform::from_icc(p).ok().flatten());
        self.icc = icc;
        Some(display)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moxcms::ColorProfile;

    fn p3() -> Option<Vec<u8>> {
        ColorProfile::new_display_p3().encode().ok()
    }

    #[test]
    fn the_profile_is_read_on_a_new_monitor_and_after_invalidation_only() {
        let mut s = ScreenProfile::default();
        assert!(matches!(s.poll_with(Some(1), |_| p3()), Some(Some(_))));
        assert!(s.poll_with(Some(1), |_| panic!("same monitor")).is_none());
        s.invalidate();
        assert!(s.poll_with(Some(1), |_| p3()).is_none(), "read again, same profile");
        assert!(s.poll_with(Some(1), |_| panic!("read once per invalidation")).is_none());
        s.invalidate();
        assert!(matches!(s.poll_with(Some(1), |_| None), Some(None)), "the profile was removed");
    }

    #[test]
    fn a_broken_profile_means_srgb() {
        let mut s = ScreenProfile::default();
        assert!(matches!(s.poll_with(Some(1), |_| Some(b"junk".to_vec())), Some(None)));
    }
}
