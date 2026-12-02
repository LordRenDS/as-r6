//! Minimalist dark desktop UI built with `eframe` / `egui` for the AttackShark R6.

pub mod buttons;
pub mod dashboard;
pub mod firmware;
pub mod i18n;
pub mod macros;
pub mod performance;
pub mod system;
pub mod theme;
pub mod worker;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, Color32, Margin, Stroke};

use crate::autostart;
use crate::config::{save_default, AppSettings, Language};
use crate::dfu::manifest::R6FirmwareManifest;
use crate::dfu::{DfuPhase, DfuProgress};
use crate::protocol::commands::{ConnectionMode, MAX_PROFILES};
use crate::protocol::device::MouseState;
use crate::tray::{TrayAction, TrayController, TrayStateSnapshot};

use self::buttons::ButtonsViewState;
use self::dashboard::DashboardViewState;
use self::firmware::FirmwareViewState;
use self::i18n::Strings;
use self::macros::MacrosViewState;
use self::performance::PerformanceViewState;
use self::system::SystemViewState;
use self::theme::{
    ACCENT_CRIMSON, ACCENT_CYAN, BG_CANVAS, BG_SURFACE, BG_SURFACE_ELEVATED, BORDER_SUBTLE,
    STATUS_AMBER, STATUS_GREEN, TEXT_MUTED, TEXT_PRIMARY,
};
use self::worker::{spawn_device_worker, WorkerCommand, WorkerEvent, WorkerHandle};

/// Primary navigation sections in the AttackShark R6 desktop utility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavTab {
    /// Device overview, battery, firmware versions, quick controls, and 2.4G pairing.
    #[default]
    Dashboard,
    /// DPI stages, RGB stage colors, polling rate, LOD, debounce, sleep, and sensor flags.
    Performance,
    /// Physical mouse button remapping.
    Buttons,
    /// Onboard macro timeline editor and flash synchronization.
    Macros,
    /// Mouse and dual-MCU 8K receiver OTA/DFU firmware updater.
    Firmware,
    /// Tray/autostart preferences, language, JSON backup, and device resets.
    System,
}

/// Shared read-only view context passed to every navigation tab.
pub struct ViewContext<'a> {
    /// Active localized UI strings.
    pub strings: &'a Strings,
    /// Active UI language.
    pub language: Language,
    /// Latest device state snapshot.
    pub state: &'a MouseState,
    /// Cached online firmware manifest, if fetched.
    pub online_manifest: Option<&'a R6FirmwareManifest>,
    /// Whether offline Demo Mode is active.
    pub demo_mode: bool,
}

/// Outbound actions queued by a tab during rendering and dispatched by [`AsR6App`].
#[derive(Debug, Default)]
pub struct UiActions {
    /// Commands to send to the background device worker.
    pub commands: Vec<WorkerCommand>,
    /// Optional navigation tab switch requested by the view.
    pub next_tab: Option<NavTab>,
    /// Whether persistent `settings.json` should be saved.
    pub save_settings: bool,
    /// Optional `(message, is_error)` status banner toast.
    pub toast: Option<(String, bool)>,
}

impl UiActions {
    /// Enqueues a worker command.
    pub fn send(&mut self, cmd: WorkerCommand) {
        self.commands.push(cmd);
    }

    /// Sets an informational toast message.
    pub fn info(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), false));
    }

    /// Sets an error toast message.
    pub fn error(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), true));
    }
}

#[derive(Debug, Clone)]
struct ToastMessage {
    text: String,
    is_error: bool,
}

/// Root `eframe::App` state coordinating the UI, background HID worker, and system tray.
pub struct AsR6App {
    settings: AppSettings,
    state: MouseState,
    active_tab: NavTab,
    demo_mode: bool,
    tray: Option<TrayController>,
    worker: WorkerHandle,
    online_manifest: Option<R6FirmwareManifest>,
    toast: Option<ToastMessage>,
    window_visible: bool,
    force_hide_frames: u8,
    allow_exit: bool,
    user_requested_exit: Arc<AtomicBool>,
    dashboard: DashboardViewState,
    performance: PerformanceViewState,
    buttons: ButtonsViewState,
    macros: MacrosViewState,
    firmware: FirmwareViewState,
    system: SystemViewState,
}

impl AsR6App {
    /// Initializes the application UI, installs image/font loaders, and starts the device worker.
    #[must_use]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        settings: AppSettings,
        tray: Option<TrayController>,
        start_hidden: bool,
    ) -> Self {
        Self::new_with_exit_flag(
            cc,
            settings,
            tray,
            start_hidden,
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// Initializes the application UI with an external `user_requested_exit` flag used by the
    /// crash-recovery runner to distinguish explicit user exits from unexpected event-loop exits.
    #[must_use]
    pub fn new_with_exit_flag(
        cc: &eframe::CreationContext<'_>,
        settings: AppSettings,
        mut tray: Option<TrayController>,
        start_hidden: bool,
        user_requested_exit: Arc<AtomicBool>,
    ) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        theme::configure_theme(&cc.egui_ctx);

        if let Some(tray_ctrl) = tray.as_mut() {
            let egui_ctx = cc.egui_ctx.clone();
            tray_ctrl.install_event_wakeup(move || {
                egui_ctx.request_repaint();
            });
        }

        let worker = spawn_device_worker(cc.egui_ctx.clone(), &settings);

        Self {
            settings,
            state: MouseState::default(),
            active_tab: NavTab::Dashboard,
            demo_mode: false,
            tray,
            worker,
            online_manifest: None,
            toast: None,
            window_visible: !start_hidden,
            force_hide_frames: if start_hidden { 2 } else { 0 },
            allow_exit: false,
            user_requested_exit,
            dashboard: DashboardViewState::default(),
            performance: PerformanceViewState::default(),
            buttons: ButtonsViewState::default(),
            macros: MacrosViewState::default(),
            firmware: FirmwareViewState::default(),
            system: SystemViewState::default(),
        }
    }

    fn send_cmd(&mut self, cmd: WorkerCommand) {
        if let WorkerCommand::EnableDemoMode(enabled) = &cmd {
            self.demo_mode = *enabled;
        }
        if let Err(err) = self.worker.cmd_tx.send(cmd) {
            tracing::error!("worker channel closed: {err}");
        }
    }

    fn save_settings(&mut self) {
        if let Err(err) = save_default(&self.settings) {
            self.set_error_toast(err.to_string());
        }
    }

    fn set_error_toast(&mut self, msg: String) {
        self.toast = Some(ToastMessage {
            text: msg,
            is_error: true,
        });
    }

    fn set_info_toast(&mut self, msg: String) {
        self.toast = Some(ToastMessage {
            text: msg,
            is_error: false,
        });
    }

    fn show_window(&mut self, ctx: &egui::Context, tab: Option<NavTab>) {
        if let Some(target_tab) = tab {
            self.active_tab = target_tab;
        }
        self.force_hide_frames = 0;
        self.window_visible = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn tray_snapshot(&self) -> TrayStateSnapshot {
        build_tray_snapshot(&self.settings, &self.state)
    }

    fn sync_tray(&mut self) {
        let snapshot = self.tray_snapshot();
        if let Some(tray) = self.tray.as_mut() {
            if let Err(err) = tray.update(&snapshot) {
                tracing::warn!("tray update failed: {err}");
            }
        }
    }

    fn drain_worker_events(&mut self) {
        while let Ok(event) = self.worker.event_rx.try_recv() {
            match event {
                WorkerEvent::StateUpdated(new_state) => {
                    self.demo_mode = new_state.connection_mode == ConnectionMode::Mock;
                    self.state = *new_state;
                }
                WorkerEvent::BatteryUpdated(bat) => {
                    self.state.battery = bat;
                }
                WorkerEvent::MacrosScanned(slots) => {
                    self.macros.device_slots = slots;
                }
                WorkerEvent::MacroLoaded { macro_id, events } => {
                    self.macros
                        .apply_loaded_macro(macro_id, events, &self.settings.macros);
                }
                WorkerEvent::PairingStatus(status) => {
                    self.dashboard.pairing_status = Some(status);
                }
                WorkerEvent::OnlineManifestLoaded(manifest) => {
                    self.online_manifest = Some(*manifest);
                }
                WorkerEvent::DfuProgress(progress) => {
                    if progress.phase == DfuPhase::Completed || progress.phase == DfuPhase::Failed {
                        self.firmware.dfu_running = false;
                    }
                    self.firmware.last_progress = Some(progress);
                }
                WorkerEvent::DfuCompleted(target) => {
                    self.firmware.dfu_running = false;
                    self.set_info_toast(format!("{target} firmware updated successfully"));
                }
                WorkerEvent::DfuFailed { target, error } => {
                    self.firmware.dfu_running = false;
                    self.firmware.last_progress = Some(DfuProgress {
                        mcu_label: target.to_string(),
                        phase: DfuPhase::Failed,
                        percent: 0.0,
                        detail: error.clone(),
                    });
                    self.set_error_toast(format!("{target} DFU failed: {error}"));
                }
                WorkerEvent::StatusInfo(info) => self.set_info_toast(info),
                WorkerEvent::Error(err) => self.set_error_toast(err),
            }
        }
    }

    fn process_tray_actions(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        if let Some(tray) = self.tray.as_ref() {
            while let Some(action) = tray.poll_action() {
                actions.push(action);
            }
        }

        for action in actions {
            match action {
                TrayAction::OpenWindow => self.show_window(ctx, None),
                TrayAction::OpenFirmwareUpdate => {
                    self.show_window(ctx, Some(NavTab::Firmware));
                }
                TrayAction::RefreshBattery => self.send_cmd(WorkerCommand::RefreshTelemetry),
                TrayAction::SelectProfile(profile) => {
                    self.send_cmd(WorkerCommand::SetProfile(profile));
                }
                TrayAction::ToggleMinimizeToTray => {
                    self.settings.minimize_to_tray = !self.settings.minimize_to_tray;
                    self.save_settings();
                }
                TrayAction::ToggleAutostart => {
                    let target = !self.settings.autostart;
                    match autostart::set_autostart_enabled(target) {
                        Ok(()) => {
                            self.settings.autostart = target;
                            self.save_settings();
                        }
                        Err(err) => {
                            self.set_error_toast(err.to_string());
                            self.show_window(ctx, Some(NavTab::System));
                        }
                    }
                }
                TrayAction::Exit => {
                    self.allow_exit = true;
                    self.user_requested_exit.store(true, Ordering::SeqCst);
                    self.worker.shutdown();
                    self.tray = None;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.settings.minimize_to_tray && !self.allow_exit {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.window_visible = false;
            } else {
                self.allow_exit = true;
                self.user_requested_exit.store(true, Ordering::SeqCst);
                self.worker.shutdown();
                self.tray = None;
            }
        }
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui, s: &Strings) {
        let frame = egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(16, 10));

        egui::Panel::top("as_r6_top_bar")
            .frame(frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(s.app_title)
                            .size(16.0)
                            .strong()
                            .color(ACCENT_CRIMSON),
                    );
                    ui.add_space(8.0);

                    let conn_color = match self.state.connection_mode {
                        ConnectionMode::Wired => STATUS_GREEN,
                        ConnectionMode::Wireless8K => ACCENT_CYAN,
                        ConnectionMode::Mock => STATUS_AMBER,
                        ConnectionMode::Disconnected => ACCENT_CRIMSON,
                    };
                    theme::badge(
                        ui,
                        s.connection_label(self.state.connection_mode),
                        conn_color,
                        BG_SURFACE_ELEVATED,
                    );

                    if self.state.is_mouse_reachable() {
                        if let Some(bat) = self.state.battery {
                            theme::battery_badge(ui, bat.percent.min(100), bat.is_charging);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let next_lang = match self.settings.language {
                            Language::Ru => Language::En,
                            Language::En => Language::Ru,
                        };
                        let lang_label = match self.settings.language {
                            Language::Ru => "RU",
                            Language::En => "EN",
                        };
                        if ui.button(lang_label).clicked() {
                            self.settings.language = next_lang;
                            self.save_settings();
                        }

                        if self.state.is_mouse_reachable() {
                            for p in (0..MAX_PROFILES).rev() {
                                let selected = self.state.active_profile == p;
                                if theme::pill_button(ui, selected, &format!("P{}", p + 1))
                                    .clicked()
                                    && !selected
                                {
                                    self.send_cmd(WorkerCommand::SetProfile(p));
                                }
                            }
                        }
                    });
                });
            });
    }

    fn draw_sidebar(&mut self, ui: &mut egui::Ui, s: &Strings) {
        let frame = egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(10, 14));

        egui::Panel::left("as_r6_sidebar")
            .frame(frame)
            .resizable(false)
            .exact_size(176.0)
            .show_separator_line(false)
            .show(ui, |ui| {
                let nav_items = [
                    (NavTab::Dashboard, s.tab_dashboard),
                    (NavTab::Performance, s.tab_performance),
                    (NavTab::Buttons, s.tab_buttons),
                    (NavTab::Macros, s.tab_macros),
                    (NavTab::Firmware, s.tab_firmware),
                    (NavTab::System, s.tab_system),
                ];

                for (tab, label) in nav_items {
                    let selected = self.active_tab == tab;
                    let fill = if selected {
                        ACCENT_CRIMSON
                    } else {
                        Color32::TRANSPARENT
                    };
                    let fg = if selected {
                        Color32::WHITE
                    } else {
                        TEXT_PRIMARY
                    };
                    let stroke = if selected {
                        Stroke::new(1.0, theme::ACCENT_CRIMSON_HOVER)
                    } else {
                        Stroke::NONE
                    };

                    let btn = egui::Button::new(egui::RichText::new(label).size(13.5).color(fg))
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(egui::CornerRadius::same(6));

                    if ui.add_sized([ui.available_width(), 34.0], btn).clicked() {
                        self.active_tab = tab;
                    }
                    ui.add_space(4.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                });
            });
    }

    fn draw_bottom_status(&mut self, ui: &mut egui::Ui, s: &Strings) {
        let frame = egui::Frame::new()
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(14, 6));

        egui::Panel::bottom("as_r6_status_bar")
            .frame(frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(toast) = self.toast.clone() {
                        let color = if toast.is_error {
                            ACCENT_CRIMSON
                        } else {
                            STATUS_GREEN
                        };
                        ui.label(egui::RichText::new(&toast.text).size(12.0).color(color));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(s.dismiss).clicked() {
                                self.toast = None;
                            }
                        });
                    } else {
                        theme::muted_label(ui, s.status_ready);
                    }
                });
            });
    }

    fn draw_active_tab(&mut self, ui: &mut egui::Ui, s: &Strings) {
        let ctx = ViewContext {
            strings: s,
            language: self.settings.language,
            state: &self.state,
            online_manifest: self.online_manifest.as_ref(),
            demo_mode: self.demo_mode,
        };
        let mut actions = UiActions::default();

        match self.active_tab {
            NavTab::Dashboard => {
                dashboard::show(ui, &ctx, &mut self.dashboard, &mut actions);
            }
            NavTab::Performance => {
                performance::show(ui, &ctx, &mut self.performance, &mut actions);
            }
            NavTab::Buttons => {
                buttons::show(
                    ui,
                    &ctx,
                    &mut self.buttons,
                    &self.settings.macros,
                    &mut actions,
                );
            }
            NavTab::Macros => {
                macros::show(ui, &ctx, &mut self.macros, &mut self.settings, &mut actions);
            }
            NavTab::Firmware => {
                firmware::show(ui, &ctx, &mut self.firmware, &mut actions);
            }
            NavTab::System => {
                system::show(ui, &ctx, &mut self.system, &mut self.settings, &mut actions);
            }
        }

        if let Some(tab) = actions.next_tab {
            self.active_tab = tab;
        }
        if actions.save_settings {
            self.save_settings();
        }
        if let Some((msg, is_error)) = actions.toast {
            if is_error {
                self.set_error_toast(msg);
            } else {
                self.set_info_toast(msg);
            }
        }
        for cmd in actions.commands {
            self.send_cmd(cmd);
        }
    }
}

impl eframe::App for AsR6App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.force_hide_frames > 0 {
            self.force_hide_frames -= 1;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            if self.force_hide_frames > 0 {
                ctx.request_repaint();
            }
        }

        self.drain_worker_events();
        self.process_tray_actions(ctx);
        self.sync_tray();
        self.handle_close_request(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let s = Strings::for_lang(self.settings.language);
        self.draw_top_bar(ui, s);
        self.draw_sidebar(ui, s);
        self.draw_bottom_status(ui, s);

        let central_frame = egui::Frame::new()
            .fill(BG_CANVAS)
            .inner_margin(Margin::same(16));
        egui::CentralPanel::default()
            .frame(central_frame)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.draw_active_tab(ui, s);
                    });
            });
    }

    fn on_exit(&mut self) {
        self.worker.shutdown();
        self.tray = None;
    }
}

/// Builds a [`TrayStateSnapshot`] reflecting the latest `settings` and device `state`.
#[must_use]
pub fn build_tray_snapshot(settings: &AppSettings, state: &MouseState) -> TrayStateSnapshot {
    let reachable = state.is_mouse_reachable();
    let active_dpi = if reachable {
        state
            .dpi_stages
            .get(usize::from(state.active_dpi_stage))
            .map(|stage| stage.x)
    } else {
        None
    };
    let polling_rate_hz = if reachable {
        Some(state.polling_rate.hz())
    } else {
        None
    };
    let battery = if reachable { state.battery } else { None };

    TrayStateSnapshot {
        language: settings.language,
        connection_mode: state.connection_mode,
        battery,
        active_dpi,
        polling_rate_hz,
        active_profile: state.active_profile,
        minimize_to_tray: settings.minimize_to_tray,
        autostart: settings.autostart,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::commands::BatteryStatus;

    #[test]
    fn build_tray_snapshot_omits_dpi_and_hz_when_disconnected() {
        let settings = AppSettings::default();
        let disconnected = MouseState::default();
        let snap = build_tray_snapshot(&settings, &disconnected);
        assert_eq!(snap.connection_mode, ConnectionMode::Disconnected);
        assert!(snap.active_dpi.is_none());
        assert!(snap.polling_rate_hz.is_none());

        let connected = MouseState {
            connection_mode: ConnectionMode::Wireless8K,
            battery: Some(BatteryStatus {
                is_charging: false,
                percent: 78,
            }),
            ..MouseState::default()
        };
        let snap_conn = build_tray_snapshot(&settings, &connected);
        assert_eq!(snap_conn.active_dpi, Some(800));
        assert_eq!(snap_conn.polling_rate_hz, Some(1000));

        let sleeping = MouseState {
            connection_mode: ConnectionMode::Wireless8K,
            mouse_asleep: true,
            battery: Some(BatteryStatus {
                is_charging: false,
                percent: 78,
            }),
            ..MouseState::default()
        };
        let snap_sleep = build_tray_snapshot(&settings, &sleeping);
        assert_eq!(snap_sleep.connection_mode, ConnectionMode::Wireless8K);
        assert!(snap_sleep.battery.is_none());
        assert!(snap_sleep.active_dpi.is_none());
        assert!(snap_sleep.polling_rate_hz.is_none());
    }
}
