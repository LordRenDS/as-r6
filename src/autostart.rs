//! Windows Registry autostart integration (`HKCU\...\Run`).
//!
//! Manages launching `as-r6` minimized to the system tray when the current
//! Windows user signs in.

use std::io;
use std::path::Path;

use thiserror::Error;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
use winreg::RegKey;

/// Windows Registry Run subkey path under `HKEY_CURRENT_USER`.
pub const RUN_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Registry value name used by the AttackShark R6 desktop utility.
pub const APP_REG_NAME: &str = "AttackSharkR6";

/// Errors returned when querying or updating Windows autostart registration.
#[derive(Debug, Error)]
pub enum AutostartError {
    /// Underlying Windows registry or executable path lookup failure.
    #[error("autostart registry error: {0}")]
    Io(#[from] io::Error),
}

/// Formats the quoted autostart command line launching `exe_path` minimized to tray.
#[must_use]
pub fn build_autostart_command(exe_path: &Path) -> String {
    format!("\"{}\" --minimized", exe_path.display())
}

/// Checks whether `"AttackSharkR6"` is registered under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn is_autostart_enabled() -> Result<bool, AutostartError> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = match hkcu.open_subkey(RUN_REG_PATH) {
        Ok(key) => key,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(AutostartError::Io(err)),
    };

    match key.get_value::<String, _>(APP_REG_NAME) {
        Ok(value) => Ok(!value.trim().is_empty()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(AutostartError::Io(err)),
    }
}

/// Enables or disables launching the current executable on user login under `HKCU\...\Run`.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), AutostartError> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    if enabled {
        let exe_path = std::env::current_exe()?;
        let command = build_autostart_command(&exe_path);
        let (key, _) = hkcu.create_subkey(RUN_REG_PATH)?;
        key.set_value(APP_REG_NAME, &command)?;
        return Ok(());
    }

    let key = match hkcu.open_subkey_with_flags(RUN_REG_PATH, KEY_SET_VALUE) {
        Ok(key) => key,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(AutostartError::Io(err)),
    };

    match key.delete_value(APP_REG_NAME) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(AutostartError::Io(err)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn build_autostart_command_quotes_paths_with_spaces() {
        let spaced = Path::new(r"C:\Program Files\AttackShark R6\as-r6.exe");
        assert_eq!(
            build_autostart_command(spaced),
            "\"C:\\Program Files\\AttackShark R6\\as-r6.exe\" --minimized"
        );

        let plain = Path::new(r"D:\Tools\as-r6.exe");
        assert_eq!(
            build_autostart_command(plain),
            "\"D:\\Tools\\as-r6.exe\" --minimized"
        );
    }
}
