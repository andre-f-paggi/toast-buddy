use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64  = 512 * 1024;
const KEEP_BYTES: u64 = 256 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

pub fn log_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("ToastBuddy").join("buddy.log")
}

pub fn log(msg: &str) {
    let _guard = LOCK.lock();
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    rotate_if_needed(&path);
    let line = format!("[{}] {}\n",
        chrono_now(), msg);
    let _ = std::fs::OpenOptions::new()
        .create(true).append(true).open(&path)
        .and_then(|mut f| f.write_all(line.as_bytes()));
}

fn chrono_now() -> String {
    // Simple ISO-ish timestamp without pulling in chrono crate.
    // Use SYSTEMTIME via Win32 for accuracy.
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Format as rough ISO: not timezone-aware but adequate for a log.
    let s = secs % 86400;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    let days = secs / 86400;
    // Days since epoch (1970-01-01) — rough date calc
    let year = 1970 + days / 365;
    format!("{year}-??-?? {:02}:{:02}:{:02}Z", h, m, sec)
}

fn rotate_if_needed(path: &PathBuf) {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return,
    };
    if meta.len() <= MAX_BYTES {
        return;
    }
    let keep = KEEP_BYTES as usize;
    let mut tail = vec![0u8; keep];
    let read = (|| {
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::End(-(keep as i64)))?;
        f.read(&mut tail)
    })();
    let n = match read {
        Ok(n) => n,
        Err(_) => return,
    };
    // Skip to first newline so we don't keep a partial line.
    let start = tail[..n].iter().position(|&b| b == b'\n')
        .map(|i| i + 1).unwrap_or(0);
    let _ = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true).truncate(true).open(path)?;
        let header = format!(
            "[rotated] --- older entries discarded ---\n");
        f.write_all(header.as_bytes())?;
        f.write_all(&tail[start..n])
    })();
}
