//! Game detection.
//!
//! Driven by the foreground-window event (no polling): when the foreground window changes,
//! its process name is looked up in this catalogue. Unknown applications count as games if
//! they cover their whole monitor (borderless/fullscreen) and nothing marks them as an
//! ordinary app: the denylist, a browser/Electron window, an overlay, or a part of Windows.
//! Detection only reads the window and the system process list; it never touches the game.

use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Game {
    pub exe: String,
    pub name: String,
    pub known: bool,
    pub pid: u32,
    pub hwnd: isize,
}

pub const KNOWN: &[(&str, &str)] = &[
    ("VALORANT-Win64-Shipping.exe", "VALORANT"),
    ("cs2.exe", "Counter-Strike 2"),
    ("RobloxPlayerBeta.exe", "Roblox"),
    ("FortniteClient-Win64-Shipping.exe", "Fortnite"),
    ("r5apex.exe", "Apex Legends"),
    ("r5apex_dx12.exe", "Apex Legends"),
    ("League of Legends.exe", "League of Legends"),
    ("RocketLeague.exe", "Rocket League"),
    ("Overwatch.exe", "Overwatch 2"),
    ("RainbowSix.exe", "Rainbow Six Siege"),
    ("RainbowSix_Vulkan.exe", "Rainbow Six Siege"),
    ("RainbowSixSiege.exe", "Rainbow Six Siege"),
    ("dota2.exe", "Dota 2"),
    ("TslGame.exe", "PUBG: Battlegrounds"),
    ("cod.exe", "Call of Duty"),
    ("cod24-cod.exe", "Call of Duty"),
    ("Marvel-Win64-Shipping.exe", "Marvel Rivals"),
    ("Discovery.exe", "THE FINALS"),
    ("Discovery-d.exe", "THE FINALS"),
    ("project8.exe", "Deadlock"),
    ("deadlock.exe", "Deadlock"),
    ("RustClient.exe", "Rust"),
    ("GTA5.exe", "Grand Theft Auto V"),
    ("GTA5_Enhanced.exe", "Grand Theft Auto V"),
    ("eldenring.exe", "Elden Ring"),
    ("Minecraft.Windows.exe", "Minecraft"),
    ("GenshinImpact.exe", "Genshin Impact"),
    ("osu!.exe", "osu!"),
    ("destiny2.exe", "Destiny 2"),
    ("HaloInfinite.exe", "Halo Infinite"),
    ("EscapeFromTarkov.exe", "Escape from Tarkov"),
    ("HuntGame.exe", "Hunt: Showdown"),
    ("FallGuys_client_game.exe", "Fall Guys"),
    ("bf6.exe", "Battlefield 6"),
    ("bf2042.exe", "Battlefield 2042"),
    ("FiveM.exe", "FiveM"),
    ("Warframe.x64.exe", "Warframe"),
    ("NarakaBladepoint.exe", "Naraka: Bladepoint"),
    ("XDefiant.exe", "XDefiant"),
    ("Spectre.exe", "Spectre Divide"),
    ("StreetFighter6.exe", "Street Fighter 6"),
    ("Tekken8.exe", "Tekken 8"),
    ("Cyberpunk2077.exe", "Cyberpunk 2077"),
    ("witcher3.exe", "The Witcher 3"),
    ("hl2.exe", "Source Game"),
    ("csgo.exe", "Counter-Strike: Global Offensive"),
    ("javaw.exe", "Minecraft (Java)"),
];

/// Executables that are never games even when fullscreen.
const DENY: &[&str] = &[
    "explorer.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "opera.exe",
    "brave.exe",
    "vivaldi.exe",
    "discord.exe",
    "spotify.exe",
    "vlc.exe",
    "mpc-hc64.exe",
    "mpv.exe",
    "potplayermini64.exe",
    "applicationframehost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "lockapp.exe",
    "textinputhost.exe",
    "code.exe",
    "devenv.exe",
    "windowsterminal.exe",
    "powerpnt.exe",
    "obs64.exe",
    "steamwebhelper.exe",
    "steam.exe",
    "epicgameslauncher.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "battle.net.exe",
    "medal.exe",
    "clutch.exe",
    "clutch-ui.exe",
    "msedgewebview2.exe",
    "taskmgr.exe",
    "photos.exe",
    "video.ui.exe",
    "netflix.exe",
    "mstsc.exe",
    "parsecd.exe",
    "moonlight.exe",
    "screenclippinghost.exe",
    "snippingtool.exe",
    "pickerhost.exe",
    "dwm.exe",
    "python.exe",
    "pythonw.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "conhost.exe",
    "openconsole.exe",
    "zen.exe",
    "librewolf.exe",
    "waterfox.exe",
    "winword.exe",
    "excel.exe",
    "acrobat.exe",
    "obs32.exe",
    "streamlabs obs.exe",
    "lghub.exe",
    "nvidia app.exe",
    "nvidia overlay.exe",
    "sharex.exe",
    "lively.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "blender.exe",
    "photoshop.exe",
    "robloxstudiobeta.exe",
    "unity.exe",
    "unrealeditor.exe",
];

pub fn known_name(exe: &str) -> Option<&'static str> {
    KNOWN.iter().find(|(e, _)| e.eq_ignore_ascii_case(exe)).map(|(_, n)| *n)
}

pub fn is_denied(exe: &str) -> bool {
    // Every Discord flavour counts: PTB, Canary and renamed clients like "Discord Obsidian".
    clutch_engine::procs::is_discord(exe) || DENY.iter().any(|d| d.eq_ignore_ascii_case(exe))
}

/// What the foreground window looks like (separated from Win32 so the rules can be tested).
#[derive(Clone, Debug, Default)]
pub struct WindowTraits {
    pub class: String,
    pub fullscreen: bool,
    /// Tool, click-through or never-activated windows: overlays and pop-ups.
    pub overlay: bool,
    /// A normal title-bar window that is merely maximised (auto-hidden or missing taskbar).
    pub maximized_app: bool,
    /// The program lives in the Windows folder.
    pub system: bool,
}

/// Whether an application that isn't in the catalogue should be treated as a game.
pub fn looks_like_game(exe: &str, w: &WindowTraits) -> bool {
    // Chromium-based windows are browsers and Electron apps (chat, music, launchers).
    const APP_CLASSES: &[&str] = &["chrome_widgetwin", "mozillawindowclass", "applicationframewindow", "cabinetwclass"];
    let class = w.class.to_ascii_lowercase();
    w.fullscreen && !w.overlay && !w.maximized_app && !w.system && !is_denied(exe) && !APP_CLASSES.iter().any(|c| class.starts_with(c))
}

pub fn window_traits(hwnd: isize, pid: u32) -> WindowTraits {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::*;
    if !is_fullscreen(hwnd) {
        return WindowTraits::default();
    }
    let h = HWND(hwnd as _);
    let (class, ex, style, zoomed) = unsafe {
        let mut buf = [0u16; 128];
        let n = GetClassNameW(h, &mut buf).max(0) as usize;
        (String::from_utf16_lossy(&buf[..n]), GetWindowLongPtrW(h, GWL_EXSTYLE) as u32, GetWindowLongPtrW(h, GWL_STYLE) as u32, IsZoomed(h).as_bool())
    };
    // "\Device\HarddiskVolume3\Windows\..."
    let system = clutch_engine::procs::image_path(pid).is_some_and(|p| p.split('\\').nth(3).is_some_and(|d| d.eq_ignore_ascii_case("Windows")));
    WindowTraits {
        class,
        fullscreen: true,
        overlay: ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0,
        maximized_app: zoomed && style & WS_CAPTION.0 == WS_CAPTION.0,
        system,
    }
}

/// Friendly name for an unknown executable ("MyGame-Win64-Shipping.exe" → "MyGame").
pub fn guess_name(exe: &str) -> String {
    let base = exe.trim_end_matches(".exe").trim_end_matches(".EXE");
    let base = base.split("-Win64").next().unwrap_or(base);
    let base = base.trim_end_matches("_x64").trim_end_matches("-Shipping");
    if base.is_empty() {
        exe.to_string()
    } else {
        base.to_string()
    }
}

/// True if the window covers its entire monitor (fullscreen or borderless fullscreen).
pub fn is_fullscreen(hwnd: isize) -> bool {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let h = HWND(hwnd as _);
        let shell = GetShellWindow();
        let desktop = GetDesktopWindow();
        if h == shell || h == desktop {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(known_name("valorant-win64-shipping.exe"), Some("VALORANT"));
        assert_eq!(guess_name("CoolGame-Win64-Shipping.exe"), "CoolGame");
        assert!(is_denied("Chrome.exe"));
        assert!(!is_denied("cs2.exe"));
    }

    #[test]
    fn apps_that_fill_the_screen_are_not_games() {
        let full = WindowTraits { class: "UnityWndClass".into(), fullscreen: true, ..Default::default() };
        assert!(looks_like_game("ROB RUN.exe", &full));
        assert!(!looks_like_game("ROB RUN.exe", &WindowTraits { fullscreen: false, ..full.clone() }));
        for exe in ["Discord Obsidian.exe", "DiscordPTB.exe", "ScreenClippingHost.exe", "PickerHost.exe", "dwm.exe", "python.exe"] {
            assert!(!looks_like_game(exe, &full), "{exe}");
        }
        // Any other Electron app, overlay, maximised window or part of Windows.
        assert!(!looks_like_game("Some Chat.exe", &WindowTraits { class: "Chrome_WidgetWin_1".into(), ..full.clone() }));
        assert!(!looks_like_game("Overlay.exe", &WindowTraits { overlay: true, ..full.clone() }));
        assert!(!looks_like_game("Editor.exe", &WindowTraits { maximized_app: true, ..full.clone() }));
        assert!(!looks_like_game("Host.exe", &WindowTraits { system: true, ..full }));
    }
}
