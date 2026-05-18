#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)] // Win32 WndProc functions are inherently unsafe.

mod banner;
mod config;
mod hwnd_resolver;
mod logger;
mod models;
mod notification;
mod pipe_server;
mod sound;
mod tray;
mod wt_tab;

use std::sync::{Arc, Mutex};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW,
    GetMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, MSG, WM_DESTROY, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use config::Config;
use logger::log;
use models::HookMessage;

// ── Custom messages ───────────────────────────────────────────────────────────
const WM_HOOK_EVENT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

// ── Global app state (accessed from WndProc on the main thread) ───────────────
struct AppState {
    config:  Mutex<Config>,
    pending: Mutex<std::collections::VecDeque<HookMessage>>,
}

static APP: std::sync::OnceLock<Arc<AppState>> = std::sync::OnceLock::new();

fn main() {
    // ── Singleton mutex ────────────────────────────────────────────────────
    let mutex = unsafe {
        CreateMutexW(None, true, w!("Global\\ToastBuddy")).expect("CreateMutex")
    };
    if unsafe { windows::Win32::Foundation::GetLastError() }
        == windows::Win32::Foundation::WIN32_ERROR(0x000000B7) // ERROR_ALREADY_EXISTS
    {
        return;
    }

    // ── COM (STA — required by UIAutomation) ───────────────────────────────
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok(); }

    // ── Logger / config ────────────────────────────────────────────────────
    log("Startup");
    let cfg = Config::load();
    log(&format!("Mode: {:?}", cfg.mode));

    APP.set(Arc::new(AppState {
        config:  Mutex::new(cfg),
        pending: Mutex::new(std::collections::VecDeque::new()),
    })).ok();

    // ── Register hidden message window ─────────────────────────────────────
    let hinstance = unsafe { GetModuleHandleW(PCWSTR::null()).expect("GetModuleHandle") };
    let class_name = w!("ToastBuddyMsg");
    let hinstance_i = HINSTANCE(hinstance.0);
    let wc = WNDCLASSEXW {
        cbSize:        std::mem::size_of::<WNDCLASSEXW>() as u32,
        style:         CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc:   Some(wnd_proc),
        hInstance:     hinstance_i,
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc); }

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name, w!(""),
            WS_OVERLAPPED,
            0, 0, 0, 0,
            None, None,
            Some(hinstance_i),
            None,
        ).expect("CreateWindowExW")
    };

    // ── Tray icon ──────────────────────────────────────────────────────────
    let icon_path = std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|d| d.join("assets").join("tray.ico")))
        .unwrap_or_default();
    tray::create(hwnd, &icon_path.to_string_lossy());

    // ── Pipe server — background tokio thread ──────────────────────────────
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<HookMessage>();
    let (_stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let hwnd_val = hwnd.0 as isize;

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async move {
            tokio::spawn(pipe_server::run(tx, stop_rx));
            while let Some(msg) = rx.recv().await {
                if let Some(app) = APP.get() {
                    app.pending.lock().unwrap().push_back(msg);
                }
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(HWND(hwnd_val as *mut _)),
                        WM_HOOK_EVENT,
                        WPARAM(0), LPARAM(0),
                    ).ok();
                }
            }
        });
    });

    log("Startup complete");

    // ── Win32 message loop ─────────────────────────────────────────────────
    let mut msg = MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 { break; }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // ── Cleanup ────────────────────────────────────────────────────────────
    tray::destroy();
    banner::close_all();
    unsafe {
        ReleaseMutex(mutex).ok();
        windows::Win32::Foundation::CloseHandle(mutex).ok();
    }
    log("Exit");
}

// ── Main window procedure ─────────────────────────────────────────────────────

unsafe extern "system" fn wnd_proc(
    hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM,
) -> LRESULT {
    match msg {
        tray::WM_TRAYICON => {
            let Some(app) = APP.get() else { return LRESULT(0); };
            let mode = app.config.lock().unwrap().mode;
            tray::handle_message(
                hwnd, w, l, mode,
                |new_mode| {
                    let app = APP.get().unwrap();
                    let mut cfg = app.config.lock().unwrap();
                    cfg.mode = new_mode;
                    cfg.save();
                    log(&format!("Mode -> {new_mode:?}"));
                },
                show_about,
            );
            LRESULT(0)
        }

        WM_HOOK_EVENT => {
            let Some(app) = APP.get() else { return LRESULT(0); };
            let mode = app.config.lock().unwrap().mode;
            let messages: Vec<HookMessage> = {
                app.pending.lock().unwrap().drain(..).collect()
            };
            for m in messages {
                notification::handle(&m, mode);
            }
            LRESULT(0)
        }

        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn show_about() {
    let readme = std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|d| d.join("README.md")));
    if let Some(path) = readme.filter(|p| p.exists()) {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    } else {
        tray::show_balloon(
            "Toast Buddy",
            &format!("v{} — Claude Code hook notifier", env!("CARGO_PKG_VERSION")),
        );
    }
}
