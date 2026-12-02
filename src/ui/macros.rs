//! Onboard macro editor, sequence timeline builder, local preset storage, and USB flash sync.

use eframe::egui;

use crate::config::{AppSettings, Language, SavedMacro};
use crate::protocol::commands::{ConnectionMode, MAX_MACRO_SLOTS, MacroEvent, encode_macro_events};

use super::i18n::{HID_KEY_CHOICES, Strings, hid_key_name, mouse_code_name};
use super::theme::{self, ACCENT_CYAN};
use super::worker::WorkerCommand;
use super::{UiActions, ViewContext};

const MODIFIER_CHOICES: &[(u8, &str)] = &[
    (0x01, "LCtrl"),
    (0x02, "LShift"),
    (0x04, "LAlt"),
    (0x08, "LWin"),
    (0x10, "RCtrl"),
    (0x20, "RShift"),
    (0x40, "RAlt"),
    (0x80, "RWin"),
];

/// Interactive macro editor and slot management state.
#[derive(Debug, Clone)]
pub struct MacrosViewState {
    /// Active target macro slot ID (`1..=29`).
    pub active_slot: u16,
    /// Editable macro label for local persistence.
    pub draft_name: String,
    /// Sequence of macro events currently in the editor.
    pub draft_events: Vec<MacroEvent>,
    /// Selected HID key for step insertion.
    selected_hid_key: u8,
    /// Hold duration in milliseconds for quick Key Tap insertion.
    tap_hold_ms: u32,
    /// Selected modifier bit for `ModifierDown`/`ModifierUp`.
    selected_modifier: u8,
    /// Selected mouse button code for `MouseDown`.
    selected_mouse_btn: u8,
    /// Delay duration in milliseconds for `DelayMs` insertion.
    insert_delay_ms: u32,
    /// Last scanned occupied slots from the mouse `(macro_id, byte_size)`.
    pub device_slots: Vec<(u16, u32)>,
}

impl Default for MacrosViewState {
    fn default() -> Self {
        Self {
            active_slot: 1,
            draft_name: "Macro 1".to_owned(),
            draft_events: vec![
                MacroEvent::KeyDown(0x04),
                MacroEvent::DelayMs(25),
                MacroEvent::KeyUp(0x04),
            ],
            selected_hid_key: 0x04,
            tap_hold_ms: 25,
            selected_modifier: 0x01,
            selected_mouse_btn: 1,
            insert_delay_ms: 50,
            device_slots: Vec::new(),
        }
    }
}

impl MacrosViewState {
    /// Replaces the current editor buffer with events downloaded from the mouse.
    pub fn apply_loaded_macro(
        &mut self,
        macro_id: u16,
        events: Vec<MacroEvent>,
        saved: &[SavedMacro],
    ) {
        self.active_slot = macro_id.clamp(1, MAX_MACRO_SLOTS);
        self.draft_events = events;
        if let Some(local) = saved.iter().find(|m| m.id == self.active_slot) {
            self.draft_name = local.name.clone();
        } else {
            self.draft_name = format!("Macro {}", self.active_slot);
        }
    }
}

/// Renders the Macros tab.
pub fn show(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut MacrosViewState,
    settings: &mut AppSettings,
    actions: &mut UiActions,
) {
    let device_ready = ctx.state.connection_mode != ConnectionMode::Disconnected;

    ui.columns(2, |cols| {
        show_slot_sidebar(
            &mut cols[0],
            ctx.strings,
            device_ready,
            view,
            settings,
            actions,
        );
        show_sequence_editor(&mut cols[1], ctx.strings, ctx.language, view);
    });
}

fn show_slot_sidebar(
    ui: &mut egui::Ui,
    s: &Strings,
    device_ready: bool,
    view: &mut MacrosViewState,
    settings: &mut AppSettings,
    actions: &mut UiActions,
) {
    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.macro_slots_title);
        ui.add_space(8.0);

        egui::Grid::new("macro_meta_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(s.macro_slot_label);
                theme::numeric_input(
                    ui,
                    "macro_active_slot",
                    &mut view.active_slot,
                    1..=MAX_MACRO_SLOTS,
                    1,
                    48.0,
                    None,
                );
                ui.end_row();

                ui.label(s.macro_name);
                ui.add(egui::TextEdit::singleline(&mut view.draft_name).desired_width(170.0));
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(s.new_macro).clicked() {
                view.draft_name = format!("Macro {}", view.active_slot);
                view.draft_events.clear();
            }
            if theme::primary_button(ui, s.save_local).clicked() {
                upsert_saved_macro(
                    settings,
                    view.active_slot,
                    &view.draft_name,
                    &view.draft_events,
                );
                actions.save_settings = true;
            }
            if ui.button(s.delete_local).clicked() {
                settings.macros.retain(|m| m.id != view.active_slot);
                actions.save_settings = true;
            }
        });

        ui.add_space(6.0);
        ui.add_enabled_ui(device_ready, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(s.scan_device_macros).clicked() {
                    actions.send(WorkerCommand::ScanMacros);
                }
                if ui.button(s.read_from_mouse).clicked() {
                    actions.send(WorkerCommand::ReadMacro(view.active_slot));
                }
                if theme::primary_button(ui, s.write_to_mouse).clicked() {
                    actions.send(WorkerCommand::WriteMacro {
                        macro_id: view.active_slot,
                        events: view.draft_events.clone(),
                    });
                }
                if theme::danger_button(ui, s.delete_from_mouse).clicked() {
                    actions.send(WorkerCommand::DeleteMacro(view.active_slot));
                }
            });
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        theme::muted_label(ui, s.saved_local_macros);
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("local_macros_scroll")
            .max_height(130.0)
            .show(ui, |ui| {
                for saved in &settings.macros {
                    let selected = saved.id == view.active_slot;
                    let label = format!(
                        "#{}  {} ({} steps)",
                        saved.id,
                        saved.name,
                        saved.events.len()
                    );
                    if theme::pill_button(ui, selected, &label).clicked() {
                        view.active_slot = saved.id;
                        view.draft_name.clone_from(&saved.name);
                        view.draft_events.clone_from(&saved.events);
                    }
                }
            });

        ui.add_space(8.0);
        theme::muted_label(ui, s.device_macro_slots);
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("device_macros_scroll")
            .max_height(130.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for &(slot_id, byte_size) in &view.device_slots {
                        let label = format!("#{slot_id} ({byte_size} B)");
                        if theme::pill_button(ui, view.active_slot == slot_id, &label).clicked() {
                            view.active_slot = slot_id;
                            if device_ready {
                                actions.send(WorkerCommand::ReadMacro(slot_id));
                            }
                        }
                    }
                });
            });
    });
}

fn show_sequence_editor(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    view: &mut MacrosViewState,
) {
    theme::card_frame().show(ui, |ui| {
        let encoded_len = encode_macro_events(&view.draft_events).len();
        ui.horizontal(|ui| {
            theme::section_title(ui, s.macro_editor_title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::badge(
                    ui,
                    &format!("{}: {encoded_len} B", s.encoded_bytes),
                    ACCENT_CYAN,
                    theme::BG_SURFACE_ELEVATED,
                );
            });
        });

        ui.add_space(8.0);
        show_step_insert_controls(ui, s, lang, view);
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        if view.draft_events.is_empty() {
            theme::muted_label(ui, s.empty_macro_hint);
            return;
        }

        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let mut remove_idx: Option<usize> = None;
        let total = view.draft_events.len();

        egui::ScrollArea::vertical()
            .id_salt("macro_steps_scroll")
            .max_height(320.0)
            .show(ui, |ui| {
                for (idx, event) in view.draft_events.iter_mut().enumerate() {
                    theme::subcard_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.monospace(format!("{:>2}.", idx + 1));
                            match event {
                                MacroEvent::DelayMs(ms) => {
                                    ui.label("Delay:");
                                    theme::numeric_input(
                                        ui,
                                        ("macro_step_delay", idx),
                                        ms,
                                        1..=60_000,
                                        1,
                                        56.0,
                                        Some("ms"),
                                    );
                                }
                                other => {
                                    ui.label(format_macro_event(*other, lang));
                                }
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("✕").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                    if idx + 1 < total && ui.small_button("↓").clicked() {
                                        move_down = Some(idx);
                                    }
                                    if idx > 0 && ui.small_button("↑").clicked() {
                                        move_up = Some(idx);
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(3.0);
                }
            });

        if let Some(idx) = remove_idx {
            view.draft_events.remove(idx);
        } else if let Some(idx) = move_up {
            view.draft_events.swap(idx, idx - 1);
        } else if let Some(idx) = move_down {
            view.draft_events.swap(idx, idx + 1);
        }
    });
}

fn show_step_insert_controls(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    view: &mut MacrosViewState,
) {
    theme::subcard_frame().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("macro_hid_key_combo")
                .selected_text(hid_key_name(view.selected_hid_key))
                .width(105.0)
                .show_ui(ui, |ui| {
                    for &(code, name) in HID_KEY_CHOICES {
                        ui.selectable_value(&mut view.selected_hid_key, code, name);
                    }
                });
            theme::numeric_input(
                ui,
                "macro_tap_hold_ms",
                &mut view.tap_hold_ms,
                1..=5000,
                1,
                52.0,
                Some("ms"),
            );
            if theme::primary_button(ui, s.add_key_press_release).clicked() {
                view.draft_events
                    .push(MacroEvent::KeyDown(view.selected_hid_key));
                view.draft_events
                    .push(MacroEvent::DelayMs(view.tap_hold_ms));
                view.draft_events
                    .push(MacroEvent::KeyUp(view.selected_hid_key));
            }
            if ui.button(s.add_key_down).clicked() {
                view.draft_events
                    .push(MacroEvent::KeyDown(view.selected_hid_key));
            }
            if ui.button(s.add_key_up).clicked() {
                view.draft_events
                    .push(MacroEvent::KeyUp(view.selected_hid_key));
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let mod_name = MODIFIER_CHOICES
                .iter()
                .find(|(b, _)| *b == view.selected_modifier)
                .map_or("LCtrl", |(_, n)| *n);
            egui::ComboBox::from_id_salt("macro_mod_combo")
                .selected_text(mod_name)
                .width(80.0)
                .show_ui(ui, |ui| {
                    for &(bit, name) in MODIFIER_CHOICES {
                        ui.selectable_value(&mut view.selected_modifier, bit, name);
                    }
                });
            if ui.button(s.add_mod_down).clicked() {
                view.draft_events
                    .push(MacroEvent::ModifierDown(view.selected_modifier));
            }
            if ui.button(s.add_mod_up).clicked() {
                view.draft_events
                    .push(MacroEvent::ModifierUp(view.selected_modifier));
            }

            egui::ComboBox::from_id_salt("macro_mouse_combo")
                .selected_text(mouse_code_name(view.selected_mouse_btn, lang))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for code in 1..=5u8 {
                        ui.selectable_value(
                            &mut view.selected_mouse_btn,
                            code,
                            mouse_code_name(code, lang),
                        );
                    }
                });
            if ui.button(s.add_mouse_down).clicked() {
                view.draft_events
                    .push(MacroEvent::MouseDown(view.selected_mouse_btn));
            }
            if ui.button(s.add_mouse_up).clicked() {
                view.draft_events.push(MacroEvent::MouseUp);
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(s.add_scroll_up).clicked() {
                view.draft_events.push(MacroEvent::ScrollUp);
            }
            if ui.button(s.add_scroll_down).clicked() {
                view.draft_events.push(MacroEvent::ScrollDown);
            }
            theme::numeric_input(
                ui,
                "macro_insert_delay_ms",
                &mut view.insert_delay_ms,
                1..=60_000,
                1,
                56.0,
                Some("ms"),
            );
            if ui.button(s.add_delay).clicked() {
                view.draft_events
                    .push(MacroEvent::DelayMs(view.insert_delay_ms));
            }
        });
    });
}

fn upsert_saved_macro(settings: &mut AppSettings, id: u16, name: &str, events: &[MacroEvent]) {
    let trimmed = name.trim();
    let label = if trimmed.is_empty() {
        format!("Macro {id}")
    } else {
        trimmed.to_owned()
    };

    if let Some(existing) = settings.macros.iter_mut().find(|m| m.id == id) {
        existing.name = label;
        existing.events = events.to_vec();
    } else {
        settings.macros.push(SavedMacro {
            id,
            name: label,
            events: events.to_vec(),
        });
        settings.macros.sort_by_key(|m| m.id);
    }
}

fn format_macro_event(event: MacroEvent, lang: Language) -> String {
    match event {
        MacroEvent::KeyDown(key) => format!("Key ↓  {}", hid_key_name(key)),
        MacroEvent::KeyUp(key) => format!("Key ↑  {}", hid_key_name(key)),
        MacroEvent::ModifierDown(bit) => {
            let label = MODIFIER_CHOICES
                .iter()
                .find(|(b, _)| *b == bit)
                .map_or("Mod", |(_, n)| *n);
            format!("Mod ↓  {label}")
        }
        MacroEvent::ModifierUp(bit) => {
            let label = MODIFIER_CHOICES
                .iter()
                .find(|(b, _)| *b == bit)
                .map_or("Mod", |(_, n)| *n);
            format!("Mod ↑  {label}")
        }
        MacroEvent::MouseDown(btn) => format!("Mouse ↓  {}", mouse_code_name(btn, lang)),
        MacroEvent::MouseUp => "Mouse ↑".to_owned(),
        MacroEvent::ScrollUp => "Scroll ↑".to_owned(),
        MacroEvent::ScrollDown => "Scroll ↓".to_owned(),
        MacroEvent::DelayMs(ms) => format!("Delay  {ms} ms"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_saved_macro_replaces_existing_slot_and_sorts_by_id() {
        let mut settings = AppSettings::default();
        upsert_saved_macro(&mut settings, 5, "Burst", &[MacroEvent::MouseDown(1)]);
        upsert_saved_macro(&mut settings, 2, "Tap", &[MacroEvent::KeyDown(0x04)]);
        upsert_saved_macro(&mut settings, 5, "Updated", &[MacroEvent::MouseUp]);

        assert_eq!(settings.macros.len(), 2);
        assert_eq!(settings.macros[0].id, 2);
        assert_eq!(settings.macros[1].id, 5);
        assert_eq!(settings.macros[1].name, "Updated");
        assert_eq!(settings.macros[1].events, vec![MacroEvent::MouseUp]);
    }
}
