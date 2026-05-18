use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW,
    PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::GetProcessImageFileNameW;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};
use crate::logger::log;

/// Walk the parent-process chain from `start_pid` looking for WindowsTerminal.exe.
/// Falls back to the first visible main window found on the way up.
pub fn resolve_terminal_hwnd(start_pid: u32) -> HWND {
    let parent_map = build_parent_map();
    let mut fallback = HWND::default();
    let mut current = start_pid;

    for depth in 0..12 {
        if current == 0 { break; }

        let name = process_name(current);
        let hwnd = find_main_window(current);

        log(&format!("  walk depth={depth} pid={current} name={name} hwnd=0x{:X}",
            hwnd.0 as usize));

        if name.eq_ignore_ascii_case("WindowsTerminal") && hwnd != HWND::default() {
            return hwnd;
        }
        if fallback == HWND::default() && hwnd != HWND::default() {
            fallback = hwnd;
        }

        current = parent_map.get(&current).copied().unwrap_or(0);
        if current == start_pid { break; }
    }
    fallback
}

fn build_parent_map() -> std::collections::HashMap<u32, u32> {
    let mut map = std::collections::HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                if Process32NextW(snap, &mut entry).is_err() { break; }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    map
}

fn process_name(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 260];
        let len = GetProcessImageFileNameW(h, &mut buf);
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if len == 0 { return String::new(); }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        std::path::Path::new(&full)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

fn find_main_window(pid: u32) -> HWND {
    struct Search { pid: u32, hwnd: HWND }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let s = &mut *(lparam.0 as *mut Search);
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        if owner == s.pid && IsWindowVisible(hwnd).as_bool() && s.hwnd == HWND::default() {
            s.hwnd = hwnd;
        }
        BOOL(1)
    }
    let mut search = Search { pid, hwnd: HWND::default() };
    unsafe {
        EnumWindows(Some(enum_cb), LPARAM(&mut search as *mut _ as isize)).ok();
    }
    search.hwnd
}

pub fn focus_window(hwnd: HWND) {
    if hwnd == HWND::default() { return; }
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
    };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            ShowWindowAsync(hwnd, SW_RESTORE).ok();
        }
        SetForegroundWindow(hwnd).ok();
    }
}
