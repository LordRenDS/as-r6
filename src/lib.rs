//! Core library for the AttackShark R6 desktop utility (`as-r6`).

pub mod autostart;
pub mod config;
pub mod dfu;
pub mod protocol;
pub mod tray;
pub mod ui;

/// Formats the application version string for display.
///
/// Release builds (`is_debug == false`) render `v<version>`. Debug/dev builds
/// include `-dev` and, when available, the short git commit SHA.
pub fn format_app_version(pkg_version: &str, git_sha: Option<&str>, is_debug: bool) -> String {
    if !is_debug {
        return format!("v{pkg_version}");
    }

    match git_sha.map(str::trim).filter(|sha| !sha.is_empty()) {
        Some(sha) => format!("v{pkg_version}-dev ({sha})"),
        None => format!("v{pkg_version}-dev"),
    }
}

/// Returns the version label for the current build (`vX.Y.Z` or `vX.Y.Z-dev (<sha>)`).
pub fn app_version_label() -> String {
    format_app_version(
        env!("CARGO_PKG_VERSION"),
        option_env!("AS_R6_GIT_SHA"),
        cfg!(debug_assertions),
    )
}

#[cfg(test)]
mod tests {
    use super::{app_version_label, format_app_version};

    #[test]
    fn format_app_version_omits_git_sha_in_release() {
        assert_eq!(
            format_app_version("0.1.2", Some("b098f82"), false),
            "v0.1.2"
        );
    }

    #[test]
    fn format_app_version_includes_git_sha_in_debug() {
        assert_eq!(
            format_app_version("0.1.2", Some("b098f82"), true),
            "v0.1.2-dev (b098f82)"
        );
    }

    #[test]
    fn format_app_version_handles_missing_or_blank_sha_in_debug() {
        assert_eq!(format_app_version("0.1.2", None, true), "v0.1.2-dev");
        assert_eq!(format_app_version("0.1.2", Some("  "), true), "v0.1.2-dev");
    }

    #[test]
    fn app_version_label_uses_package_version_0_1_2() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.2");
        assert!(app_version_label().starts_with(&format!("v{}", env!("CARGO_PKG_VERSION"))));
    }
}
