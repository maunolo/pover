//! Known folders, local time, and whether a program is running.

use std::path::PathBuf;

use windows::Win32::Foundation::{CloseHandle, FILETIME, SYSTEMTIME};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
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

/// Whether a process runs one of these programs (file names, any case).
pub fn running(exe_names: &[String]) -> bool {
    if exe_names.is_empty() {
        return false;
    }
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if exe_names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                found = true;
                break;
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

/// Windows' folder picker, on its own thread (it runs its own message loop): the folder picked, or none when the
/// player cancels. `start`: the folder it opens in, when it exists.
pub fn pick_folder(title: &str, start: Option<PathBuf>) -> futures::channel::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = futures::channel::oneshot::channel();
    let title = windows::core::HSTRING::from(title);
    std::thread::spawn(move || {
        let _ = tx.send(unsafe { folder_dialog(&title, start) });
    });
    rx
}

unsafe fn folder_dialog(title: &windows::core::HSTRING, start: Option<PathBuf>) -> Option<PathBuf> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH,
    };

    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    let picked = (|| -> windows::core::Result<Option<PathBuf>> {
        let dialog: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }?;
        unsafe {
            let options = dialog.GetOptions()?;
            dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(title)?;
            if let Some(dir) = start.filter(|d| d.is_dir()) {
                let path = windows::core::HSTRING::from(dir.as_os_str());
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None) {
                    let _ = dialog.SetFolder(&item);
                }
            }
            // Cancelled: an error result.
            if dialog.Show(None).is_err() {
                return Ok(None);
            }
            let item = dialog.GetResult()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(name.0 as *const _));
            Ok(path)
        }
    })();
    if com {
        unsafe { CoUninitialize() };
    }
    picked.unwrap_or_else(|e| {
        log::warn!("folder picker: {e}");
        None
    })
}
