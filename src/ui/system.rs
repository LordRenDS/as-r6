//! Application preferences, Windows autostart/tray settings, JSON profile backup, and resets.

use eframe::egui;

use crate::autostart;
use crate::config::{
    default_settings_path, AppSettings, Language, SavedProfile, MAX_BATTERY_POLL_SECS,
    MIN_BATTERY_POLL_SECS,
};
use crate::protocol::commands::ConnectionMode;
use crate::protocol::device::MouseState;

use super::i18n::Strings;
use super::theme;
use super::worker::WorkerCommand;
use super::{UiActions, ViewContext};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingReset {
    ActiveProfile,
    FactoryReset,
}

/// Transient confirmation state for destructive reset actions.
#[derive(Debug, Default)]
pub struct SystemViewState {
    pending_reset: Option<PendingReset>,
}

/// Renders the System & Settings tab.
pub fn show(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut SystemViewState,
    settings: &mut AppSettings,
    actions: &mut UiActions,
) {
    show_app_prefs_card(ui, ctx.strings, settings, ctx.demo_mode, actions);
    ui.add_space(12.0);
    show_backup_card(ui, ctx.strings, ctx.state, actions);
    ui.add_space(12.0);
    show_danger_card(ui, ctx.strings, ctx.state, view, actions);
}

fn show_app_prefs_card(
    ui: &mut egui::Ui,
    s: &Strings,
    settings: &mut AppSettings,
    demo_mode: bool,
    actions: &mut UiActions,
) {
    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.sys_app_prefs);
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            ui.label(s.sys_language);
            if theme::pill_button(ui, settings.language == Language::Ru, "Русский").clicked()
                && settings.language != Language::Ru
            {
                settings.language = Language::Ru;
                actions.save_settings = true;
            }
            if theme::pill_button(ui, settings.language == Language::En, "English").clicked()
                && settings.language != Language::En
            {
                settings.language = Language::En;
                actions.save_settings = true;
            }
        });

        ui.add_space(8.0);
        let mut autostart_enabled = settings.autostart;
        if ui
            .checkbox(&mut autostart_enabled, s.sys_autostart)
            .changed()
        {
            match autostart::set_autostart_enabled(autostart_enabled) {
                Ok(()) => {
                    settings.autostart = autostart_enabled;
                    actions.save_settings = true;
                }
                Err(err) => actions.error(err.to_string()),
            }
        }

        if ui
            .checkbox(&mut settings.start_minimized, s.sys_start_minimized)
            .changed()
        {
            actions.save_settings = true;
        }

        if ui
            .checkbox(&mut settings.minimize_to_tray, s.sys_minimize_to_tray)
            .changed()
        {
            actions.save_settings = true;
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(s.sys_battery_poll);
            let slider = ui.add(
                egui::Slider::new(
                    &mut settings.battery_poll_secs,
                    MIN_BATTERY_POLL_SECS..=MAX_BATTERY_POLL_SECS,
                )
                .show_value(false),
            );
            let num = theme::numeric_input(
                ui,
                "battery_poll_secs",
                &mut settings.battery_poll_secs,
                MIN_BATTERY_POLL_SECS..=MAX_BATTERY_POLL_SECS,
                1,
                48.0,
                Some("s"),
            );
            if slider.drag_stopped()
                || slider.lost_focus()
                || (slider.changed() && !slider.dragged())
                || num.committed
            {
                settings.clamp_fields();
                actions.send(WorkerCommand::UpdatePollInterval(
                    settings.battery_poll_secs,
                ));
                actions.save_settings = true;
            }
        });

        ui.add_space(6.0);
        let mut demo = demo_mode;
        if ui
            .checkbox(&mut demo, s.demo_mode)
            .on_hover_text(s.demo_mode_hint)
            .changed()
        {
            actions.send(WorkerCommand::EnableDemoMode(demo));
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            theme::muted_label(ui, &format!("{}:", s.sys_settings_path));
            ui.monospace(default_settings_path().display().to_string());
        });
    });
}

fn show_backup_card(ui: &mut egui::Ui, s: &Strings, state: &MouseState, actions: &mut UiActions) {
    let device_ready = state.connection_mode != ConnectionMode::Disconnected;

    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.sys_backup_title);
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            if ui.button(s.sys_export_json).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .set_file_name(format!("as-r6-profile-{}.json", state.active_profile + 1))
                    .save_file()
                {
                    match serialize_profile_export(&s.profile_label(state.active_profile), state)
                        .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()))
                    {
                        Ok(()) => actions.info(format!("Exported: {}", path.display())),
                        Err(err) => actions.error(err),
                    }
                }
            }

            ui.add_enabled_ui(device_ready, |ui| {
                if theme::primary_button(ui, s.sys_import_json).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON", &["json"])
                        .pick_file()
                    {
                        match std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|raw| parse_profile_import(&raw))
                        {
                            Ok(imported_state) => {
                                actions.send(WorkerCommand::ApplyProfileSnapshot(Box::new(
                                    imported_state,
                                )));
                                actions.info(format!("Imported: {}", path.display()));
                            }
                            Err(err) => actions.error(err),
                        }
                    }
                }
            });
        });
    });
}

fn show_danger_card(
    ui: &mut egui::Ui,
    s: &Strings,
    state: &MouseState,
    view: &mut SystemViewState,
    actions: &mut UiActions,
) {
    let device_ready = state.connection_mode != ConnectionMode::Disconnected;

    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.sys_danger_zone);
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(device_ready, |ui| {
                if ui.button(s.sys_reset_profile).clicked() {
                    view.pending_reset = Some(PendingReset::ActiveProfile);
                }
                if theme::danger_button(ui, s.sys_factory_reset).clicked() {
                    view.pending_reset = Some(PendingReset::FactoryReset);
                }
            });
        });

        if let Some(pending) = view.pending_reset {
            ui.add_space(10.0);
            theme::subcard_frame().show(ui, |ui| {
                let prompt = match pending {
                    PendingReset::ActiveProfile => s.sys_confirm_reset_profile,
                    PendingReset::FactoryReset => s.sys_confirm_factory_reset,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(prompt);
                    if theme::danger_button(ui, s.sys_confirm_action).clicked() {
                        match pending {
                            PendingReset::ActiveProfile => {
                                actions.send(WorkerCommand::ResetProfile(state.active_profile));
                            }
                            PendingReset::FactoryReset => {
                                actions.send(WorkerCommand::FactoryReset);
                            }
                        }
                        view.pending_reset = None;
                    }
                    if ui.button(s.sys_cancel).clicked() {
                        view.pending_reset = None;
                    }
                });
            });
        }
    });
}

/// Serializes a [`SavedProfile`] JSON payload for export.
pub fn serialize_profile_export(name: &str, state: &MouseState) -> Result<String, String> {
    let profile = SavedProfile {
        name: name.to_owned(),
        state: state.clone(),
    };
    serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())
}

/// Parses an imported JSON string accepting either a [`SavedProfile`] wrapper or a raw [`MouseState`].
pub fn parse_profile_import(raw: &str) -> Result<MouseState, String> {
    if let Ok(saved) = serde_json::from_str::<SavedProfile>(raw) {
        return Ok(saved.state);
    }
    serde_json::from_str::<MouseState>(raw).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::commands::{Lod, PollingRate};

    #[test]
    fn profile_json_export_and_import_roundtrips_saved_and_raw_state() {
        let state = MouseState {
            polling_rate: PollingRate::Hz4000,
            lod: Lod::Mm0_7,
            debounce_ms: 2,
            ..MouseState::default()
        };

        let exported = serialize_profile_export("Competitive", &state).unwrap();
        let imported = parse_profile_import(&exported).unwrap();
        assert_eq!(imported, state);

        let raw_state_json = serde_json::to_string_pretty(&state).unwrap();
        let imported_raw = parse_profile_import(&raw_state_json).unwrap();
        assert_eq!(imported_raw, state);

        assert!(parse_profile_import("{ invalid json").is_err());
    }
}
