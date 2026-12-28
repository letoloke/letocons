//! User configuration (`~/.config/letocons/config.toml`) and filesystem layout.

use letocons_core::{default_config_path, default_data_dir};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Folder where SQLite snapshots and audit photos are mirrored after every change.
    pub backup_dir: Option<String>,
    /// Number of database snapshots to keep in the backup folder (0 = keep all).
    #[serde(default = "default_keep")]
    pub backup_keep: usize,
    #[serde(default = "default_true")]
    pub notifications: bool,
    /// Create a full daily backup (SQLite snapshot + all local photos) when the app opens,
    /// at most once per calendar day.
    #[serde(default = "default_true")]
    pub daily_backup: bool,
    /// UI language: "es" (default) or "en".
    #[serde(default = "default_language")]
    pub language: String,
    /// Last LocalSend destination alias or IP used by `z` (optional).
    #[serde(default)]
    pub localsend_target: Option<String>,
    /// Optional Google Gemini API key for AI photo analysis (also reads GEMINI_API_KEY).
    #[serde(default)]
    pub gemini_api_key: Option<String>,
    /// Optional Gemini model id (default: gemini-3.5-flash-lite).
    #[serde(default)]
    pub gemini_model: Option<String>,
}

fn default_keep() -> usize {
    120
}
fn default_true() -> bool {
    true
}
fn default_language() -> String {
    "es".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            backup_dir: None,
            backup_keep: default_keep(),
            notifications: true,
            daily_backup: true,
            language: default_language(),
            localsend_target: None,
            gemini_api_key: None,
            gemini_model: None,
        }
    }
}

impl Config {
    pub fn backup_dir(&self, data_dir: &Path) -> PathBuf {
        match self.backup_dir.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => {
                let pb = PathBuf::from(p);
                if pb.is_absolute() {
                    pb
                } else {
                    data_dir.join(pb)
                }
            }
            _ => data_dir.join("backups"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub photos_dir: PathBuf,
    pub config_path: PathBuf,
}

impl Paths {
    pub fn resolve(data_dir: Option<&str>, config: Option<&str>) -> Self {
        let data_dir = data_dir
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_data_dir);
        let config_path = config
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_config_path);
        Self {
            db_path: data_dir.join("letocons.db"),
            photos_dir: data_dir.join("photos"),
            data_dir,
            config_path,
        }
    }
}

pub fn load_config(path: &Path, data_dir: &Path) -> Config {
    if let Ok(text) = std::fs::read_to_string(path) {
        if let Ok(mut cfg) = toml::from_str::<Config>(&text) {
            if cfg.backup_keep == 0 {
                // 0 is a valid explicit value only if it was present; default otherwise.
                cfg.backup_keep = cfg.backup_keep.max(0);
            }
            if !cfg.language.eq_ignore_ascii_case("en") && !cfg.language.eq_ignore_ascii_case("es") {
                cfg.language = "es".to_string();
            } else {
                cfg.language = cfg.language.to_ascii_lowercase();
            }
            return cfg;
        }
    }
    let cfg = Config {
        backup_dir: Some(data_dir.join("backups").to_string_lossy().to_string()),
        ..Default::default()
    };
    let _ = save_config(path, &cfg);
    cfg
}

pub fn save_config(path: &Path, cfg: &Config) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(cfg)?;
    std::fs::write(path, text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_with_optional_localsend_target() {
        for target in [None, Some("Kind Raspberry".to_string())] {
            let dir = std::env::temp_dir().join(format!("letocons-cfg-test-{}-{}", std::process::id(), target.is_some()));
            let path = dir.join("config.toml");
            let mut cfg = Config::default();
            cfg.localsend_target = target.clone();
            save_config(&path, &cfg).unwrap();
            let loaded = load_config(&path, &dir);
            assert_eq!(loaded.localsend_target, target);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
