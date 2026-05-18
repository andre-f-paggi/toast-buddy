//! Custom always-on-top overlay that bypasses Focus Assist.

use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, FillRect, SelectObject, SetBkMode, SetTextColor, HFONT,
    PAINTSTRUCT, TRANSPARENT, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE,
    DT_WORDBREAK,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW,
    KillTimer, PostMessageW, RegisterClassExW, SetTimer, SetWindowLongPtrW,
    ShowWindow, SystemParametersInfoW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    MA_NOACTIVATE, SPI_GETWORKAREA, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use crate::logger::log;
use crate::notification::{activate, ClickTarget};

const W: i32      = 380;
const H: i32      = 110;
const MARGIN: i32 = 16;
const GAP: i32    = 10;
const PAD_X: i32  = 14;
const PAD_Y: i32  = 12;
const CLOSE_SZ: i32 = 22;

const COL_BG:    COLORREF = COLORREF(0x002E1E1E);
const COL_BORDER: u32     = 0x00FAB489;
const COL_TITLE: COLORREF = COLORREF(0x00F4D6CD);
const COL_BODY:  COLORREF = COLORREF(0x00C8ADA6);
const COL_CLOSE: COLORREF = COLORREF(0x00866C6C);

const WM_BANNER_REFLOW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 10;
const TIMER_DISMISS: usize = 1;
const CLASS_NAME: PCWSTR = w!("ToastBuddyBanner");

// Store HWNDs as isize (raw pointer value) so the Vec is Send.
static BANNERS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

struct BannerState {
    title:      Vec<u16>,
    body:       Vec<u16>,
    target:     ClickTarget,
    close_rect: RECT,
}

// BannerState lives on the heap and is only ever touched on the main Win32 thread.
unsafe impl Send for BannerState {}

pub fn show(title: &str, body: &str, target: ClickTarget) {
    let _ = ensure_class_registered();

    let state = Box::new(BannerState {
        title:  to_wide(title),
        body:   to_wide(body),
        target,
        close_rect: RECT {
            left:   W - PAD_X - CLOSE_SZ,
            top:    PAD_Y,
            right:  W - PAD_X,
            bottom: PAD_Y + CLOSE_SZ,
        },
    });

    let (x, y) = next_position();

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS_NAME, CLASS_NAME,
            WS_POPUP,
            x, y, W, H,
            None, None,
            GetModuleHandleW(PCWSTR::null()).ok().map(|h| HINSTANCE(h.0)),
            Some(Box::into_raw(state) as *const _),
        )
    };
    let hwnd = match hwnd {
        Ok(h) => h,
        Err(_) => { log("banner: CreateWindowExW failed"); return; }
    };

    // DWM: rounded corners + accent border (Windows 11).
    unsafe {
        let corner = DWM_WINDOW_CORNER_PREFERENCE(3); // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd, DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _, std::mem::size_of_val(&corner) as u32,
        );
        let border = COL_BORDER;
        let _ = DwmSetWindowAttribute(
            hwnd, DWMWA_BORDER_COLOR,
            &border as *const _ as *const _, std::mem::size_of_val(&border) as u32,
        );
    }

    BANNERS.lock().unwrap().push(hwnd.0 as isize);
    unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE); }
}

pub fn close_all() {
    let list: Vec<isize> = BANNERS.lock().unwrap().clone();
    for raw in list {
        unsafe { DestroyWindow(HWND(raw as *mut _)).ok(); }
    }
}

pub unsafe extern "system" fn banner_wnd_proc(
    hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM,
) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_CREATE, WM_DESTROY, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER,
        CREATESTRUCTW,
    };

    match msg {
        WM_CREATE => {
            let cs = l.0 as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            SetTimer(Some(hwnd), TIMER_DISMISS, 8000, None);
            LRESULT(0)
        }
        WM_PAINT => { paint(hwnd); LRESULT(0) }
        WM_TIMER => {
            if w.0 == TIMER_DISMISS { DestroyWindow(hwnd).ok(); }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let cx = (l.0 & 0xFFFF) as i16 as i32;
            let cy = ((l.0 >> 16) & 0xFFFF) as i16 as i32;
            let is_close = state_ref(hwnd)
                .map(|s| in_rect(cx, cy, &s.close_rect))
                .unwrap_or(false);
            if !is_close {
                if let Some(s) = state_ref(hwnd) {
                    activate(&s.target);
                }
            }
            DestroyWindow(hwnd).ok();
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DESTROY => {
            KillTimer(Some(hwnd), TIMER_DISMISS);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BannerState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
            let raw = hwnd.0 as isize;
            let mut list = BANNERS.lock().unwrap();
            list.retain(|&h| h != raw);
            for &h in list.iter() {
                PostMessageW(Some(HWND(h as *mut _)), WM_BANNER_REFLOW, WPARAM(0), LPARAM(0)).ok();
            }
            LRESULT(0)
        }
        WM_BANNER_REFLOW => { reposition(hwnd); LRESULT(0) }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn state_ref(hwnd: HWND) -> Option<&'static BannerState> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const BannerState;
    if ptr.is_null() { None } else { unsafe { Some(&*ptr) } }
}

fn in_rect(x: i32, y: i32, r: &RECT) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn work_area() -> RECT {
    let mut rc = RECT::default();
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0,
            Some(&mut rc as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    rc
}

fn next_position() -> (i32, i32) {
    let wa = work_area();
    let n = BANNERS.lock().unwrap().len() as i32;
    (wa.right - W - MARGIN, wa.bottom - H - MARGIN - n * (H + GAP))
}

fn reposition(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    let wa = work_area();
    let pos = BANNERS.lock().unwrap()
        .iter().position(|&h| h == hwnd.0 as isize).unwrap_or(0) as i32;
    let x = wa.right - W - MARGIN;
    let y = wa.bottom - H - MARGIN - pos * (H + GAP);
    unsafe {
        SetWindowPos(hwnd, None, x, y, 0, 0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).ok();
    }
}

fn paint(hwnd: HWND) {
    let Some(state) = state_ref(hwnd) else { return; };
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    unsafe {
        let bg = CreateSolidBrush(COL_BG);
        FillRect(hdc, &ps.rcPaint, bg);
        DeleteObject(bg.into());
        SetBkMode(hdc, TRANSPARENT);

        // DrawTextW requires &mut [u16]; we cast since it doesn't mutate the buffer.
        let wide_slice = |v: &Vec<u16>| -> &mut [u16] {
            std::slice::from_raw_parts_mut(v.as_ptr() as *mut u16, v.len())
        };

        // Title
        let ft = make_font(14, true);
        SelectObject(hdc, ft.into());
        SetTextColor(hdc, COL_TITLE);
        let mut rc = RECT { left: PAD_X, top: PAD_Y,
            right: state.close_rect.left - 4, bottom: PAD_Y + 20 };
        DrawTextW(hdc, wide_slice(&state.title), &mut rc, DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        DeleteObject(ft.into());

        // Close ×
        let fc = make_font(12, false);
        SelectObject(hdc, fc.into());
        SetTextColor(hdc, COL_CLOSE);
        let mut close_text = to_wide("✕");
        let mut cr = state.close_rect;
        DrawTextW(hdc, close_text.as_mut_slice(), &mut cr, DT_SINGLELINE | DT_NOPREFIX);
        DeleteObject(fc.into());

        // Body
        let fb = make_font(12, false);
        SelectObject(hdc, fb.into());
        SetTextColor(hdc, COL_BODY);
        let mut br = RECT { left: PAD_X, top: PAD_Y + 28, right: W - PAD_X, bottom: H - PAD_Y };
        DrawTextW(hdc, wide_slice(&state.body), &mut br, DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX);
        DeleteObject(fb.into());

        EndPaint(hwnd, &ps);
    }
}

fn make_font(size: i32, bold: bool) -> HFONT {
    use windows::Win32::Graphics::Gdi::{
        FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY,
    };
    let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    unsafe {
        CreateFontW(-size, 0, 0, 0,
            if bold { 700 } else { 400 },
            0, 0, 0,
            FONT_CHARSET(1),          // DEFAULT_CHARSET
            FONT_OUTPUT_PRECISION(0), // OUT_DEFAULT_PRECIS
            FONT_CLIP_PRECISION(0),   // CLIP_DEFAULT_PRECIS
            FONT_QUALITY(0),          // DEFAULT_QUALITY
            0,
            PCWSTR(face.as_ptr()))
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn ensure_class_registered() -> windows::core::Result<()> {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let mut result = Ok(());
    ONCE.call_once(|| unsafe {
        let hinstance = match GetModuleHandleW(PCWSTR::null()) {
            Ok(h) => h,
            Err(e) => { result = Err(e); return; }
        };
        let wc = WNDCLASSEXW {
            cbSize:        std::mem::size_of::<WNDCLASSEXW>() as u32,
            style:         CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc:   Some(banner_wnd_proc),
            hInstance:     HINSTANCE(hinstance.0),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
    result
}
