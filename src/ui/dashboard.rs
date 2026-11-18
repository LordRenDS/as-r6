//! Device overview, quick controls, firmware update banner, and 2.4G pairing modal.

use eframe::egui::{self, Color32, Vec2};

use crate::config::Language;
use crate::dfu::manifest::R6FirmwareManifest;
use crate::protocol::commands::{ConnectionMode, FirmwareVersion, PollingRate, MAX_PROFILES};
use crate::protocol::device::MouseState;

use super::i18n::Strings;
use super::theme::{self, ACCENT_CRIMSON, ACCENT_CYAN, STATUS_AMBER, STATUS_GREEN};
use super::worker::WorkerCommand;
use super::{NavTab, UiActions, ViewContext};

/// Transient UI state for the 2.4G pairing modal on the Dashboard tab.
#[derive(Debug, Default)]
pub struct DashboardViewState {
    /// Whether the 2.4G receiver pairing modal is open.
    pub pairing_modal_open: bool,
    /// Latest pairing status byte reported by the worker (`None` until queried).
    pub pairing_status: Option<u8>,
}

/// Renders the Dashboard tab content.
pub fn show(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut DashboardViewState,
    actions: &mut UiActions,
) {
    let s = ctx.strings;
    if ctx.state.connection_mode == ConnectionMode::Disconnected {
        show_disconnected_banner(ui, s, ctx.demo_mode, actions);
        ui.add_space(10.0);
    } else if ctx.state.connection_mode == ConnectionMode::Wireless8K && ctx.state.mouse_asleep {
        show_sleeping_banner(ui, s);
        ui.add_space(10.0);
    }

    show_device_overview_card(ui, ctx, actions);
    ui.add_space(12.0);
    show_quick_controls_card(ui, s, ctx.state, view, actions);

    if view.pairing_modal_open {
        show_pairing_modal(ui.ctx(), s, ctx.language, view, actions);
    }
}

fn show_disconnected_banner(
    ui: &mut egui::Ui,
    s: &Strings,
    demo_mode: bool,
    actions: &mut UiActions,
) {
    theme::subcard_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::badge(
                ui,
                s.conn_disconnected,
                STATUS_AMBER,
                Color32::from_rgb(0x2D, 0x22, 0x10),
            );
            ui.add(egui::Label::new(s.disconnected_banner).wrap());
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, s.reconnect).clicked() {
                actions.send(WorkerCommand::Reconnect);
            }
            if !demo_mode && ui.button(s.demo_mode).clicked() {
                actions.send(WorkerCommand::EnableDemoMode(true));
            }
        });
    });
}

fn show_sleeping_banner(ui: &mut egui::Ui, s: &Strings) {
    theme::subcard_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::badge(
                ui,
                s.mouse_asleep_short,
                STATUS_AMBER,
                Color32::from_rgb(0x2D, 0x22, 0x10),
            );
            ui.add(egui::Label::new(s.mouse_sleeping_banner).wrap());
        });
    });
}

fn unified_dongle_fw(state: &MouseState) -> Option<FirmwareVersion> {
    state.dongle_fw_version.or(state.dongle_rf_fw_version)
}

fn show_device_overview_card(ui: &mut egui::Ui, ctx: &ViewContext<'_>, actions: &mut UiActions) {
    let s = ctx.strings;
    let state = ctx.state;
    let mouse_awake = state.is_mouse_reachable();
    let update_available = has_newer_firmware(state, ctx.online_manifest);

    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, s.device_overview);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (fg, bg) = connection_badge_colors(state.connection_mode);
                theme::badge(ui, s.connection_label(state.connection_mode), fg, bg);
                if update_available && theme::pill_button(ui, true, s.update_available).clicked() {
                    actions.next_tab = Some(NavTab::Firmware);
                }
            });
        });
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            cols[0].vertical_centered(|ui| {
                ui.add_space(4.0);
                let img_src = match state.connection_mode {
                    ConnectionMode::Wireless8K => {
                        egui::include_image!("../../assets/icons/Device_4K.png")
                    }
                    _ => egui::include_image!("../../assets/icons/Device.png"),
                };
                ui.add(
                    egui::Image::new(img_src)
                        .max_size(Vec2::new(220.0, 150.0))
                        .corner_radius(8),
                );
            });

            cols[1].vertical(|ui| {
                theme::muted_label(ui, s.battery_level);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let pct = state.battery.map(|b| b.percent);
                    let charging = state.battery.is_some_and(|b| b.is_charging);
                    theme::battery_bar(ui, pct, charging, mouse_awake);
                    if ui.button(s.refresh).clicked() {
                        actions.send(WorkerCommand::RefreshTelemetry);
                    }
                });
                if state.battery.is_some_and(|b| b.is_charging) && mouse_awake {
                    theme::muted_label(ui, s.charging);
                }

                ui.add_space(12.0);
                theme::muted_label(ui, s.firmware_versions);
                ui.add_space(4.0);

                egui::Grid::new("dash_fw_grid")
                    .num_columns(2)
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(s.mouse_fw);
                        ui.monospace(s.format_fw(state.mouse_fw_version));
                        ui.end_row();

                        ui.label(s.dongle_fw);
                        ui.monospace(s.format_fw(unified_dongle_fw(state)));
                        ui.end_row();
                    });
            });
        });
    });
}

fn show_quick_controls_card(
    ui: &mut egui::Ui,
    s: &Strings,
    state: &MouseState,
    view: &mut DashboardViewState,
    actions: &mut UiActions,
) {
    let controls_enabled = state.is_mouse_reachable();

    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, s.quick_controls);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(s.pair_button).clicked() {
                    view.pairing_modal_open = true;
                }
            });
        });
        ui.add_space(10.0);

        ui.add_enabled_ui(controls_enabled, |ui| {
            theme::muted_label(ui, s.active_profile);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for p in 0..MAX_PROFILES {
                    let selected = state.active_profile == p;
                    if theme::pill_button(ui, selected, &s.profile_label(p)).clicked() && !selected
                    {
                        actions.send(WorkerCommand::SetProfile(p));
                    }
                }
            });

            ui.add_space(10.0);
            theme::muted_label(ui, s.active_dpi_stage);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (idx, stage) in state.dpi_stages.iter().enumerate() {
                    let selected = usize::from(state.active_dpi_stage) == idx;
                    let text = format!("#{}  {} DPI", idx + 1, stage.x);
                    if theme::pill_button(ui, selected, &text).clicked() && !selected {
                        actions.send(WorkerCommand::SetActiveDpiStage(idx as u8));
                    }
                }
            });

            ui.add_space(10.0);
            theme::muted_label(ui, s.polling_rate);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for rate in PollingRate::ALL {
                    let selected = state.polling_rate == rate;
                    let wireless_only =
                        state.connection_mode == ConnectionMode::Wired && rate.hz() > 1000;
                    let button_resp = ui.add_enabled_ui(!wireless_only, |ui| {
                        theme::pill_button(ui, selected, &rate.to_string())
                    });
                    if wireless_only {
                        button_resp
                            .inner
                            .on_disabled_hover_text(s.polling_wireless_only);
                    } else if button_resp.inner.clicked() && !selected {
                        actions.send(WorkerCommand::SetPollingRate(rate));
                    }
                }
            });
        });
    });
}

fn show_pairing_modal(
    ctx: &egui::Context,
    s: &Strings,
    lang: Language,
    view: &mut DashboardViewState,
    actions: &mut UiActions,
) {
    let modal = egui::Modal::new(egui::Id::unique("r6_pairing_modal")).show(ctx, |ui| {
        ui.set_max_width(440.0);
        theme::section_title(ui, s.pair_modal_title);
        ui.add_space(8.0);

        ui.vertical_centered(|ui| {
            ui.add(
                egui::Image::new(egui::include_image!("../../assets/icons/PairMouse.png"))
                    .max_size(Vec2::new(320.0, 140.0))
                    .corner_radius(6),
            );
        });
        ui.add_space(8.0);

        ui.label(s.pair_step_1);
        ui.label(s.pair_step_2);
        ui.label(s.pair_step_3);

        if let Some(status) = view.pairing_status {
            ui.add_space(8.0);
            let status_text = format_pairing_status(status, lang);
            let color = if status == 2 {
                STATUS_GREEN
            } else if status == 1 {
                ACCENT_CYAN
            } else {
                STATUS_AMBER
            };
            theme::badge(ui, &status_text, color, theme::BG_SURFACE_ELEVATED);
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, s.start_pairing).clicked() {
                actions.send(WorkerCommand::StartPairing);
            }
            if ui.button(s.check_pairing).clicked() {
                actions.send(WorkerCommand::CheckPairingStatus);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(s.close).clicked() {
                    view.pairing_modal_open = false;
                }
            });
        });
    });

    if modal.should_close() {
        view.pairing_modal_open = false;
    }
}

fn format_pairing_status(status: u8, lang: Language) -> String {
    match (status, lang) {
        (0, Language::Ru) => "Статус: Ожидание (0)".to_owned(),
        (0, Language::En) => "Status: Idle (0)".to_owned(),
        (1, Language::Ru) => "Статус: Поиск мыши... (1)".to_owned(),
        (1, Language::En) => "Status: Pairing active... (1)".to_owned(),
        (2, Language::Ru) => "Статус: Сопряжение успешно (2)".to_owned(),
        (2, Language::En) => "Status: Paired successfully (2)".to_owned(),
        (other, Language::Ru) => format!("Статус: Код {other}"),
        (other, Language::En) => format!("Status: Code {other}"),
    }
}

fn connection_badge_colors(mode: ConnectionMode) -> (Color32, Color32) {
    match mode {
        ConnectionMode::Wired => (STATUS_GREEN, Color32::from_rgb(0x11, 0x2B, 0x1D)),
        ConnectionMode::Wireless8K => (ACCENT_CYAN, Color32::from_rgb(0x0E, 0x27, 0x33)),
        ConnectionMode::Mock => (STATUS_AMBER, Color32::from_rgb(0x2D, 0x22, 0x10)),
        ConnectionMode::Disconnected => (ACCENT_CRIMSON, Color32::from_rgb(0x2F, 0x13, 0x18)),
    }
}

/// Checks whether an online manifest carries a strictly newer firmware version
/// than what is currently installed on the mouse or 8K receiver.
#[must_use]
pub fn has_newer_firmware(state: &MouseState, manifest: Option<&R6FirmwareManifest>) -> bool {
    let Some(m) = manifest else {
        return false;
    };
    let mouse_newer = match (state.mouse_fw_version, m.mouse_fw_version) {
        (Some(cur), Some(latest)) => latest.is_newer_than(&cur),
        _ => false,
    };
    let dongle_newer = match (
        unified_dongle_fw(state),
        m.receiver_mcu0_fw_version.or(m.receiver_mcu1_fw_version),
    ) {
        (Some(cur), Some(latest)) => latest.is_newer_than(&cur),
        _ => false,
    };
    mouse_newer || dongle_newer
}
