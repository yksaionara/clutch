//! Process snapshot helpers.
//!
//! Uses a Toolhelp snapshot only: Clutch never opens handles to other processes (games
//! protected by anti-cheat in particular), it only reads the system-wide process list.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;

#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

pub fn snapshot() -> Vec<ProcInfo> {
    let mut out = Vec::with_capacity(256);
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                out.push(ProcInfo {
                    pid: e.th32ProcessID,
                    parent: e.th32ParentProcessID,
                    exe: String::from_utf16_lossy(&e.szExeFile[..end]),
                });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn exe_of(pid: u32, procs: &[ProcInfo]) -> Option<String> {
    procs.iter().find(|p| p.pid == pid).map(|p| p.exe.clone())
}

/// Discord ships under many names: PTB/Canary, renamed or modded builds ("Discord Obsidian"),
/// and third-party clients. A "Discord" source should record whichever one you use.
pub fn is_discord(exe: &str) -> bool {
    let e = exe.to_ascii_lowercase();
    let e = e.strip_suffix(".exe").unwrap_or(&e);
    const CLIENTS: &[&str] = &["vesktop", "legcord", "armcord", "webcord", "equibop", "goofcord", "dorion", "lightcord"];
    const TOOLS: &[&str] = &["setup", "update", "helper", "install", "hook"];
    CLIENTS.contains(&e) || (e.starts_with("discord") && !TOOLS.iter().any(|t| e.contains(t)))
}

/// True if process `exe` is the application a source was configured for.
pub fn same_app(wanted: &str, exe: &str) -> bool {
    wanted.eq_ignore_ascii_case(exe) || (is_discord(wanted) && is_discord(exe))
}

/// True if `pid` is `root` or one of its descendants.
pub fn in_tree(root: u32, mut pid: u32, procs: &[ProcInfo]) -> bool {
    for _ in 0..32 {
        if pid == root {
            return true;
        }
        match procs.iter().find(|p| p.pid == pid) {
            Some(p) if p.parent != 0 && p.parent != pid => pid = p.parent,
            _ => return false,
        }
    }
    false
}

/// Path of a process image, without opening a handle to the process.
pub fn image_path(pid: u32) -> Option<String> {
    #[repr(C)]
    struct IdInfo {
        pid: usize,
        len: u16,
        max: u16,
        buf: *mut u16,
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(class: i32, info: *mut std::ffi::c_void, len: u32, ret: *mut u32) -> i32;
    }
    const SYSTEM_PROCESS_ID_INFORMATION: i32 = 88;
    let mut buf = vec![0u16; 1024];
    let mut info = IdInfo { pid: pid as usize, len: 0, max: 2048, buf: buf.as_mut_ptr() };
    let st = unsafe { NtQuerySystemInformation(SYSTEM_PROCESS_ID_INFORMATION, &mut info as *mut _ as *mut _, std::mem::size_of::<IdInfo>() as u32, std::ptr::null_mut()) };
    (st >= 0).then(|| String::from_utf16_lossy(&buf[..info.len as usize / 2]))
}

/// Finds the "root" processes for an executable name: instances whose parent is not the same
/// executable. Capturing a root with "include process tree" also captures all its children,
/// which is what makes multi-process apps such as Discord or Chrome work.
/// Returned roots are ordered by tree size (largest first).
pub fn roots_for_exe(exe: &str, procs: &[ProcInfo]) -> Vec<u32> {
    let matches: Vec<&ProcInfo> = procs.iter().filter(|p| same_app(exe, &p.exe)).collect();
    let mut roots: Vec<(u32, usize)> = matches
        .iter()
        .filter(|p| {
            let parent_exe = procs.iter().find(|q| q.pid == p.parent).map(|q| q.exe.as_str());
            !parent_exe.map(|e| same_app(exe, e)).unwrap_or(false)
        })
        .map(|p| (p.pid, tree_size(p.pid, procs)))
        .collect();
    roots.sort_by(|a, b| b.1.cmp(&a.1));
    roots.into_iter().map(|r| r.0).collect()
}

fn tree_size(pid: u32, procs: &[ProcInfo]) -> usize {
    let mut count = 1;
    let mut stack = vec![pid];
    let mut guard = 0;
    while let Some(p) = stack.pop() {
        guard += 1;
        if guard > 4096 {
            break;
        }
        for c in procs.iter().filter(|q| q.parent == p && q.pid != p) {
            count += 1;
            stack.push(c.pid);
        }
    }
    count
}

pub fn is_alive(pid: u32, procs: &[ProcInfo]) -> bool {
    procs.iter().any(|p| p.pid == pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, exe: &str) -> ProcInfo {
        ProcInfo { pid, parent, exe: exe.into() }
    }

    #[test]
    fn a_discord_source_finds_modded_clients() {
        let ps = [p(1, 0, "explorer.exe"), p(10, 1, "Discord Obsidian.exe"), p(11, 10, "Discord Obsidian.exe"), p(12, 10, "Discord Obsidian.exe"), p(20, 1, "Spotify.exe")];
        assert_eq!(roots_for_exe("Discord.exe", &ps), [10]);
        assert_eq!(roots_for_exe("spotify.exe", &ps), [20]);
        assert!(is_discord("DiscordCanary.exe") && is_discord("Vesktop.exe"));
        assert!(!is_discord("DiscordSystemHelper.exe") && !is_discord("chrome.exe"));
        assert!(in_tree(10, 12, &ps) && !in_tree(10, 20, &ps));
    }

    #[test]
    fn image_path_of_own_process() {
        let path = image_path(std::process::id()).unwrap().to_ascii_lowercase();
        assert!(path.starts_with(r"\device\") && path.ends_with(".exe"), "{path}");
    }
}
