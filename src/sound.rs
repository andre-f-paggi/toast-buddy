use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use crate::logger::log;
use crate::models::HookKind;

fn assets_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("assets")))
        .unwrap_or_else(|| PathBuf::from("assets"))
}

pub fn play(kind: HookKind) {
    let file = match kind {
        HookKind::Notification => "notification.wav",
        HookKind::SubagentStop => "subagent-stop.wav",
        HookKind::Stop         => "stop.wav",
    };
    let path = assets_dir().join(file);
    if !path.exists() {
        log(&format!("Sound file missing: {}", path.display()));
        return;
    }
    // Encode to null-terminated UTF-16.
    let wide: Vec<u16> = path.to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        PlaySoundW(
            PCWSTR(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        );
    }
}
