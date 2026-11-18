//! Mouse and dual-MCU 8K receiver OTA/DFU firmware update UI.

use std::path::PathBuf;

use eframe::egui::{self, Color32};

use crate::config::Language;
use crate::dfu::manifest::{parse_version_from_filename, FirmwareSource, R6FirmwareManifest};
use crate::dfu::{DfuPhase, DfuProgress};
use crate::protocol::commands::ConnectionMode;

use super::i18n::Strings;
use super::theme::{self, ACCENT_CRIMSON, ACCENT_CYAN, STATUS_AMBER, STATUS_GREEN};
use super::worker::WorkerCommand;
use super::{UiActions, ViewContext};

/// Firmware image source selection mode in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FirmwareSourceMode {
    /// Fetch `env-models.json` and download `.hex` images over HTTPS.
    Online,
    /// Use verified `.hex` firmware bundled inside the executable.
    #[default]
    BundledOffline,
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
            FirmwareSourceMode::BundledOffline => Some(FirmwareSource::BundledOffline),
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
            FirmwareSourceMode::BundledOffline => Some(FirmwareSource::BundledOffline),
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
        ui.horizontal_wrapped(|ui| {
            theme::muted_label(ui, s.fw_source_label);
            let modes = [
                (FirmwareSourceMode::Online, s.fw_source_online),
                (FirmwareSourceMode::BundledOffline, s.fw_source_bundled),
                (FirmwareSourceMode::LocalFiles, s.fw_source_local),
            ];
            for (mode, label) in modes {
                if theme::pill_button(ui, view.source_mode == mode, label).clicked() {
                    view.source_mode = mode;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!view.dfu_running, |ui| {
                    if ui.button(s.fw_check_online).clicked() {
                        actions.send(WorkerCommand::CheckOnlineFirmware);
                    }
                });
            });
        });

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

fn show_mouse_fw_card(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut FirmwareViewState,
    bundled: &R6FirmwareManifest,
    actions: &mut UiActions,
) {
    let s = ctx.strings;
    let state = ctx.state;
    let target_ver = match view.source_mode {
        FirmwareSourceMode::Online => ctx.online_manifest.and_then(|m| m.mouse_fw_version),
        FirmwareSourceMode::BundledOffline => bundled.mouse_fw_version,
        FirmwareSourceMode::LocalFiles => view
            .local_mouse_hex
            .as_deref()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()))
            .and_then(parse_version_from_filename),
    };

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

        if view.source_mode == FirmwareSourceMode::LocalFiles {
            ui.add_space(8.0);
            if ui.button(s.fw_pick_mouse_hex).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Intel HEX", &["hex"])
                    .pick_file()
                {
                    view.local_mouse_hex = Some(path);
                }
            }
            theme::muted_label(ui, &display_path_name(view.local_mouse_hex.as_deref(), s));
        }

        ui.add_space(8.0);
        if state.connection_mode != ConnectionMode::Wired {
            theme::muted_label(ui, s.fw_wired_hint);
        }

        ui.add_space(10.0);
        let source = view.resolve_mouse_source();
        let can_flash = !view.dfu_running && !ctx.demo_mode && source.is_some();
        ui.add_enabled_ui(can_flash, |ui| {
            if theme::primary_button(ui, s.fw_update_mouse).clicked() {
                if let Some(src) = source {
                    view.dfu_running = true;
                    actions.send(WorkerCommand::StartMouseDfu(src));
                }
            }
        });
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
    let (target_mcu0, target_mcu1) = match view.source_mode {
        FirmwareSourceMode::Online => (
            ctx.online_manifest.and_then(|m| m.receiver_mcu0_fw_version),
            ctx.online_manifest.and_then(|m| m.receiver_mcu1_fw_version),
        ),
        FirmwareSourceMode::BundledOffline => (
            bundled.receiver_mcu0_fw_version,
            bundled.receiver_mcu1_fw_version,
        ),
        FirmwareSourceMode::LocalFiles => (
            view.local_at405_hex
                .as_deref()
                .and_then(|p| p.file_name().and_then(|n| n.to_str()))
                .and_then(parse_version_from_filename),
            view.local_820_hex
                .as_deref()
                .and_then(|p| p.file_name().and_then(|n| n.to_str()))
                .and_then(parse_version_from_filename),
        ),
    };

    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.fw_receiver_title);
        ui.add_space(8.0);

        egui::Grid::new("receiver_fw_grid")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label(s.dongle_at405_fw);
                ui.monospace(format!(
                    "{} -> {}",
                    s.format_fw(state.dongle_fw_version),
                    s.format_fw(target_mcu0)
                ));
                ui.end_row();

                ui.label(s.dongle_rf_fw);
                ui.monospace(format!(
                    "{} -> {}",
                    s.format_fw(state.dongle_rf_fw_version),
                    s.format_fw(target_mcu1)
                ));
                ui.end_row();
            });

        if view.source_mode == FirmwareSourceMode::LocalFiles {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(s.fw_pick_at405_hex).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Intel HEX", &["hex"])
                        .pick_file()
                    {
                        view.local_at405_hex = Some(path);
                    }
                }
                theme::muted_label(ui, &display_path_name(view.local_at405_hex.as_deref(), s));
            });
            ui.horizontal(|ui| {
                if ui.button(s.fw_pick_820_hex).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Intel HEX", &["hex"])
                        .pick_file()
                    {
                        view.local_820_hex = Some(path);
                    }
                }
                theme::muted_label(ui, &display_path_name(view.local_820_hex.as_deref(), s));
            });
        }

        ui.add_space(8.0);
        theme::muted_label(ui, s.fw_receiver_hint);

        ui.add_space(10.0);
        let source = view.resolve_receiver_source();
        let can_flash = !view.dfu_running && !ctx.demo_mode && source.is_some();
        ui.add_enabled_ui(can_flash, |ui| {
            if theme::primary_button(ui, s.fw_update_receiver).clicked() {
                if let Some(src) = source {
                    view.dfu_running = true;
                    actions.send(WorkerCommand::StartReceiverDfu(src));
                }
            }
        });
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
    fn firmware_source_resolution_requires_local_files_when_in_local_mode() {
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
