//! Desktop GUI entry point for the AttackShark R6 utility (`as-r6`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use as_r6::autostart;
use as_r6::config::{load_default, save_default, CliArgs};
use as_r6::protocol::device::MouseState;
use as_r6::tray::TrayController;
use as_r6::ui::{build_tray_snapshot, AsR6App};
use eframe::egui;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icons/Device.png");

fn main() -> eframe::Result {
    let _ = tracing_subscriber::fmt().try_init();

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

    let start_hidden = cli.minimized || settings.start_minimized;
    let initial_snapshot = build_tray_snapshot(&settings, &MouseState::default());
    let tray = match TrayController::new(&initial_snapshot) {
        Ok(controller) => Some(controller),
        Err(err) => {
            tracing::warn!("system tray initialization failed: {err}");
            None
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("AttackShark R6")
        .with_app_id("as-r6")
        .with_inner_size([980.0, 680.0])
        .with_min_inner_size([820.0, 560.0])
        .with_visible(!start_hidden);

    if let Ok(icon) = eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "AttackShark R6",
        native_options,
        Box::new(move |cc| Ok(Box::new(AsR6App::new(cc, settings, tray, start_hidden)))),
    )
}
