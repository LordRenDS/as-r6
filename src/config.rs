//! Persistent application configuration, CLI argument parsing, and saved user presets.
//!
//! Stores user preferences, saved macro timelines, and custom mouse profiles in
//! `%APPDATA%\as-r6\settings.json` (falling back to `%TEMP%\as-r6\settings.json`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::protocol::commands::MacroEvent;
use crate::protocol::device::MouseState;

/// Minimum allowed battery telemetry polling interval in seconds.
pub const MIN_BATTERY_POLL_SECS: u64 = 5;
/// Maximum allowed battery telemetry polling interval in seconds.
pub const MAX_BATTERY_POLL_SECS: u64 = 300;
/// Default battery telemetry polling interval in seconds.
pub const DEFAULT_BATTERY_POLL_SECS: u64 = 15;

const APP_DIR_NAME: &str = "as-r6";
const SETTINGS_FILE_NAME: &str = "settings.json";

/// Errors returned while loading or saving [`AppSettings`].
#[derive(Debug, Error)]
pub enum ConfigError {
    /// Filesystem read, write, or parent directory creation failure.
    #[error("config I/O error at {path}: {source}")]
    Io {
        /// Path associated with the failing I/O operation.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// JSON serialization or deserialization failure.
    #[error("config JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Supported UI and system-tray localization languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    /// Russian localization (default).
    #[default]
    Ru,
    /// English localization.
    En,
}

/// Parsed command-line launch flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CliArgs {
    /// Launch hidden in the system tray without showing the main window immediately.
    pub minimized: bool,
}

impl CliArgs {
    /// Parses launch flags from the current process's `std::env::args()`.
    #[must_use]
    pub fn from_env() -> Self {
        parse_cli_args(std::env::args().skip(1))
    }
}

/// Parses command-line flags from any string iterator, recognizing `--minimized` and `-m`.
#[must_use]
pub fn parse_cli_args<I, S>(args: I) -> CliArgs
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let minimized = args
        .into_iter()
        .any(|arg| matches!(arg.as_ref(), "--minimized" | "-m"));
    CliArgs { minimized }
}

/// User-saved macro timeline stored locally alongside its slot ID and label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMacro {
    /// Onboard macro slot ID (`1..=29`).
    pub id: u16,
    /// Human-readable macro name.
    pub name: String,
    /// Recorded sequence of keyboard, mouse, scroll, and delay events.
    pub events: Vec<MacroEvent>,
}

/// Named local preset capturing a complete [`MouseState`] configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedProfile {
    /// Human-readable profile name.
    pub name: String,
    /// Complete AttackShark R6 configuration snapshot.
    pub state: MouseState,
}

/// Persistent desktop application settings (`settings.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Active UI and system tray language.
    pub language: Language,
    /// Hide the main window to the system tray on close instead of exiting.
    pub minimize_to_tray: bool,
    /// Start minimized to the system tray on normal launches.
    pub start_minimized: bool,
    /// Whether Windows startup autostart is enabled.
    pub autostart: bool,
    /// Battery polling interval in seconds (clamped to `5..=300`).
    pub battery_poll_secs: u64,
    /// Locally persisted macro definitions.
    pub macros: Vec<SavedMacro>,
    /// Locally persisted custom mouse profile presets.
    pub custom_profiles: Vec<SavedProfile>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::Ru,
            minimize_to_tray: true,
            start_minimized: false,
            autostart: false,
            battery_poll_secs: DEFAULT_BATTERY_POLL_SECS,
            macros: Vec::new(),
            custom_profiles: Vec::new(),
        }
    }
}

impl AppSettings {
    /// Clamps configurable numeric bounds in-place (such as `battery_poll_secs` to `5..=300`).
    pub fn clamp_fields(&mut self) {
        self.battery_poll_secs = self
            .battery_poll_secs
            .clamp(MIN_BATTERY_POLL_SECS, MAX_BATTERY_POLL_SECS);
    }

    /// Returns a cloned copy of `self` with all field bounds enforced.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut copy = self.clone();
        copy.clamp_fields();
        copy
    }
}

/// Returns the default configuration directory (`%APPDATA%\as-r6`, or `%TEMP%\as-r6` fallback).
#[must_use]
pub fn default_config_dir() -> PathBuf {
    match std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        Some(appdata) => PathBuf::from(appdata).join(APP_DIR_NAME),
        None => std::env::temp_dir().join(APP_DIR_NAME),
    }
}

/// Returns the default path to `settings.json` inside [`default_config_dir`].
#[must_use]
pub fn default_settings_path() -> PathBuf {
    default_config_dir().join(SETTINGS_FILE_NAME)
}

/// Loads [`AppSettings`] from `path`, returning [`AppSettings::default`] if the file does not exist.
pub fn load_from_path(path: &Path) -> Result<AppSettings, ConfigError> {
    let raw = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppSettings::default());
        }
        Err(source) => {
            return Err(ConfigError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    let mut settings: AppSettings = serde_json::from_str(&raw)?;
    settings.clamp_fields();
    Ok(settings)
}

/// Serializes `settings` as pretty JSON to `path`, creating missing parent directories automatically.
pub fn save_to_path(path: &Path, settings: &AppSettings) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
    }

    let normalized = settings.normalized();
    let json = serde_json::to_string_pretty(&normalized)?;
    std::fs::write(path, json).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Loads [`AppSettings`] from [`default_settings_path`].
pub fn load_default() -> Result<AppSettings, ConfigError> {
    load_from_path(&default_settings_path())
}

/// Saves `settings` to [`default_settings_path`].
pub fn save_default(settings: &AppSettings) -> Result<(), ConfigError> {
    save_to_path(&default_settings_path(), settings)
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "as_r6_config_test_{name}_{}_{}",
            std::process::id(),
            nanos
        ))
    }

    #[test]
    fn parse_cli_args_handles_minimized_flags_and_empty_input() {
        assert!(!parse_cli_args::<[&str; 0], &str>([]).minimized);
        assert!(!parse_cli_args(["as-r6.exe", "--verbose"]).minimized);
        assert!(parse_cli_args(["--minimized"]).minimized);
        assert!(parse_cli_args(["-m"]).minimized);
        assert!(parse_cli_args(["as-r6.exe", "--foo", "-m"]).minimized);
    }

    #[test]
    fn missing_file_returns_default_settings() {
        let dir = unique_temp_dir("missing");
        let path = dir.join("nested").join("settings.json");

        let loaded = load_from_path(&path).expect("missing file should succeed with defaults");
        assert_eq!(loaded, AppSettings::default());
        assert_eq!(loaded.language, Language::Ru);
        assert!(loaded.minimize_to_tray);
        assert!(!loaded.start_minimized);
        assert!(!loaded.autostart);
        assert_eq!(loaded.battery_poll_secs, 15);
    }

    #[test]
    fn roundtrip_save_and_load_preserves_settings_and_clamps_poll_interval() {
        let root = unique_temp_dir("roundtrip");
        let path = root.join("sub").join("settings.json");

        let settings = AppSettings {
            language: Language::En,
            minimize_to_tray: false,
            start_minimized: true,
            autostart: true,
            battery_poll_secs: 999,
            macros: vec![SavedMacro {
                id: 1,
                name: "Quick Burst".to_owned(),
                events: vec![
                    MacroEvent::KeyDown(0x04),
                    MacroEvent::DelayMs(25),
                    MacroEvent::KeyUp(0x04),
                ],
            }],
            custom_profiles: vec![SavedProfile {
                name: "FPS Low Sens".to_owned(),
                state: MouseState::default(),
            }],
        };

        save_to_path(&path, &settings).expect("save settings");
        let loaded = load_from_path(&path).expect("load settings");

        let mut expected = settings;
        expected.battery_poll_secs = MAX_BATTERY_POLL_SECS;
        assert_eq!(loaded, expected);

        let low_poll_json = r#"{"battery_poll_secs": 1}"#;
        std::fs::write(&path, low_poll_json).expect("write partial json");
        let clamped_low = load_from_path(&path).expect("load partial json");
        assert_eq!(clamped_low.battery_poll_secs, MIN_BATTERY_POLL_SECS);
        assert_eq!(clamped_low.language, Language::Ru);

        std::fs::write(&path, "{ invalid json").expect("write malformed json");
        assert!(matches!(load_from_path(&path), Err(ConfigError::Json(_))));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn default_paths_end_with_expected_components() {
        let dir = default_config_dir();
        let file = default_settings_path();
        assert_eq!(dir.file_name().and_then(|s| s.to_str()), Some("as-r6"));
        assert_eq!(
            file.file_name().and_then(|s| s.to_str()),
            Some("settings.json")
        );
        assert_eq!(file.parent(), Some(dir.as_path()));
    }
}
