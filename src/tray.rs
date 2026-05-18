//! Tray icon (Shell_NotifyIcon) + Win32 context menu.
//! Also provides balloon-tooltip "toast" for the simple notification mode.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIIF_INFO,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HMENU,
    PostMessageW, SetForegroundWindow, TrackPopupMenu,
    MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

pub const WM_TRAYICON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

const WM_RBUTTONUP:     u32 = 0x0205;
const WM_LBUTTONDBLCLK: u32 = 0x0203;

static TRAY_HWND: OnceLock<isize> = OnceLock::new(); // stored as isize (raw HWND)

pub fn create(hwnd: HWND, icon_path: &str) {
    TRAY_HWND.set(hwnd.0 as isize).ok();
    let hicon = load_icon(icon_path);
    let mut nid = make_nid(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = hicon;
    copy_wide_into(&mut nid.szTip, "Toast Buddy");
    unsafe { Shell_NotifyIconW(NIM_ADD, &nid); }

    let mut nid2 = make_nid(hwnd);
    nid2.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid2); }
}

pub fn destroy() {
    if let Some(&raw) = TRAY_HWND.get() {
        let nid = make_nid(HWND(raw as *mut _));
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid); }
    }
}

pub fn show_balloon(title: &str, body: &str) {
    let Some(&raw) = TRAY_HWND.get() else { return; };
    let mut nid = make_nid(HWND(raw as *mut _));
    nid.uFlags = NIF_INFO;
    copy_wide_into(&mut nid.szInfoTitle, title);
    copy_wide_into(&mut nid.szInfo, body);
    nid.dwInfoFlags = NIIF_INFO;
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid); }
}

pub fn handle_message(
    hwnd: HWND,
    _wparam: WPARAM,
    lparam: LPARAM,
    mode: crate::models::NotificationMode,
    on_mode_change: impl Fn(crate::models::NotificationMode),
    on_about: impl Fn(),
) {
    let code = (lparam.0 & 0xFFFF) as u32;
    if code == WM_RBUTTONUP {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt).ok(); }
        show_context_menu(hwnd, pt.x, pt.y, mode, on_mode_change, on_about);
    } else if code == WM_LBUTTONDBLCLK {
        on_about();
    }
}

fn show_context_menu(
    hwnd: HWND,
    x: i32, y: i32,
    mode: crate::models::NotificationMode,
    on_mode_change: impl Fn(crate::models::NotificationMode),
    on_about: impl Fn(),
) {
    use crate::models::{HookKind, NotificationMode};

    let mut actions: HashMap<u32, Box<dyn Fn()>> = HashMap::new();
    let mut id: u32 = 100;

    let mut item = |menu: HMENU, text: &str, action: Box<dyn Fn()>,
                    checked: bool, enabled: bool| {
        let mut flags = MF_STRING;
        if checked  { flags |= MF_CHECKED; }
        if !enabled { flags |= MF_GRAYED; }
        let wide = to_wide_nul(text);
        unsafe { AppendMenuW(menu, flags, id as usize, PCWSTR(wide.as_ptr())).ok(); }
        actions.insert(id, action);
        id += 1;
    };

    let sep = |menu: HMENU| unsafe {
        AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()).ok();
    };

    let sub = || unsafe { CreatePopupMenu().unwrap() };

    let root = unsafe { CreatePopupMenu().unwrap() };

    item(root, &format!("Toast Buddy  v{}", env!("CARGO_PKG_VERSION")),
        Box::new(|| {}), false, false);
    sep(root);

    let on_mode_change = std::sync::Arc::new(on_mode_change);
    let omc_toast  = on_mode_change.clone();
    let omc_banner = on_mode_change.clone();

    let style_menu = sub();
    item(style_menu, "Windows balloon",
        Box::new(move || omc_toast(NotificationMode::Toast)),
        mode == NotificationMode::Toast, true);
    item(style_menu, "Custom banner (bypasses Focus Assist)",
        Box::new(move || omc_banner(NotificationMode::Banner)),
        mode == NotificationMode::Banner, true);
    unsafe {
        let label = to_wide_nul("Notification style");
        AppendMenuW(root, MF_POPUP, style_menu.0 as usize, PCWSTR(label.as_ptr())).ok();
    }

    let test_menu = sub();
    item(test_menu, "Notification (Claude asking)",
        Box::new(|| crate::notification::test(HookKind::Notification,
            crate::models::NotificationMode::Banner)),
        false, true);
    item(test_menu, "Subagent stop",
        Box::new(|| crate::notification::test(HookKind::SubagentStop,
            crate::models::NotificationMode::Banner)),
        false, true);
    item(test_menu, "Stop (task done)",
        Box::new(|| crate::notification::test(HookKind::Stop,
            crate::models::NotificationMode::Banner)),
        false, true);
    unsafe {
        let label = to_wide_nul("Test notification");
        AppendMenuW(root, MF_POPUP, test_menu.0 as usize, PCWSTR(label.as_ptr())).ok();
    }

    sep(root);
    item(root, "Windows notification settings…",
        Box::new(|| open_shell("ms-settings:notifications")), false, true);
    item(root, "Windows sound settings…",
        Box::new(|| open_shell("ms-settings:sound")), false, true);
    item(root, "Focus Assist settings…",
        Box::new(|| open_shell("ms-settings:quiethours")), false, true);
    item(root, "Volume Mixer (per-app)…",
        Box::new(|| open_shell("ms-settings:apps-volume")), false, true);

    sep(root);
    let assets = assets_dir();
    item(root, "Open sounds folder",
        Box::new(move || open_folder(&assets)), false, true);
    let log_dir = crate::logger::log_path()
        .parent().map(|p| p.to_path_buf()).unwrap_or_default();
    item(root, "Open log folder",
        Box::new(move || { let _ = std::fs::create_dir_all(&log_dir); open_folder(&log_dir); }),
        false, true);
    item(root, "About…", Box::new(move || on_about()), false, true);

    sep(root);
    item(root, "Exit", Box::new(|| unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
    }), false, true);

    unsafe {
        SetForegroundWindow(hwnd).ok();
        let cmd = TrackPopupMenu(
            root,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_NONOTIFY,
            x, y, Some(0), hwnd, None,
        );
        PostMessageW(Some(hwnd), 0, WPARAM(0), LPARAM(0)).ok();
        DestroyMenu(root).ok();

        if cmd.0 > 0 {
            if let Some(action) = actions.get(&(cmd.0 as u32)) {
                action();
            }
        }
    }
}

fn make_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

fn load_icon(path: &str) -> windows::Win32::UI::WindowsAndMessaging::HICON {
    use windows::Win32::UI::WindowsAndMessaging::{
        LoadImageW, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE,
    };
    let wide = to_wide_nul(path);
    unsafe {
        LoadImageW(None, PCWSTR(wide.as_ptr()), IMAGE_ICON, 0, 0,
            LR_LOADFROMFILE | LR_DEFAULTSIZE)
        .ok()
        .map(|h| windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
        .unwrap_or_default()
    }
}

fn copy_wide_into<const N: usize>(dst: &mut [u16; N], s: &str) {
    for (i, c) in s.encode_utf16().take(N - 1).enumerate() { dst[i] = c; }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn assets_dir() -> PathBuf {
    std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|d| d.join("assets")))
        .unwrap_or_else(|| PathBuf::from("assets"))
}

fn open_shell(target: &str) {
    let _ = std::process::Command::new("cmd")
        .args(["/c", "start", "", target]).spawn();
}

fn open_folder(path: &PathBuf) {
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}
