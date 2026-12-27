//! Assorted Windows helpers.

use std::path::Path;
use windows::core::{HSTRING, PCWSTR};

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    getrandom::fill(&mut v).expect("OS random generator");
    v
}

/// URL-safe random identifier (base62).
pub fn random_id(len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    random_bytes(len).into_iter().map(|b| CHARS[(b as usize) % 62] as char).collect()
}

/// 128+ bit token for links and API auth.
pub fn random_token() -> String {
    random_id(32)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

pub fn local_time() -> LocalTime {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    LocalTime { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

pub fn local_time_string() -> String {
    let t = local_time();
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// File-name friendly timestamp, e.g. `2026-11-15 22-41-03`.
pub fn file_timestamp() -> String {
    let t = local_time();
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

pub fn sanitize_filename(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { ' ' } else { c })
        .collect();
    let t = cleaned.trim().trim_end_matches('.').to_string();
    if t.is_empty() {
        "Clip".into()
    } else {
        t.chars().take(80).collect()
    }
}

/// Returns a path that does not exist yet by appending " (2)", " (3)", ...
pub fn unique_path(p: &Path) -> std::path::PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    for i in 2..10_000 {
        let c = p.with_file_name(format!("{stem} ({i}).{ext}"));
        if !c.exists() {
            return c;
        }
    }
    p.to_path_buf()
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens Explorer with the file selected, or its folder if the file is gone.
pub fn reveal_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(explorer_args(path, path.exists())).spawn();
}

/// A Direct3D game owns the screen in fullscreen.
pub fn exclusive_fullscreen() -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Explorer reads its command line itself: only the path may be in quotes. With quotes around
/// the whole argument (what `arg` does when there is a space) it opens Documents instead.
fn explorer_args(path: &Path, exists: bool) -> String {
    let shown = if exists { path } else { path.parent().unwrap_or(path) };
    let shown = shown.to_string_lossy().replace('/', "\\");
    if exists {
        format!("/select,\"{shown}\"")
    } else {
        format!("\"{shown}\"")
    }
}

pub fn open_path(path: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Moves a file to the Recycle Bin (user-initiated deletes are recoverable).
pub fn recycle(path: &Path) -> anyhow::Result<()> {
    use windows::Win32::UI::Shell::*;
    let mut from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    from.push(0);
    from.push(0); // double-null terminated list
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 {
        return Err(anyhow::anyhow!("recycle failed ({r})"));
    }
    Ok(())
}

/// Puts a file on the clipboard (CF_HDROP) so it can be pasted into Discord, Explorer, etc.
pub fn copy_file_to_clipboard(path: &Path) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::DROPFILES;
    let wpath: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let header = std::mem::size_of::<DROPFILES>();
    let total = header + wpath.len() * 2;
    unsafe {
        let h: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total)?;
        let p = GlobalLock(h) as *mut u8;
        let df = p as *mut DROPFILES;
        (*df).pFiles = header as u32;
        (*df).fWide = true.into();
        std::ptr::copy_nonoverlapping(wpath.as_ptr() as *const u8, p.add(header), wpath.len() * 2);
        let _ = GlobalUnlock(h);
        OpenClipboard(None)?;
        let _ = EmptyClipboard();
        let r = SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(h.0)));
        let _ = CloseClipboard();
        r?;
    }
    Ok(())
}

pub fn copy_text_to_clipboard(text: &str) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    const CF_UNICODETEXT: u32 = 13;
    let w = wide(text);
    unsafe {
        let h: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2)?;
        let p = GlobalLock(h) as *mut u16;
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        let _ = GlobalUnlock(h);
        OpenClipboard(None)?;
        let _ = EmptyClipboard();
        let r = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(h.0)));
        let _ = CloseClipboard();
        r?;
    }
    Ok(())
}

/// Encrypts a secret for the current Windows user (DPAPI). Used for cloud credentials.
pub fn protect(secret: &str) -> String {
    use windows::Win32::Security::Cryptography::*;
    if secret.is_empty() {
        return String::new();
    }
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: secret.len() as u32, pbData: secret.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        if CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).is_ok() {
            let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as _)));
            return format!("dpapi:{}", hex(&bytes));
        }
    }
    String::new()
}

pub fn unprotect(stored: &str) -> String {
    use windows::Win32::Security::Cryptography::*;
    let Some(h) = stored.strip_prefix("dpapi:") else { return String::new() };
    let Some(bytes) = unhex(h) else { return String::new() };
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        if CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).is_ok() {
            let s = String::from_utf8_lossy(std::slice::from_raw_parts(out.pbData, out.cbData as usize)).into_owned();
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as _)));
            return s;
        }
    }
    String::new()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Working set of this process in bytes (shown in the UI so users can see the footprint).
pub fn process_memory() -> (u64, u64) {
    use windows::Win32::System::ProcessStatus::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
    }
    (c.WorkingSetSize as u64, c.PrivateUsage as u64)
}

/// Gives freed memory back to Windows (heaps keep it otherwise). Called after the recorder
/// stops, when the encoder, audio engine and packet buffers have just been released.
pub fn release_memory() {
    use windows::Win32::System::Memory::{GetProcessHeaps, HeapCompact, SetProcessWorkingSetSizeEx, HEAP_FLAGS, SETPROCESSWORKINGSETSIZEEX_FLAGS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut heaps = [Default::default(); 64];
        let n = (GetProcessHeaps(&mut heaps) as usize).min(heaps.len());
        for h in &heaps[..n] {
            HeapCompact(*h, HEAP_FLAGS(0));
        }
        let _ = SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, SETPROCESSWORKINGSETSIZEEX_FLAGS(0));
    }
}

/// Whether something covers the whole screen, like a game or a film.
pub fn fullscreen_app() -> bool {
    use windows::Win32::UI::Shell::*;
    let state = unsafe { SHQueryUserNotificationState() };
    matches!(state, Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE))
}

/// Restores and focuses the main window of another process.
pub fn bring_to_front(pid: u32) {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn each(h: HWND, p: LPARAM) -> windows::core::BOOL {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // The UI toolkit also keeps an invisible helper window that Windows calls "visible".
        let helper = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0) != 0;
        if pid == p.0 as u32 && !helper && IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map_or(true, |o| o.is_invalid()) {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return false.into();
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(pid as isize));
    }
}

pub fn disk_free(path: &Path) -> Option<(u64, u64)> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            return None;
        }
    }
    let w = wide(&p.to_string_lossy());
    let (mut free, mut total) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None).ok()? };
    Some((free, total))
}

/// Primary LAN IPv4 address (no packets are sent: a UDP "connect" only selects a route).
pub fn lan_ip() -> Option<std::net::Ipv4Addr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // TEST-NET-1, never routed
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

pub fn human_bytes(n: u64) -> String {
    let n = n as f64;
    if n >= 1e9 {
        format!("{:.1} GB", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.0} MB", n / 1e6)
    } else {
        format!("{:.0} KB", n / 1e3)
    }
}

/// Spawns a hidden child process at below-normal priority.
pub fn hidden_command(exe: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    let mut c = std::process::Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    c
}

/// Registers/unregisters the app in HKCU\...\Run (start with Windows).
pub fn set_autostart(enabled: bool, exe: &Path) -> anyhow::Result<()> {
    use windows::Win32::System::Registry::*;
    let key = HSTRING::from("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = HSTRING::from("Clutch");
    unsafe {
        let mut hk = HKEY::default();
        RegCreateKeyExW(HKEY_CURRENT_USER, &key, None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut hk, None).ok()?;
        let r = if enabled {
            let v = wide(&format!("\"{}\" --background", exe.display()));
            RegSetValueExW(hk, &name, None, REG_SZ, Some(std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2)))
        } else {
            let r = RegDeleteValueW(hk, &name);
            if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
                windows::Win32::Foundation::ERROR_SUCCESS
            } else {
                r
            }
        };
        let _ = RegCloseKey(hk);
        r.ok()?;
    }
    Ok(())
}

pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_and_names() {
        assert_eq!(random_id(12).len(), 12);
        assert_ne!(random_token(), random_token());
        assert_eq!(sanitize_filename("VALORANT: ace?"), "VALORANT  ace");
        assert_eq!(sanitize_filename("..."), "Clip");
    }
    #[test]
    fn explorer_gets_only_the_path_in_quotes() {
        let p = Path::new("D:/Videos/Clutch\\VALORANT\\VALORANT 2026-12-27.mp4");
        assert_eq!(explorer_args(p, true), "/select,\"D:\\Videos\\Clutch\\VALORANT\\VALORANT 2026-12-27.mp4\"");
        assert_eq!(explorer_args(p, false), "\"D:\\Videos\\Clutch\\VALORANT\"");
    }
    #[test]
    fn dpapi_roundtrip() {
        let p = protect("secret-token-123");
        assert!(p.starts_with("dpapi:"));
        assert!(!p.contains("secret"));
        assert_eq!(unprotect(&p), "secret-token-123");
    }
}
