//! Game detection.
//!
//! Driven by the foreground-window event (no polling): when the foreground window changes,
//! its process name is looked up in this catalogue. Unknown applications count as games if
//! they cover their whole monitor (borderless/fullscreen) and are not on the denylist.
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
];

pub fn known_name(exe: &str) -> Option<&'static str> {
    KNOWN.iter().find(|(e, _)| e.eq_ignore_ascii_case(exe)).map(|(_, n)| *n)
}

pub fn is_denied(exe: &str) -> bool {
    DENY.iter().any(|d| d.eq_ignore_ascii_case(exe))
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
}
