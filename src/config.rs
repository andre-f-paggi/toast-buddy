use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use crate::models::NotificationMode;
use crate::logger::log;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub mode: NotificationMode,
}

impl Default for Config {
    fn default() -> Self {
        Config { mode: NotificationMode::Banner }
    }
}

impl Config {
    fn path() -> PathBuf {
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("ToastBuddy").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(text) => match serde_json::from_str(&text) {
                    Ok(cfg) => return cfg,
                    Err(e) => log(&format!("Config parse error: {e}")),
                },
                Err(e) => log(&format!("Config read error: {e}")),
            }
        }
        Config::default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(&path, text) {
                    log(&format!("Config write error: {e}"));
                }
            }
            Err(e) => log(&format!("Config serialize error: {e}")),
        }
    }
}
