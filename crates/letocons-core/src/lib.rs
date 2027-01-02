//! letocons core: domain model, SQLite storage, tariffs, consumption analysis, braille charts,
//! imports/exports and the device-exchange bundle. Shared by the Linux TUI and (through the
//! bundle format and future UniFFI bindings) the Android app.

pub mod analysis;
pub mod backup;
pub mod charts;
pub mod db;
pub mod exchange;
pub mod model;
pub mod seed;
pub mod serial;
pub mod sync;
pub mod tariff;

pub use analysis::*;
pub use backup::*;
pub use charts::*;
pub use db::Db;
pub use exchange::*;
pub use model::*;
pub use seed::*;
pub use serial::*;
pub use sync::*;
pub use tariff::*;

/// Default data directory: `$XDG_DATA_HOME/letocons` (usually `~/.local/share/letocons`).
pub fn default_data_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("LETOCONS_DATA_DIR") {
        if !dir.trim().is_empty() {
            return std::path::PathBuf::from(dir);
        }
    }
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("letocons")
}

/// Default config path: `$XDG_CONFIG_HOME/letocons/config.toml` (or `$LETOCONS_CONFIG`).
pub fn default_config_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("LETOCONS_CONFIG") {
        if !p.trim().is_empty() {
            return std::path::PathBuf::from(p);
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("letocons")
        .join("config.toml")
}
