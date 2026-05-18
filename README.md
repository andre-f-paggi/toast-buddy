# Toast Buddy

Lightweight Windows tray notifier for Claude Code hook events. Rust rewrite of
[ClaudeToastBuddy](https://github.com/andre-f-paggi/claude-config/tree/master/stow/windows/ClaudeToastBuddy)
— same features, far smaller memory footprint.

## What it does

Listens on a named pipe (`\\.\pipe\claude-toast-buddy`) for JSON hook events
from Claude Code, then surfaces them as either:

- a **custom banner** (always-on-top overlay that bypasses Focus Assist), or
- a **Windows balloon tooltip** from the tray icon

Clicking a banner returns focus to the originating Windows Terminal window and
re-selects the exact tab the hook fired from (UI Automation).

## Hook message format

Send a single-line JSON object to the pipe:

```json
{ "kind": "Notification", "pid": 12345, "projectDir": "C:\\repos\\foo", "branch": "main" }
```

Where `kind` is `"Notification"` | `"Stop"` | `"SubagentStop"`.

## Architecture

| Module | Role |
|---|---|
| `main.rs` | Singleton mutex, COM init, message-only window, Win32 message loop |
| `tray.rs` | `Shell_NotifyIcon` + Win32 `TrackPopupMenu` context menu |
| `banner.rs` | Custom overlay (`WS_POPUP` + DWM rounded corners + GDI paint) |
| `pipe_server.rs` | Tokio async named pipe server |
| `notification.rs` | Compose title/body, dispatch to banner or balloon |
| `wt_tab.rs` | UIAutomation snapshot/restore of WT tab |
| `hwnd_resolver.rs` | Walk parent-PID chain to find the WindowsTerminal HWND |
| `sound.rs` | `PlaySoundW` for the three event tones |
| `config.rs` | JSON config in `%LOCALAPPDATA%\ToastBuddy\` |

No WPF, no WinForms, no managed runtime — just Win32 + WinRT via `windows-rs`.

## Build

```powershell
cargo build --release
```

Output: `target\release\toast-buddy.exe` (~470 KB, statically linked Rust).

## Status

Initial port — compiles cleanly. Runtime testing pending.
