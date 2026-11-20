//! Mouse button remapping, keyboard combos, fire click, media keys, DPI lock, and macro bindings.

use eframe::egui::{self, Color32};

use crate::config::{Language, SavedMacro};
use crate::protocol::commands::{ButtonAction, ButtonId, ConnectionMode, MAX_MACRO_SLOTS};
use crate::protocol::device::MouseState;

use super::i18n::{format_combo, hid_key_name, mouse_code_name, Strings, HID_KEY_CHOICES};
use super::theme::{self, STATUS_AMBER};
use super::worker::WorkerCommand;
use super::{UiActions, ViewContext};

const MEDIA_KEY_CHOICES: &[(u16, &str)] = &[
    (0x00CD, "Play / Pause"),
    (0x00B5, "Next Track"),
    (0x00B6, "Previous Track"),
    (0x00B7, "Stop"),
    (0x00E2, "Mute"),
    (0x00E9, "Volume +"),
    (0x00EA, "Volume -"),
    (0x0223, "Browser Home"),
    (0x0192, "Calculator"),
    (0x0194, "File Explorer"),
];

const POWER_KEY_CHOICES: &[(u8, &str)] = &[(0x02, "Sleep"), (0x01, "Power"), (0x03, "Wake")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    Disabled,
    MouseButton,
    FireClick,
    KeyboardCombo,
    MediaKey,
    PowerKey,
    DpiControl,
    ProfileAction,
    BatteryIndicator,
    Macro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DpiSubAction {
    CycleUp,
    CycleDown,
    StageUp,
    StageDown,
    Lock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacroMode {
    Count,
    Toggle,
    Hold,
}

/// Interactive editor state for configuring a single [`ButtonId`] action.
#[derive(Debug, Clone)]
pub struct ButtonsViewState {
    selected_button: ButtonId,
    synced_profile: u8,
    synced_mode: ConnectionMode,
    kind: ActionKind,
    mouse_code: u8,
    fire_button: u8,
    fire_count: u8,
    fire_delay_ms: u16,
    modifiers: u8,
    hid_key: u8,
    media_key: u16,
    power_key: u8,
    dpi_sub: DpiSubAction,
    dpi_lock_val: u16,
    profile_code: u8,
    macro_mode: MacroMode,
    macro_id: u16,
    macro_loops: u8,
}

impl Default for ButtonsViewState {
    fn default() -> Self {
        Self {
            selected_button: ButtonId::Forward,
            synced_profile: u8::MAX,
            synced_mode: ConnectionMode::Disconnected,
            kind: ActionKind::MouseButton,
            mouse_code: 5,
            fire_button: 1,
            fire_count: 3,
            fire_delay_ms: 50,
            modifiers: 0,
            hid_key: 0x04,
            media_key: 0x00CD,
            power_key: 0x02,
            dpi_sub: DpiSubAction::CycleUp,
            dpi_lock_val: 400,
            profile_code: 3,
            macro_mode: MacroMode::Count,
            macro_id: 1,
            macro_loops: 1,
        }
    }
}

impl ButtonsViewState {
    /// Loads editor fields from `action`.
    pub fn load_action(&mut self, action: &ButtonAction) {
        match action {
            ButtonAction::Disabled => self.kind = ActionKind::Disabled,
            ButtonAction::MouseButton(code) => {
                self.kind = ActionKind::MouseButton;
                self.mouse_code = *code;
            }
            ButtonAction::FireClick {
                button,
                count,
                delay_ms,
            } => {
                self.kind = ActionKind::FireClick;
                self.fire_button = *button;
                self.fire_count = *count;
                self.fire_delay_ms = *delay_ms;
            }
            ButtonAction::KeyboardCombo { modifiers, hid_key } => {
                self.kind = ActionKind::KeyboardCombo;
                self.modifiers = *modifiers;
                self.hid_key = *hid_key;
            }
            ButtonAction::MediaKey(code) => {
                self.kind = ActionKind::MediaKey;
                self.media_key = *code;
            }
            ButtonAction::PowerKey(code) => {
                self.kind = ActionKind::PowerKey;
                self.power_key = *code;
            }
            ButtonAction::DpiCycleUp => {
                self.kind = ActionKind::DpiControl;
                self.dpi_sub = DpiSubAction::CycleUp;
            }
            ButtonAction::DpiCycleDown => {
                self.kind = ActionKind::DpiControl;
                self.dpi_sub = DpiSubAction::CycleDown;
            }
            ButtonAction::DpiStageUp => {
                self.kind = ActionKind::DpiControl;
                self.dpi_sub = DpiSubAction::StageUp;
            }
            ButtonAction::DpiStageDown => {
                self.kind = ActionKind::DpiControl;
                self.dpi_sub = DpiSubAction::StageDown;
            }
            ButtonAction::DpiLock(dpi) => {
                self.kind = ActionKind::DpiControl;
                self.dpi_sub = DpiSubAction::Lock;
                self.dpi_lock_val = (*dpi).clamp(50, 42_000);
            }
            ButtonAction::ProfileAction(code) => {
                self.kind = ActionKind::ProfileAction;
                self.profile_code = (*code).clamp(1, 4);
            }
            ButtonAction::BatteryIndicator => {
                self.kind = ActionKind::BatteryIndicator;
            }
            ButtonAction::MacroI { macro_id, loops } => {
                self.kind = ActionKind::Macro;
                self.macro_mode = MacroMode::Count;
                self.macro_id = (*macro_id).clamp(1, MAX_MACRO_SLOTS);
                self.macro_loops = (*loops).max(1);
            }
            ButtonAction::MacroII(macro_id) => {
                self.kind = ActionKind::Macro;
                self.macro_mode = MacroMode::Toggle;
                self.macro_id = (*macro_id).clamp(1, MAX_MACRO_SLOTS);
            }
            ButtonAction::MacroIII(macro_id) => {
                self.kind = ActionKind::Macro;
                self.macro_mode = MacroMode::Hold;
                self.macro_id = (*macro_id).clamp(1, MAX_MACRO_SLOTS);
            }
            ButtonAction::Raw { .. } => {
                self.kind = ActionKind::Disabled;
            }
        }
    }

    /// Converts current editor fields back into a protocol [`ButtonAction`].
    #[must_use]
    pub const fn to_action(&self) -> ButtonAction {
        match self.kind {
            ActionKind::Disabled => ButtonAction::Disabled,
            ActionKind::MouseButton => ButtonAction::MouseButton(self.mouse_code),
            ActionKind::FireClick => ButtonAction::FireClick {
                button: self.fire_button,
                count: self.fire_count,
                delay_ms: self.fire_delay_ms,
            },
            ActionKind::KeyboardCombo => ButtonAction::KeyboardCombo {
                modifiers: self.modifiers,
                hid_key: self.hid_key,
            },
            ActionKind::MediaKey => ButtonAction::MediaKey(self.media_key),
            ActionKind::PowerKey => ButtonAction::PowerKey(self.power_key),
            ActionKind::DpiControl => match self.dpi_sub {
                DpiSubAction::CycleUp => ButtonAction::DpiCycleUp,
                DpiSubAction::CycleDown => ButtonAction::DpiCycleDown,
                DpiSubAction::StageUp => ButtonAction::DpiStageUp,
                DpiSubAction::StageDown => ButtonAction::DpiStageDown,
                DpiSubAction::Lock => ButtonAction::DpiLock(self.dpi_lock_val),
            },
            ActionKind::ProfileAction => ButtonAction::ProfileAction(self.profile_code),
            ActionKind::BatteryIndicator => ButtonAction::BatteryIndicator,
            ActionKind::Macro => match self.macro_mode {
                MacroMode::Count => ButtonAction::MacroI {
                    macro_id: self.macro_id,
                    loops: self.macro_loops,
                },
                MacroMode::Toggle => ButtonAction::MacroII(self.macro_id),
                MacroMode::Hold => ButtonAction::MacroIII(self.macro_id),
            },
        }
    }

    fn sync_on_profile_change(&mut self, state: &MouseState) {
        if self.synced_profile != state.active_profile || self.synced_mode != state.connection_mode
        {
            self.synced_profile = state.active_profile;
            self.synced_mode = state.connection_mode;
            if let Some(action) = state.buttons.get(&self.selected_button) {
                self.load_action(action);
            }
        }
    }
}

/// Renders the Buttons remapping tab.
pub fn show(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut ButtonsViewState,
    saved_macros: &[SavedMacro],
    actions: &mut UiActions,
) {
    view.sync_on_profile_change(ctx.state);
    let enabled = ctx.state.is_mouse_reachable();

    ui.add_enabled_ui(enabled, |ui| {
        ui.columns(2, |cols| {
            show_button_list(&mut cols[0], ctx.strings, ctx.language, ctx.state, view);
            show_action_editor(
                &mut cols[1],
                ctx.strings,
                ctx.language,
                ctx.state,
                view,
                saved_macros,
                actions,
            );
        });
    });
}

fn show_button_list(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    state: &MouseState,
    view: &mut ButtonsViewState,
) {
    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.select_button);
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("button_list_scroll")
            .max_height(460.0)
            .show(ui, |ui| {
                for btn in ButtonId::R6_SUPPORTED {
                    let selected = view.selected_button == btn;
                    let current = state
                        .buttons
                        .get(&btn)
                        .cloned()
                        .unwrap_or(ButtonAction::Disabled);
                    let summary = s.action_summary(&current, lang);
                    let label = format!("{}  —  {summary}", s.button_name(btn, lang));
                    let resp = ui.add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(egui::RichText::new(label).size(12.5).color(
                            if selected {
                                Color32::WHITE
                            } else {
                                theme::TEXT_PRIMARY
                            },
                        ))
                        .fill(if selected {
                            theme::ACCENT_CRIMSON
                        } else {
                            theme::BG_SURFACE_ELEVATED
                        })
                        .stroke(egui::Stroke::new(
                            1.0,
                            if selected {
                                theme::ACCENT_CRIMSON_HOVER
                            } else {
                                theme::BORDER_SUBTLE
                            },
                        )),
                    );
                    if resp.clicked() {
                        view.selected_button = btn;
                        view.load_action(&current);
                    }
                    ui.add_space(4.0);
                }
            });
    });
}

fn show_action_editor(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    state: &MouseState,
    view: &mut ButtonsViewState,
    saved_macros: &[SavedMacro],
    actions: &mut UiActions,
) {
    theme::card_frame().show(ui, |ui| {
        theme::section_title(
            ui,
            &format!(
                "{}: {}",
                s.button_editor,
                s.button_name(view.selected_button, lang)
            ),
        );
        ui.add_space(8.0);

        let kinds = [
            (ActionKind::Disabled, s.act_disabled),
            (ActionKind::MouseButton, s.act_mouse_btn),
            (ActionKind::FireClick, s.act_fire_click),
            (ActionKind::KeyboardCombo, s.act_keyboard_combo),
            (ActionKind::MediaKey, s.act_media_key),
            (ActionKind::PowerKey, s.act_power_key),
            (ActionKind::DpiControl, s.act_dpi),
            (ActionKind::ProfileAction, s.act_profile),
            (ActionKind::BatteryIndicator, s.act_battery),
            (ActionKind::Macro, s.act_macro),
        ];

        let active_label = kinds
            .iter()
            .find(|(k, _)| *k == view.kind)
            .map_or("", |(_, l)| *l);

        egui::ComboBox::from_label(s.action_type)
            .selected_text(active_label)
            .width(220.0)
            .show_ui(ui, |ui| {
                for (k, label) in kinds {
                    ui.selectable_value(&mut view.kind, k, label);
                }
            });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);

        show_action_params(ui, s, lang, view, saved_macros);

        let proposed = view.to_action();
        let removes_only_left = view.selected_button == ButtonId::Left
            && !matches!(proposed, ButtonAction::MouseButton(1))
            && !state.buttons.iter().any(|(id, act)| {
                *id != ButtonId::Left && matches!(act, ButtonAction::MouseButton(1))
            });

        if removes_only_left {
            ui.add_space(8.0);
            theme::badge(
                ui,
                s.left_click_warning,
                STATUS_AMBER,
                Color32::from_rgb(0x2D, 0x22, 0x10),
            );
        }

        ui.add_space(12.0);
        if theme::primary_button(ui, s.apply_binding).clicked() {
            actions.send(WorkerCommand::SetButton {
                button: view.selected_button,
                action: proposed,
            });
        }
    });
}

fn show_action_params(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    view: &mut ButtonsViewState,
    saved_macros: &[SavedMacro],
) {
    match view.kind {
        ActionKind::Disabled | ActionKind::BatteryIndicator => {
            theme::muted_label(ui, &s.action_summary(&view.to_action(), lang));
        }
        ActionKind::MouseButton => {
            ui.horizontal_wrapped(|ui| {
                for code in 1..=5u8 {
                    let selected = view.mouse_code == code;
                    if theme::pill_button(ui, selected, mouse_code_name(code, lang)).clicked() {
                        view.mouse_code = code;
                    }
                }
            });
        }
        ActionKind::FireClick => {
            egui::Grid::new("fire_click_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(s.fire_button);
                    ui.horizontal(|ui| {
                        for code in [1u8, 2, 3] {
                            if theme::pill_button(
                                ui,
                                view.fire_button == code,
                                mouse_code_name(code, lang),
                            )
                            .clicked()
                            {
                                view.fire_button = code;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label(s.fire_count);
                    theme::numeric_input(
                        ui,
                        "btn_fire_count",
                        &mut view.fire_count,
                        1..=255,
                        1,
                        48.0,
                        None,
                    );
                    ui.end_row();

                    ui.label(s.fire_delay_ms);
                    theme::numeric_input(
                        ui,
                        "btn_fire_delay",
                        &mut view.fire_delay_ms,
                        1..=5000,
                        1,
                        56.0,
                        Some("ms"),
                    );
                    ui.end_row();
                });
        }
        ActionKind::KeyboardCombo => {
            theme::muted_label(ui, s.modifiers_label);
            ui.horizontal(|ui| {
                modifier_checkbox(ui, &mut view.modifiers, 0x01, "Ctrl");
                modifier_checkbox(ui, &mut view.modifiers, 0x02, "Shift");
                modifier_checkbox(ui, &mut view.modifiers, 0x04, "Alt");
                modifier_checkbox(ui, &mut view.modifiers, 0x08, "Win");
            });
            ui.add_space(6.0);
            egui::ComboBox::from_label(s.hid_key_label)
                .selected_text(hid_key_name(view.hid_key))
                .width(180.0)
                .show_ui(ui, |ui| {
                    for &(code, name) in HID_KEY_CHOICES {
                        ui.selectable_value(&mut view.hid_key, code, name);
                    }
                });
            ui.add_space(6.0);
            ui.monospace(format_combo(view.modifiers, view.hid_key));
        }
        ActionKind::MediaKey => {
            let label = MEDIA_KEY_CHOICES
                .iter()
                .find(|(c, _)| *c == view.media_key)
                .map_or_else(
                    || format!("0x{:04X}", view.media_key),
                    |(_, name)| (*name).to_owned(),
                );
            egui::ComboBox::from_label(s.act_media_key)
                .selected_text(label)
                .width(200.0)
                .show_ui(ui, |ui| {
                    for &(code, name) in MEDIA_KEY_CHOICES {
                        ui.selectable_value(&mut view.media_key, code, name);
                    }
                });
        }
        ActionKind::PowerKey => {
            ui.horizontal(|ui| {
                for &(code, name) in POWER_KEY_CHOICES {
                    if theme::pill_button(ui, view.power_key == code, name).clicked() {
                        view.power_key = code;
                    }
                }
            });
        }
        ActionKind::DpiControl => {
            let choices = [
                (DpiSubAction::CycleUp, "DPI Cycle +"),
                (DpiSubAction::CycleDown, "DPI Cycle −"),
                (DpiSubAction::StageUp, "DPI Stage +"),
                (DpiSubAction::StageDown, "DPI Stage −"),
                (DpiSubAction::Lock, "DPI Lock"),
            ];
            ui.horizontal_wrapped(|ui| {
                for (sub, label) in choices {
                    if theme::pill_button(ui, view.dpi_sub == sub, label).clicked() {
                        view.dpi_sub = sub;
                    }
                }
            });
            if view.dpi_sub == DpiSubAction::Lock {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(s.dpi_lock_value);
                    theme::numeric_input(
                        ui,
                        "btn_dpi_lock",
                        &mut view.dpi_lock_val,
                        50..=42_000,
                        50,
                        62.0,
                        Some("DPI"),
                    );
                });
            }
        }
        ActionKind::ProfileAction => {
            ui.horizontal_wrapped(|ui| {
                let items = [
                    (1u8, "Profile +"),
                    (2u8, "Profile −"),
                    (3u8, "Loop +"),
                    (4u8, "Loop −"),
                ];
                for (code, label) in items {
                    if theme::pill_button(ui, view.profile_code == code, label).clicked() {
                        view.profile_code = code;
                    }
                }
            });
        }
        ActionKind::Macro => {
            let modes = [
                (MacroMode::Count, s.macro_mode_count),
                (MacroMode::Toggle, s.macro_mode_toggle),
                (MacroMode::Hold, s.macro_mode_hold),
            ];
            let active_mode_label = modes
                .iter()
                .find(|(m, _)| *m == view.macro_mode)
                .map_or("", |(_, l)| *l);
            egui::ComboBox::from_label(s.macro_mode_label)
                .selected_text(active_mode_label)
                .width(220.0)
                .show_ui(ui, |ui| {
                    for (m, label) in modes {
                        ui.selectable_value(&mut view.macro_mode, m, label);
                    }
                });

            ui.add_space(6.0);
            let selected_slot_name = saved_macros
                .iter()
                .find(|m| m.id == view.macro_id)
                .map_or_else(
                    || format!("Slot #{}", view.macro_id),
                    |m| format!("#{} ({})", m.id, m.name),
                );
            egui::ComboBox::from_label(s.macro_slot_label)
                .selected_text(selected_slot_name)
                .width(220.0)
                .show_ui(ui, |ui| {
                    for id in 1..=MAX_MACRO_SLOTS {
                        let text = saved_macros.iter().find(|m| m.id == id).map_or_else(
                            || format!("Slot #{id}"),
                            |m| format!("#{id} ({})", m.name),
                        );
                        ui.selectable_value(&mut view.macro_id, id, text);
                    }
                });

            if view.macro_mode == MacroMode::Count {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(s.macro_loops_label);
                    theme::numeric_input(
                        ui,
                        "btn_macro_loops",
                        &mut view.macro_loops,
                        1..=255,
                        1,
                        48.0,
                        None,
                    );
                });
            }
        }
    }
}

fn modifier_checkbox(ui: &mut egui::Ui, mask: &mut u8, bit: u8, label: &str) {
    let mut checked = (*mask & bit) != 0;
    if ui.checkbox(&mut checked, label).changed() {
        if checked {
            *mask |= bit;
        } else {
            *mask &= !bit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_editor_roundtrips_all_supported_actions() {
        let cases = [
            ButtonAction::Disabled,
            ButtonAction::MouseButton(4),
            ButtonAction::FireClick {
                button: 1,
                count: 5,
                delay_ms: 40,
            },
            ButtonAction::KeyboardCombo {
                modifiers: 0x05,
                hid_key: 0x04,
            },
            ButtonAction::MediaKey(0x00CD),
            ButtonAction::PowerKey(0x02),
            ButtonAction::DpiCycleUp,
            ButtonAction::DpiCycleDown,
            ButtonAction::DpiStageUp,
            ButtonAction::DpiStageDown,
            ButtonAction::DpiLock(800),
            ButtonAction::ProfileAction(3),
            ButtonAction::BatteryIndicator,
            ButtonAction::MacroI {
                macro_id: 7,
                loops: 3,
            },
            ButtonAction::MacroII(9),
            ButtonAction::MacroIII(12),
        ];

        let mut editor = ButtonsViewState::default();
        for action in cases {
            editor.load_action(&action);
            assert_eq!(editor.to_action(), action);
        }
    }
}
