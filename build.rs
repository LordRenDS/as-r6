//! Build script injecting the dev git commit SHA and Windows `.exe` version/icon resources.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=AS_R6_GIT_SHA");

    watch_git_head();
    emit_git_sha();
    compile_windows_resources();
}

fn watch_git_head() {
    let head_path = Path::new(".git/HEAD");
    if !head_path.exists() {
        return;
    }
    println!("cargo:rerun-if-changed=.git/HEAD");

    if let Ok(head) = std::fs::read_to_string(head_path)
        && let Some(reference) = head.trim().strip_prefix("ref: ")
    {
        let ref_path = Path::new(".git").join(reference);
        if ref_path.exists() {
            println!("cargo:rerun-if-changed={}", ref_path.display());
        }
    }
}

fn emit_git_sha() {
    if std::env::var_os("AS_R6_GIT_SHA").is_some() {
        return;
    }

    let Ok(output) = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
    else {
        return;
    };

    if !output.status.success() {
        return;
    }

    if let Ok(sha) = String::from_utf8(output.stdout) {
        let trimmed = sha.trim();
        if !trimmed.is_empty() {
            println!("cargo:rustc-env=AS_R6_GIT_SHA={trimmed}");
        }
    }
}

#[cfg(windows)]
fn compile_windows_resources() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "AttackShark R6");
    res.set("LegalCopyright", "MIT");

    let icon_path = Path::new("assets/icons/LogoMain.ico");
    if icon_path.exists() {
        println!("cargo:rerun-if-changed=assets/icons/LogoMain.ico");
        res.set_icon("assets/icons/LogoMain.ico");
    }

    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
}

#[cfg(not(windows))]
fn compile_windows_resources() {}
