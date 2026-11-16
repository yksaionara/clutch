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

/// Finds the "root" processes for an executable name: instances whose parent is not the same
/// executable. Capturing a root with "include process tree" also captures all its children,
/// which is what makes multi-process apps such as Discord or Chrome work.
/// Returned roots are ordered by tree size (largest first).
pub fn roots_for_exe(exe: &str, procs: &[ProcInfo]) -> Vec<u32> {
    let matches: Vec<&ProcInfo> = procs.iter().filter(|p| p.exe.eq_ignore_ascii_case(exe)).collect();
    let mut roots: Vec<(u32, usize)> = matches
        .iter()
        .filter(|p| {
            let parent_exe = procs.iter().find(|q| q.pid == p.parent).map(|q| q.exe.as_str());
            !parent_exe.map(|e| e.eq_ignore_ascii_case(exe)).unwrap_or(false)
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
