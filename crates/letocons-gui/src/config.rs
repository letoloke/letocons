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
    /// Optional Google Gemini API key for AI photo analysis (also reads GEMINI_API_KEY).
    #[serde(default)]
    pub gemini_api_key: Option<String>,
    /// Optional Gemini model id (default: gemini-3.5-flash-lite).
    #[serde(default)]
    pub gemini_model: Option<String>,
    /// Start the LAN sync endpoint while the desktop app is running.
    #[serde(default = "default_true")]
    pub sync_enabled: bool,
    /// Port for the Android companion LAN sync endpoint (default 8788).
    #[serde(default = "default_sync_port")]
    pub sync_port: u16,
    /// Shared synchronization token generated on first launch.
    #[serde(default)]
    pub sync_token: String,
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
fn default_sync_port() -> u16 {
    letocons_core::sync::DEFAULT_SYNC_PORT
}

impl Default for Config {
    fn default() -> Self {
        Self {
            backup_dir: None,
            backup_keep: default_keep(),
            notifications: true,
            daily_backup: true,
            language: default_language(),
            gemini_api_key: None,
            gemini_model: None,
            sync_enabled: true,
            sync_port: letocons_core::sync::DEFAULT_SYNC_PORT,
            sync_token: String::new(),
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
    let mut changed = false;
    let mut cfg = if let Ok(text) = std::fs::read_to_string(path) {
        match toml::from_str::<Config>(&text) {
            Ok(cfg) => cfg,
            Err(_) => {
                changed = true;
                Config {
                    backup_dir: Some(data_dir.join("backups").to_string_lossy().to_string()),
                    ..Default::default()
                }
            }
        }
    } else {
        changed = true;
        Config {
            backup_dir: Some(data_dir.join("backups").to_string_lossy().to_string()),
            ..Default::default()
        }
    };
    if cfg.backup_keep == 0 {
        cfg.backup_keep = cfg.backup_keep.max(0);
    }
    if !cfg.language.eq_ignore_ascii_case("en") && !cfg.language.eq_ignore_ascii_case("es") {
        cfg.language = "es".to_string();
    } else {
        cfg.language = cfg.language.to_ascii_lowercase();
    }
    if cfg.sync_port == 0 {
        cfg.sync_port = letocons_core::sync::DEFAULT_SYNC_PORT;
        changed = true;
    }
    if cfg.sync_token.trim().len() < 16 {
        cfg.sync_token = letocons_core::sync::generate_token();
        changed = true;
    }
    if changed {
        let _ = save_config(path, &cfg);
    }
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
