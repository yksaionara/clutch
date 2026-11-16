//! Native message loop: hidden window, tray icon + menu, global hotkeys, foreground-window
//! events (game detection), push-to-talk, and the overlay toast.
//!
//! Everything here is event driven: the thread sleeps in GetMessage until Windows delivers
//! a message, so an idle Clutch uses no CPU.

use crate::app::{App, Cmd};
use crate::hotkeys;
use crate::notify::Toast;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_TRAY: u32 = WM_APP + 1;
pub const WM_APP_REFRESH: u32 = WM_APP + 2;
pub const WM_APP_TOAST: u32 = WM_APP + 3;
pub const WM_APP_BALLOON: u32 = WM_APP + 4;
pub const WM_APP_OPEN_UI: u32 = WM_APP + 5;

const TIMER_TOAST: usize = 1;
const TIMER_PTT_MOUSE: usize = 2;

const ID_STATUS: u32 = 100;
const ID_SAVE: u32 = 101;
const ID_RECORD: u32 = 102;
const ID_SHOT: u32 = 103;
const ID_OPEN: u32 = 104;
const ID_FOLDER: u32 = 105;
const ID_PAUSE: u32 = 106;
const ID_COMPETITIVE: u32 = 107;
const ID_EXIT: u32 = 108;

const HK_SAVE: i32 = 1;
const HK_RECORD: i32 = 2;
const HK_SHOT: i32 = 3;
const HK_MARK: i32 = 4;
const HK_EXTRA: i32 = 10;

static APP: OnceLock<Arc<App>> = OnceLock::new();
static TOASTS: Mutex<VecDeque<Toast>> = Mutex::new(VecDeque::new());
static BALLOONS: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());
static TOAST_HWND: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
static PTT_KEY: Mutex<Option<u32>> = Mutex::new(None);
static PTT_DOWN: AtomicBool = AtomicBool::new(false);
static RAW_KBD: AtomicBool = AtomicBool::new(false);
static EXTRA_SECS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn post(app: &App, msg: u32, wparam: usize) {
    let h = app.hwnd.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), msg, WPARAM(wparam), LPARAM(0));
        }
    }
}

pub fn show_toast(app: &App, t: Toast) {
    let mut q = TOASTS.lock();
    q.clear();
    q.push_back(t);
    drop(q);
    post(app, WM_APP_TOAST, 0);
}

pub fn balloon(app: &App, title: &str, text: &str) {
    BALLOONS.lock().push_back((title.into(), text.into()));
    post(app, WM_APP_BALLOON, 0);
}

fn app() -> &'static Arc<App> {
    APP.get().expect("app")
}

fn load_icon(id: u16) -> HICON {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        LoadImageW(Some(hinst.into()), PCWSTR(id as usize as *const u16), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED)
            .map(|h| HICON(h.0))
            .unwrap_or_default()
    }
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

fn status_line(app: &App) -> (String, u16) {
    let st = app.state.read();
    let s = app.settings.read();
    let rec = app.recorder();
    if st.paused {
        return ("Paused".into(), 3);
    }
    let game = st.game.as_ref().map(|g| g.name.clone());
    if st.recording_kind.is_some() {
        let secs = rec.as_ref().map(|r| r.stats().recording_secs as u64).unwrap_or(0);
        return (format!("Recording {:02}:{:02}:{:02}{}", secs / 3600, secs / 60 % 60, secs % 60, game.map(|g| format!(" · {g}")).unwrap_or_default()), 2);
    }
    match rec {
        Some(_) => (format!("Replay buffer {}s{}", s.replay_seconds, game.map(|g| format!(" · {g}")).unwrap_or_default()), 1),
        None if st.recorder_error.is_some() => ("Recorder error — open Clutch for details".into(), 3),
        None => (if s.replay_mode == crate::settings::ReplayMode::GamesOnly { "Waiting for a game".into() } else { "Idle".into() }, 3),
    }
}

fn update_tray(hwnd: HWND, add: bool) {
    let app = app();
    let (line, icon) = status_line(app);
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = load_icon(icon);
    copy_wide(&mut nid.szTip, &format!("Clutch — {line}"));
    unsafe {
        if add {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        } else {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

fn show_balloon(hwnd: HWND) {
    while let Some((title, text)) = BALLOONS.lock().pop_front() {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, &title);
        copy_wide(&mut nid.szInfo, if text.is_empty() { " " } else { &text });
        nid.dwInfoFlags = NIIF_USER | NIIF_NOSOUND | NIIF_LARGE_ICON;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

fn register_hotkeys(hwnd: HWND) {
    let app = app();
    let s = app.settings.read().clone();
    unsafe {
        for id in [HK_SAVE, HK_RECORD, HK_SHOT, HK_MARK].into_iter().chain(HK_EXTRA..HK_EXTRA + 10) {
            let _ = UnregisterHotKey(Some(hwnd), id);
        }
    }
    let mut errors = Vec::new();
    let mut try_reg = |id: i32, key: &str, what: &str| {
        if key.trim().is_empty() {
            return;
        }
        match hotkeys::parse(key) {
            Some(hk) => unsafe {
                if RegisterHotKey(Some(hwnd), id, hk.mods | MOD_NOREPEAT, hk.vk).is_err() {
                    errors.push(format!("{key} ({what}) is already used by another application"));
                }
            },
            None => errors.push(format!("{key} ({what}) is not a valid hotkey")),
        }
    };
    try_reg(HK_SAVE, &s.hotkeys.save_replay, "save replay");
    try_reg(HK_RECORD, &s.hotkeys.toggle_recording, "start/stop recording");
    try_reg(HK_SHOT, &s.hotkeys.screenshot, "screenshot");
    try_reg(HK_MARK, &s.hotkeys.bookmark, "bookmark");
    let mut extra = Vec::new();
    for (i, e) in s.hotkeys.extra_replays.iter().take(10).enumerate() {
        try_reg(HK_EXTRA + i as i32, &e.key, &format!("save {}s replay", e.seconds));
        extra.push(e.seconds);
    }
    *EXTRA_SECS.lock() = extra;
    *app.hotkey_errors.write() = errors;

    // Push-to-talk: keyboard keys via raw input (passive, no hook), mouse buttons via a
    // light 50 Hz poll that only runs while PTT is enabled.
    let ptt = if s.audio.push_to_talk { hotkeys::parse(&s.hotkeys.push_to_talk).map(|h| h.vk) } else { None };
    *PTT_KEY.lock() = ptt;
    let is_mouse = matches!(ptt, Some(v) if v == VK_XBUTTON1.0 as u32 || v == VK_XBUTTON2.0 as u32 || v == VK_MBUTTON.0 as u32);
    unsafe {
        let want_kbd = ptt.is_some() && !is_mouse;
        if want_kbd != RAW_KBD.load(Ordering::Relaxed) {
            let dev = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 6,
                dwFlags: if want_kbd { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
                hwndTarget: if want_kbd { hwnd } else { HWND::default() },
            };
            let _ = RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
            RAW_KBD.store(want_kbd, Ordering::Relaxed);
        }
        if is_mouse {
            SetTimer(Some(hwnd), TIMER_PTT_MOUSE, 20, None);
        } else {
            let _ = KillTimer(Some(hwnd), TIMER_PTT_MOUSE);
        }
    }
    if ptt.is_none() {
        set_ptt(false);
    }
}

fn set_ptt(down: bool) {
    if PTT_DOWN.swap(down, Ordering::Relaxed) != down {
        if let Some(r) = app().recorder() {
            r.set_ptt_down(down);
        }
    }
}

fn show_menu(hwnd: HWND) {
    let app = app();
    let (line, _) = status_line(app);
    let st = app.state.read().clone();
    let s = app.settings.read().clone();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: u32, text: &str, flags: MENU_ITEM_FLAGS| {
            let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(w.as_ptr()));
        };
        add(ID_STATUS, &format!("● {line}"), MF_STRING | MF_GRAYED);
        add(0, "", MF_SEPARATOR);
        let save_key = if s.hotkeys.save_replay.is_empty() { String::new() } else { format!("\t{}", s.hotkeys.save_replay) };
        add(ID_SAVE, &format!("Save Replay ({}s){save_key}", s.replay_seconds), MF_STRING);
        let rec_key = if s.hotkeys.toggle_recording.is_empty() { String::new() } else { format!("\t{}", s.hotkeys.toggle_recording) };
        add(ID_RECORD, &format!("{}{rec_key}", if st.recording_kind.is_some() { "Stop Recording" } else { "Start Recording" }), MF_STRING);
        add(ID_SHOT, "Take Screenshot", MF_STRING);
        add(0, "", MF_SEPARATOR);
        add(ID_OPEN, "Open Library", MF_STRING);
        add(ID_FOLDER, "Open Clips Folder", MF_STRING);
        add(0, "", MF_SEPARATOR);
        add(ID_PAUSE, "Pause Capture", MF_STRING | if st.paused { MF_CHECKED } else { MF_UNCHECKED });
        add(ID_COMPETITIVE, "Competitive Performance Mode", MF_STRING | if s.competitive_mode { MF_CHECKED } else { MF_UNCHECKED });
        add(0, "", MF_SEPARATOR);
        add(ID_EXIT, "Exit Clutch Completely", MF_STRING);
        let _ = SetMenuDefaultItem(menu, ID_OPEN, 0);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, Some(0), hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        handle_command(cmd.0 as u32);
    }
}

fn handle_command(id: u32) {
    let app = app();
    match id {
        ID_SAVE => app.send(Cmd::SaveReplay(None)),
        ID_RECORD => app.send(Cmd::ToggleRecording),
        ID_SHOT => app.send(Cmd::Screenshot),
        ID_OPEN => app.open_ui(None),
        ID_FOLDER => {
            let dir = app.settings.read().clips_dir.clone();
            let _ = std::fs::create_dir_all(&dir);
            crate::util::open_path(&dir.to_string_lossy());
        }
        ID_PAUSE => {
            let p = !app.state.read().paused;
            app.send(Cmd::SetPaused(p));
        }
        ID_COMPETITIVE => {
            {
                let mut s = app.settings.write();
                s.competitive_mode = !s.competitive_mode;
                let _ = s.save(&app.paths);
            }
            app.send(Cmd::SettingsChanged);
        }
        ID_EXIT => app.send(Cmd::Quit),
        _ => {}
    }
}

unsafe extern "system" fn foreground_hook(_: HWINEVENTHOOK, _event: u32, hwnd: HWND, id_object: i32, _: i32, _: u32, _: u32) {
    if id_object == OBJID_WINDOW.0 && !hwnd.is_invalid() {
        if let Some(app) = APP.get() {
            app.send(Cmd::Foreground(hwnd.0 as isize));
        }
    }
}

unsafe fn handle_raw_input(lparam: LPARAM) {
    let Some(vk) = *PTT_KEY.lock() else { return };
    let mut size = 0u32;
    let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    GetRawInputData(HRAWINPUT(lparam.0 as _), RID_INPUT, None, &mut size, header);
    if size == 0 || size > 1024 {
        return;
    }
    let mut buf = vec![0u8; size as usize];
    if GetRawInputData(HRAWINPUT(lparam.0 as _), RID_INPUT, Some(buf.as_mut_ptr() as *mut _), &mut size, header) != size {
        return;
    }
    let raw = &*(buf.as_ptr() as *const RAWINPUT);
    if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
        let kb = raw.data.keyboard;
        let mut key = kb.VKey as u32;
        // Normalise generic modifier codes to left/right variants used in hotkey strings.
        if key == VK_SHIFT.0 as u32 || key == VK_CONTROL.0 as u32 || key == VK_MENU.0 as u32 {
            let e0 = kb.Flags as u32 & RI_KEY_E0 != 0;
            key = match key {
                k if k == VK_CONTROL.0 as u32 => if e0 { VK_RCONTROL.0 as u32 } else { VK_LCONTROL.0 as u32 },
                k if k == VK_MENU.0 as u32 => if e0 { VK_RMENU.0 as u32 } else { VK_LMENU.0 as u32 },
                _ => if kb.MakeCode == 0x36 { VK_RSHIFT.0 as u32 } else { VK_LSHIFT.0 as u32 },
            };
        }
        if key == vk {
            set_ptt(kb.Flags as u32 & RI_KEY_BREAK == 0);
        }
    }
}

const RI_KEY_BREAK: u32 = 1;
const NIN_KEYSELECT_ID: u32 = NIN_SELECT | 0x1; // NINF_KEY
const RI_KEY_E0: u32 = 2;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = APP.get();
    if let Some(&tc) = TASKBAR_CREATED.get() {
        if msg == tc {
            update_tray(hwnd, true);
            return LRESULT(0);
        }
    }
    match msg {
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xffff) as u32;
            match event {
                WM_CONTEXTMENU | WM_RBUTTONUP => show_menu(hwnd),
                NIN_SELECT | NIN_KEYSELECT_ID | WM_LBUTTONDBLCLK => {
                    if let Some(a) = app {
                        a.open_ui(None);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_REFRESH => {
            register_hotkeys(hwnd);
            update_tray(hwnd, false);
            LRESULT(0)
        }
        WM_APP_OPEN_UI => {
            if let Some(a) = app {
                a.open_ui(None);
            }
            LRESULT(0)
        }
        WM_APP_TOAST => {
            if let Some(t) = TOASTS.lock().pop_front() {
                toast_window(hwnd, &t);
            }
            LRESULT(0)
        }
        WM_APP_BALLOON => {
            show_balloon(hwnd);
            LRESULT(0)
        }
        WM_HOTKEY => {
            if let Some(a) = app {
                match wparam.0 as i32 {
                    HK_SAVE => a.send(Cmd::SaveReplay(None)),
                    HK_RECORD => a.send(Cmd::ToggleRecording),
                    HK_SHOT => a.send(Cmd::Screenshot),
                    HK_MARK => a.send(Cmd::Bookmark),
                    id if id >= HK_EXTRA => {
                        if let Some(&secs) = EXTRA_SECS.lock().get((id - HK_EXTRA) as usize) {
                            a.send(Cmd::SaveReplay(Some(secs)));
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_INPUT => {
            handle_raw_input(lparam);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_TOAST => {
                    let _ = KillTimer(Some(hwnd), TIMER_TOAST);
                    let t = TOAST_HWND.swap(0, Ordering::SeqCst);
                    if t != 0 {
                        let _ = DestroyWindow(HWND(t as _));
                    }
                }
                TIMER_PTT_MOUSE => {
                    if let Some(vk) = *PTT_KEY.lock() {
                        set_ptt(GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                if let Some(a) = app {
                    a.shutdown();
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let nid = tray_data(hwnd);
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn toast_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Runs the message loop on the calling thread until the app quits.
pub fn run(app_arc: Arc<App>) {
    let _ = APP.set(app_arc.clone());
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: w!("ClutchMessageWindow"),
            hIcon: load_icon(1),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let tc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(toast_proc),
            hInstance: hinst,
            lpszClassName: w!("ClutchToast"),
            ..Default::default()
        };
        RegisterClassExW(&tc);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ClutchMessageWindow"), w!("Clutch"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None).expect("message window");
        app_arc.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
        update_tray(hwnd, true);
        register_hotkeys(hwnd);
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground_hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        // A game may already be running when Clutch starts.
        let fg = GetForegroundWindow();
        if !fg.is_invalid() {
            app_arc.send(Cmd::Foreground(fg.0 as isize));
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if !hook.is_invalid() {
            let _ = UnhookWinEvent(hook);
        }
    }
}

// ------------------------------------------------------------------ overlay toast rendering

fn rgb(c: u32) -> (f32, f32, f32) {
    (((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32)
}

unsafe fn toast_window(owner: HWND, t: &Toast) {
    let old = TOAST_HWND.swap(0, Ordering::SeqCst);
    if old != 0 {
        let _ = DestroyWindow(HWND(old as _));
    }
    let fg = GetForegroundWindow();
    let mon = MonitorFromWindow(if fg.is_invalid() { owner } else { fg }, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(mon, &mut mi);
    let mut dpi = 96u32;
    if !fg.is_invalid() {
        dpi = GetDpiForWindow(fg).max(96);
    }
    let sc = dpi as f32 / 96.0;
    let w = (300.0 * sc) as i32;
    let h = ((if t.subtitle.is_empty() { 46.0 } else { 62.0 }) * sc) as i32;
    let x = mi.rcMonitor.right - w - (22.0 * sc) as i32;
    let y = mi.rcMonitor.top + (22.0 * sc) as i32;
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("ClutchToast"),
        w!(""),
        WS_POPUP,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(hinst),
        None,
    ) else {
        return;
    };

    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let text_dc = CreateCompatibleDC(Some(screen));
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut tbits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
    bmi.bmiHeader.biHeight = -h;
    let Ok(tbmp) = CreateDIBSection(Some(text_dc), &bmi, DIB_RGB_COLORS, &mut tbits, None, 0) else { return };
    let old_bmp = SelectObject(mem, bmp.into());
    let old_tbmp = SelectObject(text_dc, tbmp.into());

    // Text pass: white text on black; the red channel becomes coverage.
    let title_font = CreateFontW((-15.0 * sc) as i32, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI Variable Display"));
    let sub_font = CreateFontW((-12.5 * sc) as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI Variable Text"));
    SetBkMode(text_dc, TRANSPARENT);
    let left = (40.0 * sc) as i32;
    let mut title_w: Vec<u16> = t.title.encode_utf16().collect();
    let mut sub_w: Vec<u16> = t.subtitle.encode_utf16().collect();
    // Title in full white (R=255,G=255), subtitle drawn into G only so it can be dimmed.
    SetTextColor(text_dc, COLORREF(0x00FFFFFF));
    let of = SelectObject(text_dc, title_font.into());
    let ty = if t.subtitle.is_empty() { (13.0 * sc) as i32 } else { (11.0 * sc) as i32 };
    let mut r = RECT { left, top: ty, right: w - (14.0 * sc) as i32, bottom: h };
    DrawTextW(text_dc, &mut title_w, &mut r, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    if !t.subtitle.is_empty() {
        SelectObject(text_dc, sub_font.into());
        SetTextColor(text_dc, COLORREF(0x0000FF00)); // green channel only
        let mut r2 = RECT { left, top: (33.0 * sc) as i32, right: w - (14.0 * sc) as i32, bottom: h };
        DrawTextW(text_dc, &mut sub_w, &mut r2, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    }
    SelectObject(text_dc, of);
    let _ = GdiFlush();

    // Composite: rounded card + accent dot + text, premultiplied alpha.
    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
    let tp = std::slice::from_raw_parts(tbits as *const u32, (w * h) as usize);
    let radius = 13.0 * sc;
    let (ar, ag, ab) = rgb(t.accent);
    let dot_cx = 21.0 * sc;
    let dot_cy = h as f32 / 2.0;
    let dot_r = 6.0 * sc;
    for yy in 0..h {
        for xx in 0..w {
            let fx = xx as f32 + 0.5;
            let fy = yy as f32 + 0.5;
            // Signed distance to rounded rectangle.
            let qx = (fx - w as f32 / 2.0).abs() - (w as f32 / 2.0 - radius);
            let qy = (fy - h as f32 / 2.0).abs() - (h as f32 / 2.0 - radius);
            let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                px[(yy * w + xx) as usize] = 0;
                continue;
            }
            let base_a = 0.93 * cov;
            let (mut r, mut g, mut b) = (20.0, 20.0, 28.0);
            // Hairline border.
            if d > -1.2 * sc {
                r = 60.0;
                g = 60.0;
                b = 76.0;
            }
            // Accent dot with soft glow.
            let dd = ((fx - dot_cx).powi(2) + (fy - dot_cy).powi(2)).sqrt();
            let dot = (dot_r + 0.5 - dd).clamp(0.0, 1.0);
            let glow = ((dot_r * 2.4 - dd) / (dot_r * 2.4)).clamp(0.0, 1.0).powi(2) * 0.35;
            r = r + (ar - r) * glow;
            g = g + (ag - g) * glow;
            b = b + (ab - b) * glow;
            r = r + (ar - r) * dot;
            g = g + (ag - g) * dot;
            b = b + (ab - b) * dot;
            let t_px = tp[(yy * w + xx) as usize];
            let title_cov = ((t_px >> 16) & 255) as f32 / 255.0;
            let sub_cov = (((t_px >> 8) & 255) as f32 / 255.0 - title_cov).max(0.0);
            r = r + (250.0 - r) * title_cov + (170.0 - r) * sub_cov;
            g = g + (250.0 - g) * title_cov + (170.0 - g) * sub_cov;
            b = b + (255.0 - b) * title_cov + (185.0 - b) * sub_cov;
            let a = base_a;
            px[(yy * w + xx) as usize] = ((a * 255.0) as u32) << 24 | ((r * a) as u32).min(255) << 16 | ((g * a) as u32).min(255) << 8 | ((b * a) as u32).min(255);
        }
    }
    let pt_dst = POINT { x, y };
    let size = SIZE { cx: w, cy: h };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pt_dst), Some(&size), Some(mem), Some(&pt_src), COLORREF(0), Some(&blend), ULW_ALPHA);
    SelectObject(mem, old_bmp);
    SelectObject(text_dc, old_tbmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteObject(tbmp.into());
    let _ = DeleteObject(title_font.into());
    let _ = DeleteObject(sub_font.into());
    let _ = DeleteDC(mem);
    let _ = DeleteDC(text_dc);
    ReleaseDC(None, screen);
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    TOAST_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    SetTimer(Some(owner), TIMER_TOAST, 2200, None);
}
