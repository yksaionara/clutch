//! Hotkey parsing. Global hotkeys use RegisterHotKey, which involves no keyboard hook and
//! therefore adds no input latency (low-level hooks would sit in every keystroke's path).

use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: HOT_KEY_MODIFIERS,
    pub vk: u32,
}

/// Parses strings like "F8", "Ctrl+Shift+F9", "Alt+Num5". Returns None for empty/invalid.
pub fn parse(s: &str) -> Option<Hotkey> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "alt" => mods |= MOD_ALT,
            "win" => mods |= MOD_WIN,
            k => vk = Some(key_code(k)?),
        }
    }
    Some(Hotkey { mods, vk: vk? })
}

pub fn key_code(k: &str) -> Option<u32> {
    let k = k.to_ascii_lowercase();
    if let Some(n) = k.strip_prefix('f') {
        if let Ok(n) = n.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(VK_F1.0 as u32 + n - 1);
            }
        }
    }
    if let Some(n) = k.strip_prefix("num") {
        if let Ok(n) = n.parse::<u32>() {
            if n <= 9 {
                return Some(VK_NUMPAD0.0 as u32 + n);
            }
        }
    }
    if k.len() == 1 {
        let c = k.chars().next()?.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    Some(match k.as_str() {
        "space" => VK_SPACE.0,
        "tab" => VK_TAB.0,
        "insert" | "ins" => VK_INSERT.0,
        "delete" | "del" => VK_DELETE.0,
        "home" => VK_HOME.0,
        "end" => VK_END.0,
        "pageup" | "pgup" => VK_PRIOR.0,
        "pagedown" | "pgdn" => VK_NEXT.0,
        "pause" => VK_PAUSE.0,
        "scrolllock" => VK_SCROLL.0,
        "printscreen" | "prtsc" => VK_SNAPSHOT.0,
        "up" => VK_UP.0,
        "down" => VK_DOWN.0,
        "left" => VK_LEFT.0,
        "right" => VK_RIGHT.0,
        "capslock" => VK_CAPITAL.0,
        "lalt" => VK_LMENU.0,
        "ralt" => VK_RMENU.0,
        "lctrl" => VK_LCONTROL.0,
        "rctrl" => VK_RCONTROL.0,
        "lshift" => VK_LSHIFT.0,
        "rshift" => VK_RSHIFT.0,
        "mouse4" | "xbutton1" => VK_XBUTTON1.0,
        "mouse5" | "xbutton2" => VK_XBUTTON2.0,
        "mouse3" | "mbutton" => VK_MBUTTON.0,
        "`" | "backtick" => VK_OEM_3.0,
        _ => return None,
    } as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses() {
        assert_eq!(parse("F8"), Some(Hotkey { mods: HOT_KEY_MODIFIERS(0), vk: VK_F8.0 as u32 }));
        let h = parse("Ctrl+Shift+F9").unwrap();
        assert_eq!(h.mods, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(h.vk, VK_F9.0 as u32);
        assert_eq!(parse("Alt+K").unwrap().vk, 'K' as u32);
        assert!(parse("").is_none());
        assert!(parse("Ctrl+").is_none());
        assert!(parse("Ctrl+Bogus").is_none());
    }
}
