//! Persistent settings and the last playback position.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Session {
    pub path: Option<PathBuf>,
    pub position_ms: u64,
}

impl Session {
    pub fn position(&self) -> Duration {
        Duration::from_millis(self.position_ms)
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("media")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn session_path() -> PathBuf {
    config_dir().join("session.toml")
}

pub fn load_settings() -> Settings {
    read_toml::<Settings>(&settings_path())
        .unwrap_or_default()
        .sanitized()
}

pub fn load_session() -> Session {
    read_toml::<Session>(&session_path()).unwrap_or_default()
}

pub fn save_settings(settings: &Settings) -> Result<(), String> {
    write_toml(&settings_path(), settings)
}

pub fn save_session(session: &Session) -> Result<(), String> {
    write_toml(&session_path(), session)
}

fn read_toml<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    toml::from_str(&text).ok()
}

fn write_toml<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = toml::to_string_pretty(value).map_err(|err| err.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, text).map_err(|err| err.to_string())?;
    if std::fs::rename(&temporary, path).is_err() {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&temporary, path).map_err(|err| err.to_string())?;
    }
    Ok(())
}
