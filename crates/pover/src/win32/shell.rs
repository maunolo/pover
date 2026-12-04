//! Known folders and local time.

use std::path::PathBuf;

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// The user's Documents folder (follows OneDrive and other redirections).
pub fn documents() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const _));
        path
    }
}

/// Local date and time of an epoch-milliseconds instant: (year, month, day, hour, minute).
pub fn local_time(ms: u64) -> Option<(u16, u16, u16, u16, u16)> {
    // FILETIME counts 100 ns steps since 1601.
    let ticks = ms.checked_mul(10_000)?.checked_add(116_444_736_000_000_000)?;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    unsafe {
        let mut utc = SYSTEMTIME::default();
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        let mut local = SYSTEMTIME::default();
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
        Some((local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute))
    }
}

/// "04/12/2026 21:05" (day first).
pub fn date_time(ms: u64) -> String {
    local_time(ms).map(|(y, mo, d, h, mi)| format!("{d:02}/{mo:02}/{y} {h:02}:{mi:02}")).unwrap_or_default()
}

/// "04/12".
pub fn day_month(ms: u64) -> String {
    local_time(ms).map(|(_, mo, d, _, _)| format!("{d:02}/{mo:02}")).unwrap_or_default()
}
