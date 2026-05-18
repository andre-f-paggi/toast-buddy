use std::path::Path;
use windows::Win32::Foundation::HWND;
use crate::models::{HookKind, HookMessage, NotificationMode};
use crate::wt_tab::TabSnapshot;
use crate::{hwnd_resolver, sound, wt_tab};
use crate::logger::log;

/// Everything needed to focus the originating terminal on click.
#[derive(Debug, Clone)]
pub struct ClickTarget {
    pub hwnd: HWND,
    pub tab:  Option<TabSnapshot>,
}

pub fn handle(msg: &HookMessage, mode: NotificationMode) {
    let hwnd = hwnd_resolver::resolve_terminal_hwnd(msg.pid);
    let tab  = wt_tab::capture_active_tab(hwnd);
    log(&format!("Resolved hwnd=0x{:X} tab={}", hwnd.0 as usize,
        tab.as_ref().map(|t| t.to_string()).unwrap_or_else(|| "<none>".into())));

    let target = ClickTarget { hwnd, tab };
    let (title, body) = compose(msg);

    sound::play(msg.kind);
    dispatch(&title, &body, target, mode);
}

pub fn test(kind: HookKind, mode: NotificationMode) {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let hwnd = unsafe { GetForegroundWindow() };
    let tab  = wt_tab::capture_active_tab(hwnd);
    log(&format!("Test kind={kind:?} hwnd=0x{:X}", hwnd.0 as usize));

    let fake = HookMessage { kind, pid: 0, project_dir: Some("test".into()), branch: Some("test".into()) };
    let (title, body) = compose(&fake);
    let target = ClickTarget { hwnd, tab };

    sound::play(kind);
    dispatch(&title, &body, target, mode);
}

fn dispatch(title: &str, body: &str, target: ClickTarget, mode: NotificationMode) {
    log(&format!("Dispatching mode={mode:?}"));
    match mode {
        NotificationMode::Banner => crate::banner::show(title, body, target),
        NotificationMode::Toast  => crate::tray::show_balloon(title, body),
    }
}

fn compose(msg: &HookMessage) -> (String, String) {
    let project = msg.project_dir.as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| Path::new(s.trim_end_matches(['\\', '/']))
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| s.to_owned()))
        .unwrap_or_else(|| "(no project)".into());

    let branch = msg.branch.as_deref().unwrap_or("")
        .trim_start_matches("ref: refs/heads/")
        .trim()
        .to_owned();

    let location = if branch.is_empty() {
        project
    } else {
        format!("{project} ({branch})")
    };

    match msg.kind {
        HookKind::Notification => (
            "Claude needs you".into(),
            format!("Waiting for input — {location}"),
        ),
        HookKind::SubagentStop => (
            "Subagent finished".into(),
            location,
        ),
        HookKind::Stop => (
            "Claude task done".into(),
            format!("{location} — click to return"),
        ),
    }
}

pub fn activate(target: &ClickTarget) {
    if let Some(tab) = &target.tab {
        wt_tab::select_tab(target.hwnd, tab);
    }
    hwnd_resolver::focus_window(target.hwnd);
}
