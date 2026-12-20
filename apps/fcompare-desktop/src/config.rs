//! Local persistence: sessions, recent pairs and the desktop appearance choice.
//!
//! Everything lives in one small folder (overridable via `FCOMPARE_CONFIG_DIR`),
//! keeping fcompare portable and easy to audit.

use std::path::PathBuf;

use cpui::Appearance;
use fcompare_core::{RecentFiles, Session, SessionLibrary};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn label_zh(self) -> &'static str {
        match self {
            ThemeChoice::System => "跟随系统",
            ThemeChoice::Light => "浅色",
            ThemeChoice::Dark => "深色",
        }
    }

    pub fn appearance(self) -> Appearance {
        match self {
            ThemeChoice::System => Appearance::System,
            ThemeChoice::Light => Appearance::Light,
            ThemeChoice::Dark => Appearance::Dark,
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemeChoice::System => ThemeChoice::Light,
            ThemeChoice::Light => ThemeChoice::Dark,
            ThemeChoice::Dark => ThemeChoice::System,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    theme: ThemeChoice,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
        }
    }
}

/// The single folder that holds `session.json`, `recent.json` and `prefs.json`.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FCOMPARE_CONFIG_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Some(appdata) = std::env::var_os("APPDATA")
        && !appdata.is_empty()
    {
        return PathBuf::from(appdata).join("fcompare");
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join(".config").join("fcompare");
    }
    PathBuf::from(".fcompare")
}

pub fn session_path() -> PathBuf {
    config_dir().join("session.json")
}

pub fn recent_path() -> PathBuf {
    config_dir().join("recent.json")
}

pub fn prefs_path() -> PathBuf {
    config_dir().join("prefs.json")
}

pub fn saved_sessions_path() -> PathBuf {
    config_dir().join("sessions.json")
}

pub fn load_session() -> Session {
    Session::load_or_default(&session_path())
}

pub fn load_recent() -> RecentFiles {
    RecentFiles::load_or_default(&recent_path())
}

pub fn save_recent(recent: &RecentFiles) {
    let _ = recent.save(&recent_path());
}

pub fn load_saved_sessions() -> SessionLibrary {
    SessionLibrary::load_or_default(&saved_sessions_path())
}

pub fn load_theme() -> ThemeChoice {
    std::fs::read(prefs_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Preferences>(&bytes).ok())
        .map(|prefs| prefs.theme)
        .unwrap_or_default()
}

pub fn save_theme(theme: ThemeChoice) {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let prefs = Preferences { theme };
    if let Ok(json) = serde_json::to_vec_pretty(&prefs) {
        let _ = std::fs::write(prefs_path(), json);
    }
}
