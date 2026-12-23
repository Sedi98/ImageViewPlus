use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt as _;
use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, GetMonitorInfoW, HDC, MONITORINFO, MONITORINFOEXW};
use windows_sys::Win32::UI::ColorSystem::GetICMProfileW;

/// Longest profile path asked for, in UTF-16 units.
const PATH_UNITS: usize = 1024;

/// A device context that is deleted when dropped.
struct DeviceContext(HDC);

impl DeviceContext {
    /// For the display device named by the NUL-terminated `device`.
    fn for_device(device: &[u16]) -> Option<Self> {
        assert!(device.contains(&0));
        // SAFETY: `device` is NUL-terminated; the other arguments are optional and null.
        let dc = unsafe { CreateDCW(device.as_ptr(), device.as_ptr(), ptr::null(), ptr::null()) };
        (!dc.is_null()).then_some(Self(dc))
    }
}

impl Drop for DeviceContext {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateDCW` and is deleted once.
        unsafe { DeleteDC(self.0) };
    }
}

/// The GDI device name (`\\.\DISPLAY1`) of a monitor.
fn device_name(monitor: u64) -> Option<[u16; 32]> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `cbSize` says the structure behind the pointer is the extended one, and the pointer
    // is derived from the whole of it. A stale or invalid handle only makes the call fail.
    let ok = unsafe { GetMonitorInfoW(monitor as usize as _, (&raw mut info).cast::<MONITORINFO>()) };
    (ok != 0).then_some(info.szDevice)
}

pub fn profile_path(monitor: u64) -> Option<PathBuf> {
    let dc = DeviceContext::for_device(&device_name(monitor)?)?;
    let mut path = [0u16; PATH_UNITS];
    let mut units = PATH_UNITS as u32;
    // SAFETY: `units` is the capacity of `path`, and the context is alive.
    let ok = unsafe { GetICMProfileW(dc.0, &mut units, path.as_mut_ptr()) };
    if ok == 0 {
        return None;
    }
    let end = path.iter().position(|&u| u == 0)?;
    (end > 0).then(|| PathBuf::from(OsString::from_wide(&path[..end])))
}

#[cfg(test)]
pub fn primary_monitor() -> u64 {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    // SAFETY: takes its argument by value.
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    monitor as usize as u64
}
