//! Desktop GUI entry point for the AttackShark R6 utility (`as-r6`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use as_r6::autostart;
use as_r6::config::{default_config_dir, load_default, save_default, CliArgs};
use as_r6::protocol::device::MouseState;
use as_r6::tray::TrayController;
use as_r6::ui::{build_tray_snapshot, AsR6App};
use eframe::egui;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icons/Device.png");
const RUNTIME_LOG_FILE: &str = "runtime.log";
const MAX_LOG_BYTES: u64 = 256 * 1024;
const MAX_RECOVERIES_PER_WINDOW: usize = 5;
const RECOVERY_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct RecoveryLimiter {
    recent_failures: VecDeque<Instant>,
}

impl RecoveryLimiter {
    fn new() -> Self {
        Self::default()
    }

    fn record_and_allow(&mut self, now: Instant) -> bool {
        while let Some(&oldest) = self.recent_failures.front() {
            if now.duration_since(oldest) >= RECOVERY_WINDOW {
                self.recent_failures.pop_front();
            } else {
                break;
            }
        }
        if self.recent_failures.len() >= MAX_RECOVERIES_PER_WINDOW {
            return false;
        }
        self.recent_failures.push_back(now);
        true
    }
}

fn append_runtime_log(message: &str) {
    let dir = default_config_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(RUNTIME_LOG_FILE);
    let too_large = std::fs::metadata(&path)
        .map(|meta| meta.len() > MAX_LOG_BYTES)
        .unwrap_or(false);

    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if too_large {
        opts.truncate(true);
    } else {
        opts.append(true);
    }

    let Ok(mut file) = opts.open(&path) else {
        return;
    };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(file, "[{ts}] {message}");
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_owned());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "<non-string panic payload>".to_owned()
        };
        append_runtime_log(&format!("PANIC at {loc}: {msg}"));
        prev(info);
    }));
}

fn build_native_options(
    start_hidden: bool,
    app_icon: Option<Arc<egui::IconData>>,
) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("AttackShark R6")
        .with_app_id("as-r6")
        .with_inner_size([980.0, 680.0])
        .with_min_inner_size([820.0, 560.0])
        .with_visible(!start_hidden);

    if let Some(icon) = app_icon {
        viewport = viewport.with_icon(icon);
    }

    eframe::NativeOptions {
        viewport,
        run_and_return: true,
        ..Default::default()
    }
}

fn main() -> eframe::Result {
    let _ = tracing_subscriber::fmt().try_init();
    install_panic_hook();

    let cli = CliArgs::from_env();
    let mut settings = load_default().unwrap_or_else(|err| {
        tracing::warn!("failed to load settings.json, using defaults: {err}");
        Default::default()
    });

    if let Ok(os_autostart) = autostart::is_autostart_enabled() {
        if os_autostart != settings.autostart {
            settings.autostart = os_autostart;
            let _ = save_default(&settings);
        }
    }

    let app_icon = eframe::icon_data::from_png_bytes(APP_ICON_PNG)
        .ok()
        .map(Arc::new);
    let mut start_hidden = cli.minimized || settings.start_minimized;
    let user_requested_exit = Arc::new(AtomicBool::new(false));
    let mut recovery_limiter = RecoveryLimiter::new();

    loop {
        settings = load_default().unwrap_or(settings);
        let initial_snapshot = build_tray_snapshot(&settings, &MouseState::default());
        let tray = match TrayController::new(&initial_snapshot) {
            Ok(controller) => Some(controller),
            Err(err) => {
                tracing::warn!("system tray initialization failed: {err}");
                append_runtime_log(&format!("system tray initialization failed: {err}"));
                None
            }
        };

        let native_options = build_native_options(start_hidden, app_icon.clone());
        let run_settings = settings.clone();
        let exit_flag = Arc::clone(&user_requested_exit);

        let res = eframe::run_native(
            "AttackShark R6",
            native_options,
            Box::new(move |cc| {
                Ok(Box::new(AsR6App::new_with_exit_flag(
                    cc,
                    run_settings,
                    tray,
                    start_hidden,
                    exit_flag,
                )))
            }),
        );

        match res {
            Ok(()) => {
                if !user_requested_exit.load(Ordering::SeqCst) {
                    append_runtime_log("eframe event loop returned Ok without explicit exit");
                }
                return Ok(());
            }
            Err(err) => {
                append_runtime_log(&format!("eframe event loop error: {err}"));
                if user_requested_exit.load(Ordering::SeqCst)
                    || !recovery_limiter.record_and_allow(Instant::now())
                {
                    return Err(err);
                }
                std::thread::sleep(Duration::from_secs(1));
                start_hidden = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn recovery_limiter_allows_five_in_window_denies_sixth_and_resets_after_window() {
        let mut limiter = RecoveryLimiter::new();
        let t0 = Instant::now();

        for i in 0..5 {
            assert!(
                limiter.record_and_allow(t0 + Duration::from_secs(i)),
                "attempt {} should be allowed",
                i + 1
            );
        }

        assert!(
            !limiter.record_and_allow(t0 + Duration::from_secs(10)),
            "6th failure within 60s window should be denied"
        );

        assert!(
            limiter.record_and_allow(t0 + Duration::from_secs(61)),
            "failure after 60s window expires should be allowed"
        );
    }
}
