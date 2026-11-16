//! File locations. Portable mode: if a file named `portable` exists next to clutch.exe,
//! everything (settings, database, buffer, cache) lives in a `data` folder beside it.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub exe_dir: PathBuf,
    pub data: PathBuf,
    pub local: PathBuf,
    pub portable: bool,
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

impl Paths {
    pub fn detect() -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("clutch.exe"));
        let exe_dir = exe.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        let portable = exe_dir.join("portable").exists() || exe_dir.join("portable.txt").exists();
        let (data, local) = if portable {
            (exe_dir.join("data"), exe_dir.join("data"))
        } else {
            let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| exe_dir.clone());
            let localapp = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| appdata.clone());
            (appdata.join("Clutch"), localapp.join("Clutch"))
        };
        let _ = std::fs::create_dir_all(&data);
        let _ = std::fs::create_dir_all(&local);
        Self { exe_dir, data, local, portable }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data.join("settings.json")
    }
    pub fn db_file(&self) -> PathBuf {
        self.data.join("library.db")
    }
    pub fn service_file(&self) -> PathBuf {
        self.data.join("service.json")
    }
    pub fn logs(&self) -> PathBuf {
        self.local.join("logs")
    }
    pub fn cache(&self) -> PathBuf {
        self.local.join("cache")
    }
    pub fn default_buffer_dir(&self) -> PathBuf {
        self.local.join("buffer")
    }

    pub fn default_clips_dir(&self) -> PathBuf {
        if self.portable {
            return self.exe_dir.join("Clips");
        }
        known_folder(&windows::Win32::UI::Shell::FOLDERID_Videos)
            .unwrap_or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Videos"))
            .join("Clutch")
    }

    /// Locates a bundled tool (ffmpeg.exe, ffprobe.exe, clutch-ui.exe). In development the
    /// FFmpeg build lives in third_party/ffmpeg/bin.
    pub fn tool(&self, name: &str) -> PathBuf {
        let local = self.exe_dir.join(name);
        if local.exists() {
            return local;
        }
        let mut dir = self.exe_dir.clone();
        for _ in 0..4 {
            let cand = dir.join("third_party").join("ffmpeg").join("bin").join(name);
            if cand.exists() {
                return cand;
            }
            if !dir.pop() {
                break;
            }
        }
        local
    }
}
