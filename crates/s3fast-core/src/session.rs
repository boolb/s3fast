use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::accounts::AppConfig;
use crate::error::{Result, S3FastError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    PtBr,
    Es,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::En, Language::PtBr, Language::Es];

    pub const fn label(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::PtBr => "Português (BR)",
            Language::Es => "Español",
        }
    }

    pub const fn short_code(self) -> &'static str {
        match self {
            Language::En => "EN",
            Language::PtBr => "PT",
            Language::Es => "ES",
        }
    }

    pub const fn next(self) -> Language {
        match self {
            Language::En => Language::PtBr,
            Language::PtBr => Language::Es,
            Language::Es => Language::En,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Language::En => 0,
            Language::PtBr => 1,
            Language::Es => 2,
        }
    }

    pub const fn from_u8(v: u8) -> Language {
        match v {
            1 => Language::PtBr,
            2 => Language::Es,
            _ => Language::En,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub account_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    #[serde(default)]
    pub prefix: String,
}

fn default_dark_mode() -> bool {
    true
}

fn default_minimize_to_tray() -> bool {
    cfg!(target_os = "windows")
}

fn default_auto_check_updates() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    #[serde(default = "default_dark_mode")]
    pub dark_mode: bool,
    #[serde(default)]
    pub language: Language,
    #[serde(default = "default_minimize_to_tray")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub expanded_accounts: Vec<String>,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_tab_index: Option<usize>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            dark_mode: default_dark_mode(),
            language: Language::default(),
            minimize_to_tray: default_minimize_to_tray(),
            auto_check_updates: default_auto_check_updates(),
            expanded_accounts: Vec::new(),
            tabs: Vec::new(),
            active_tab_index: None,
        }
    }
}

impl SessionState {
    pub fn session_path() -> Result<PathBuf> {
        Ok(AppConfig::app_data_dir()?.join("session.json"))
    }

    pub fn load() -> Self {
        match Self::session_path() {
            Ok(path) => Self::load_from(&path),
            Err(_) => Self::default(),
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let try_read = |p: &Path| -> Option<Self> {
            let raw = std::fs::read_to_string(p).ok()?;
            match serde_json::from_str::<Self>(&raw) {
                Ok(state) => Some(state),
                Err(err) => {
                    tracing::warn!("Failed to parse session state {}: {err}", p.display());
                    None
                }
            }
        };

        try_read(path)
            .or_else(|| try_read(&path.with_extension("json.tmp")))
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::session_path()?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let serialized = serde_json::to_string_pretty(self)
            .map_err(|err| S3FastError::Config(format!("Failed to serialize session: {err}")))?;
        let tmp_path = path.with_extension("json.tmp");
        std::fs::write(&tmp_path, serialized)?;
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn session_roundtrip_and_tmp_fallback() {
        let tmp_dir = std::env::temp_dir().join(format!("s3fast_sess_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let path = tmp_dir.join("session.json");

        let state = SessionState {
            dark_mode: false,
            language: Language::PtBr,
            minimize_to_tray: false,
            auto_check_updates: false,
            expanded_accounts: vec!["acc-1".into(), "acc-2".into()],
            tabs: vec![
                SavedTab {
                    account_id: "acc-1".into(),
                    bucket: Some("my-bucket".into()),
                    prefix: "logs/2026/".into(),
                },
                SavedTab {
                    account_id: "acc-2".into(),
                    bucket: None,
                    prefix: String::new(),
                },
            ],
            active_tab_index: Some(1),
        };

        state.save_to(&path).unwrap();
        assert!(path.exists());
        assert_eq!(SessionState::load_from(&path), state);

        // Simulate crash mid-save where only .tmp exists.
        let tmp_file = path.with_extension("json.tmp");
        std::fs::rename(&path, &tmp_file).unwrap();
        assert!(!path.exists());
        assert_eq!(SessionState::load_from(&path), state);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
