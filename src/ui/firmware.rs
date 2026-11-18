//! Mouse and dual-MCU 8K receiver OTA/DFU firmware update UI.

use std::path::PathBuf;

use eframe::egui::{self, Color32};

use crate::config::Language;
use crate::dfu::manifest::{parse_version_from_filename, FirmwareSource, R6FirmwareManifest};
use crate::dfu::{DfuPhase, DfuProgress};
use crate::protocol::commands::{ConnectionMode, FirmwareVersion};

use super::i18n::Strings;
use super::theme::{self, ACCENT_CRIMSON, ACCENT_CYAN, STATUS_AMBER, STATUS_GREEN};
use super::worker::WorkerCommand;
use super::{UiActions, ViewContext};

/// Firmware image source selection mode in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FirmwareSourceMode {
    /// Fetch `env-models.json` and download `.hex` images over HTTPS.
    #[default]
    Online,
    /// Select local `.hex` firmware file(s) from disk.
    LocalFiles,
}

/// Interactive state for the Firmware OTA/DFU view.
#[derive(Debug, Default)]
pub struct FirmwareViewState {
    /// Selected firmware acquisition mode.
    pub source_mode: FirmwareSourceMode,
    /// Optional local `.hex` path for the mouse MCU.
    pub local_mouse_hex: Option<PathBuf>,
    /// Optional local `.hex` path for 8K receiver AT405 (MCU0).
    pub local_at405_hex: Option<PathBuf>,
    /// Optional local `.hex` path for 8K receiver 820 RF (MCU1).
    pub local_820_hex: Option<PathBuf>,
    /// Whether a DFU flashing job is currently executing in the worker thread.
    pub dfu_running: bool,
    /// Latest DFU progress payload emitted by the worker.
    pub last_progress: Option<DfuProgress>,
}

impl FirmwareViewState {
    /// Resolves the [`FirmwareSource`] for a mouse update if all required paths are present.
    #[must_use]
    pub fn resolve_mouse_source(&self) -> Option<FirmwareSource> {
        match self.source_mode {
            FirmwareSourceMode::Online => Some(FirmwareSource::Online),
            FirmwareSourceMode::LocalFiles => self
                .local_mouse_hex
                .as_ref()
                .map(|p| FirmwareSource::LocalFile(p.clone())),
        }
    }

    /// Resolves the [`FirmwareSource`] for an 8K receiver dual-MCU update if all required paths are present.
    #[must_use]
    pub fn resolve_receiver_source(&self) -> Option<FirmwareSource> {
        match self.source_mode {
            FirmwareSourceMode::Online => Some(FirmwareSource::Online),
            FirmwareSourceMode::LocalFiles => {
                let mcu0 = self.local_at405_hex.as_ref()?.clone();
                let mcu1 = self.local_820_hex.as_ref()?.clone();
                Some(FirmwareSource::LocalDualFiles {
                    mcu0,
                    mcu1: Some(mcu1),
                })
            }
        }
    }
}

/// Renders the Firmware OTA/DFU view.
pub fn show(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut FirmwareViewState,
    actions: &mut UiActions,
) {
    let s = ctx.strings;
    let bundled = R6FirmwareManifest::bundled();

    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, s.fw_source_label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!view.dfu_running, |ui| {
                    if ui.button(s.fw_check_online).clicked() {
                        actions.send(WorkerCommand::CheckOnlineFirmware);
                    }
                });
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let modes = [
                (FirmwareSourceMode::Online, s.fw_source_online),
                (FirmwareSourceMode::LocalFiles, s.fw_source_local),
            ];
            for (mode, label) in modes {
                if theme::pill_button(ui, view.source_mode == mode, label).clicked() {
                    view.source_mode = mode;
                }
            }
        });

        if ctx.online_manifest.is_none() && view.source_mode == FirmwareSourceMode::Online {
            ui.add_space(6.0);
            theme::muted_label(ui, s.fw_checking_hint);
        }

        if ctx.demo_mode {
            ui.add_space(6.0);
            theme::badge(
                ui,
                s.fw_demo_blocked,
                STATUS_AMBER,
                Color32::from_rgb(0x2D, 0x22, 0x10),
            );
        }
    });

    ui.add_space(12.0);
    ui.columns(2, |cols| {
        show_mouse_fw_card(&mut cols[0], ctx, view, &bundled, actions);
        show_receiver_fw_card(&mut cols[1], ctx, view, &bundled, actions);
    });

    if let Some(progress) = &view.last_progress {
        ui.add_space(12.0);
        show_progress_card(ui, s, ctx.language, progress);
    }
}

fn local_hex_version(path: Option<&std::path::Path>) -> Option<FirmwareVersion> {
    path.and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .and_then(parse_version_from_filename)
}

fn target_mouse_ver(
    ctx: &ViewContext<'_>,
    view: &FirmwareViewState,
    bundled: &R6FirmwareManifest,
) -> Option<FirmwareVersion> {
    match view.source_mode {
        FirmwareSourceMode::Online => ctx
            .online_manifest
            .and_then(|m| m.mouse_fw_version)
            .or(bundled.mouse_fw_version),
        FirmwareSourceMode::LocalFiles => local_hex_version(view.local_mouse_hex.as_deref()),
    }
}

fn target_receiver_ver(
    ctx: &ViewContext<'_>,
    view: &FirmwareViewState,
    bundled: &R6FirmwareManifest,
) -> Option<FirmwareVersion> {
    match view.source_mode {
        FirmwareSourceMode::Online => ctx
            .online_manifest
            .and_then(|m| m.receiver_mcu0_fw_version.or(m.receiver_mcu1_fw_version))
            .or(bundled.receiver_mcu0_fw_version),
        FirmwareSourceMode::LocalFiles => local_hex_version(view.local_at405_hex.as_deref())
            .or_else(|| local_hex_version(view.local_820_hex.as_deref())),
    }
}

fn show_fw_version_badge(
    ui: &mut egui::Ui,
    s: &Strings,
    current: Option<FirmwareVersion>,
    target: Option<FirmwareVersion>,
) -> bool {
    let (Some(cur), Some(tgt)) = (current, target) else {
        return false;
    };
    ui.add_space(6.0);
    if !tgt.is_newer_than(&cur) {
        theme::badge(
            ui,
            s.fw_up_to_date,
            STATUS_GREEN,
            Color32::from_rgb(0x11, 0x2B, 0x1D),
        );
        true
    } else {
        theme::badge(
            ui,
            s.update_available,
            ACCENT_CYAN,
            Color32::from_rgb(0x0E, 0x27, 0x33),
        );
        false
    }
}

fn show_hex_picker(ui: &mut egui::Ui, button_label: &str, path: &mut Option<PathBuf>, s: &Strings) {
    ui.horizontal(|ui| {
        if ui.button(button_label).clicked() {
            if let Some(picked) = rfd::FileDialog::new()
                .add_filter("Intel HEX", &["hex"])
                .pick_file()
            {
                *path = Some(picked);
            }
        }
        theme::muted_label(ui, &display_path_name(path.as_deref(), s));
    });
}

fn flash_button_clicked(
    ui: &mut egui::Ui,
    s: &Strings,
    enabled: bool,
    use_reinstall: bool,
    update_label: &str,
) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        if use_reinstall {
            ui.button(s.fw_reinstall).clicked()
        } else {
            theme::primary_button(ui, update_label).clicked()
        }
    })
    .inner
}

fn show_mouse_fw_card(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut FirmwareViewState,
    bundled: &R6FirmwareManifest,
    actions: &mut UiActions,
) {
    let s = ctx.strings;
    let state = ctx.state;
    let target_ver = target_mouse_ver(ctx, view, bundled);

    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.fw_mouse_title);
        ui.add_space(8.0);

        egui::Grid::new("mouse_fw_grid")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label(s.fw_current_version);
                ui.monospace(s.format_fw(state.mouse_fw_version));
                ui.end_row();

                ui.label(s.fw_target_version);
                ui.monospace(s.format_fw(target_ver));
                ui.end_row();
            });

        let is_up_to_date = show_fw_version_badge(ui, s, state.mouse_fw_version, target_ver);

        if view.source_mode == FirmwareSourceMode::LocalFiles {
            ui.add_space(8.0);
            show_hex_picker(ui, s.fw_pick_mouse_hex, &mut view.local_mouse_hex, s);
        }

        if state.connection_mode != ConnectionMode::Wired {
            ui.add_space(8.0);
            theme::muted_label(ui, s.fw_wired_hint);
        }

        ui.add_space(10.0);
        let source = view.resolve_mouse_source();
        let can_flash = !view.dfu_running && !ctx.demo_mode && source.is_some();
        let use_reinstall = view.source_mode == FirmwareSourceMode::Online && is_up_to_date;
        let clicked = flash_button_clicked(ui, s, can_flash, use_reinstall, s.fw_update_mouse);
        if let (true, Some(src)) = (clicked, source) {
            view.dfu_running = true;
            actions.send(WorkerCommand::StartMouseDfu(src));
        }
    });
}

fn show_receiver_fw_card(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut FirmwareViewState,
    bundled: &R6FirmwareManifest,
    actions: &mut UiActions,
) {
    let s = ctx.strings;
    let state = ctx.state;
    let current_ver = state.dongle_fw_version.or(state.dongle_rf_fw_version);
    let target_ver = target_receiver_ver(ctx, view, bundled);
    let target_display = match view.source_mode {
        FirmwareSourceMode::Online => s.format_fw(target_ver),
        FirmwareSourceMode::LocalFiles => {
            let target_mcu0 = local_hex_version(view.local_at405_hex.as_deref());
            let target_mcu1 = local_hex_version(view.local_820_hex.as_deref());
            match (target_mcu0, target_mcu1) {
                (Some(v0), Some(v1)) if v0 != v1 => {
                    format!("{} / {}", v0.format_padded(), v1.format_padded())
                }
                _ => s.format_fw(target_mcu0.or(target_mcu1)),
            }
        }
    };

    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.fw_receiver_title);
        ui.add_space(8.0);

        egui::Grid::new("receiver_fw_grid")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label(s.fw_current_version);
                ui.monospace(s.format_fw(current_ver));
                ui.end_row();

                ui.label(s.fw_target_version);
                ui.monospace(target_display);
                ui.end_row();
            });

        let is_up_to_date = show_fw_version_badge(ui, s, current_ver, target_ver);

        if view.source_mode == FirmwareSourceMode::LocalFiles {
            ui.add_space(8.0);
            theme::muted_label(ui, s.fw_local_receiver_note);
            ui.add_space(4.0);
            show_hex_picker(ui, s.fw_pick_at405_hex, &mut view.local_at405_hex, s);
            show_hex_picker(ui, s.fw_pick_820_hex, &mut view.local_820_hex, s);
        }

        ui.add_space(8.0);
        theme::muted_label(ui, s.fw_receiver_hint);

        ui.add_space(10.0);
        let source = view.resolve_receiver_source();
        let can_flash = !view.dfu_running && !ctx.demo_mode && source.is_some();
        let use_reinstall = view.source_mode == FirmwareSourceMode::Online && is_up_to_date;
        let clicked = flash_button_clicked(ui, s, can_flash, use_reinstall, s.fw_update_receiver);
        if let (true, Some(src)) = (clicked, source) {
            view.dfu_running = true;
            actions.send(WorkerCommand::StartReceiverDfu(src));
        }
    });
}

fn show_progress_card(ui: &mut egui::Ui, s: &Strings, lang: Language, progress: &DfuProgress) {
    let phase_color = match progress.phase {
        DfuPhase::Completed => STATUS_GREEN,
        DfuPhase::Failed => ACCENT_CRIMSON,
        DfuPhase::Erasing | DfuPhase::Programming | DfuPhase::Verifying => ACCENT_CYAN,
        _ => STATUS_AMBER,
    };

    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, s.fw_progress_title);
            ui.label(&progress.mcu_label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::badge(
                    ui,
                    s.dfu_phase_label(progress.phase, lang),
                    phase_color,
                    theme::BG_SURFACE_ELEVATED,
                );
            });
        });

        ui.add_space(8.0);
        let frac = (progress.percent / 100.0).clamp(0.0, 1.0);
        ui.add(
            egui::ProgressBar::new(frac)
                .fill(phase_color)
                .show_percentage(),
        );
        ui.add_space(4.0);
        theme::muted_label(ui, &progress.detail);
    });
}

fn display_path_name(path: Option<&std::path::Path>, s: &Strings) -> String {
    path.and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map_or_else(|| s.fw_no_file_selected.to_owned(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_source_resolution_defaults_to_online_and_requires_local_files() {
        let default_state = FirmwareViewState::default();
        assert_eq!(default_state.source_mode, FirmwareSourceMode::Online);
        assert!(matches!(
            default_state.resolve_mouse_source(),
            Some(FirmwareSource::Online)
        ));
        assert!(matches!(
            default_state.resolve_receiver_source(),
            Some(FirmwareSource::Online)
        ));

        let mut state = FirmwareViewState {
            source_mode: FirmwareSourceMode::LocalFiles,
            ..FirmwareViewState::default()
        };
        assert!(state.resolve_mouse_source().is_none());
        assert!(state.resolve_receiver_source().is_none());

        state.local_mouse_hex = Some(PathBuf::from("mouse.hex"));
        assert!(matches!(
            state.resolve_mouse_source(),
            Some(FirmwareSource::LocalFile(_))
        ));

        state.local_at405_hex = Some(PathBuf::from("at405.hex"));
        assert!(state.resolve_receiver_source().is_none());

        state.local_820_hex = Some(PathBuf::from("820.hex"));
        assert!(matches!(
            state.resolve_receiver_source(),
            Some(FirmwareSource::LocalDualFiles { mcu1: Some(_), .. })
        ));
    }
}
