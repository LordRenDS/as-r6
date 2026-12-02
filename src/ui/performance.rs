//! DPI stages, RGB colors, polling rate, LOD, debounce, sleep, and PAW3950 sensor flags.

use eframe::egui::{self, Color32};

use crate::config::Language;
use crate::protocol::commands::{
    ConnectionMode, DpiStage, Lod, MAX_DPI_STAGES, PollingRate, SLEEP_TIME_DISABLED,
};
use crate::protocol::device::MouseState;

use super::i18n::Strings;
use super::theme::{self, STATUS_GREEN};
use super::worker::WorkerCommand;
use super::{UiActions, ViewContext};

const MIN_DPI: u16 = 50;
const MAX_DPI: u16 = 42_000;
const DPI_STEP: f64 = 50.0;

const DEFAULT_STAGE_COLORS: [[u8; 3]; MAX_DPI_STAGES] = [
    [0xFF, 0x3B, 0x30],
    [0x00, 0xA8, 0xFF],
    [0x34, 0xC7, 0x59],
    [0xAF, 0x52, 0xDE],
    [0xFF, 0x9F, 0x0A],
    [0xEC, 0x48, 0x99],
];

const SLEEP_PRESETS_SECS: &[u16] = &[15, 30, 60, 180, 300, 600, 1800, SLEEP_TIME_DISABLED];

/// Draft state for interactive DPI and debounce editing before committing to USB HID.
#[derive(Debug, Default)]
pub struct PerformanceViewState {
    draft_stages: Vec<DpiStage>,
    draft_debounce_ms: u8,
    synced_profile: u8,
    synced_mode: ConnectionMode,
    dirty_dpi: bool,
}

impl PerformanceViewState {
    /// Synchronizes local slider drafts with `state` unless actively dirty.
    pub fn sync_from_state(&mut self, state: &MouseState) {
        if self.draft_stages.is_empty()
            || self.synced_profile != state.active_profile
            || self.synced_mode != state.connection_mode
            || !self.dirty_dpi
        {
            self.draft_stages.clone_from(&state.dpi_stages);
            self.draft_debounce_ms = state.debounce_ms;
            self.synced_profile = state.active_profile;
            self.synced_mode = state.connection_mode;
            self.dirty_dpi = false;
        }
    }
}

/// Renders the Performance tab (DPI stages, polling rate, LOD, debounce, sleep, sensor flags).
pub fn show(
    ui: &mut egui::Ui,
    ctx: &ViewContext<'_>,
    view: &mut PerformanceViewState,
    actions: &mut UiActions,
) {
    ui.add_space(4.0);
    view.sync_from_state(ctx.state);
    let enabled = ctx.state.is_mouse_reachable();

    ui.add_enabled_ui(enabled, |ui| {
        show_dpi_card(ui, ctx.strings, ctx.state, view, actions);
        ui.add_space(12.0);
        show_polling_card(ui, ctx.strings, ctx.state, actions);
        ui.add_space(12.0);
        show_sensor_and_power_card(ui, ctx.strings, ctx.language, ctx.state, view, actions);
    });
}

fn show_dpi_card(
    ui: &mut egui::Ui,
    s: &Strings,
    state: &MouseState,
    view: &mut PerformanceViewState,
    actions: &mut UiActions,
) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, s.dpi_stages_title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::primary_button(ui, s.apply_dpi).clicked() {
                    view.dirty_dpi = false;
                    actions.send(WorkerCommand::SetDpiStages(view.draft_stages.clone()));
                }
                let mut xy_indep = state.dpi_xy_independent;
                if ui.checkbox(&mut xy_indep, s.independent_xy).changed() {
                    if !xy_indep {
                        for stage in &mut view.draft_stages {
                            stage.y = stage.x;
                        }
                        actions.send(WorkerCommand::SetDpiStages(view.draft_stages.clone()));
                    }
                    actions.send(WorkerCommand::SetDpiXyIndependent(xy_indep));
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            theme::muted_label(ui, s.stage_count);
            let current_len = view.draft_stages.len();
            for count in 1..=MAX_DPI_STAGES {
                if theme::pill_button(ui, current_len == count, &count.to_string()).clicked()
                    && current_len != count
                {
                    resize_dpi_stages(&mut view.draft_stages, count);
                    view.dirty_dpi = false;
                    actions.send(WorkerCommand::SetDpiStages(view.draft_stages.clone()));
                }
            }
        });

        ui.add_space(10.0);
        let mut commit_dpi = false;
        let xy_independent = state.dpi_xy_independent;

        for (idx, stage) in view.draft_stages.iter_mut().enumerate() {
            let is_active = usize::from(state.active_dpi_stage) == idx;
            theme::subcard_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let stage_label = format!("{} {}", s.stage_word, idx + 1);
                    if theme::pill_button(ui, is_active, &stage_label).clicked() && !is_active {
                        actions.send(WorkerCommand::SetActiveDpiStage(idx as u8));
                    }

                    if egui::color_picker::color_edit_button_srgb(ui, &mut stage.color).changed() {
                        commit_dpi = true;
                    }

                    if xy_independent {
                        ui.label("X:");
                    }
                    let (x_changed, x_commit) = dpi_axis_controls(ui, ("dpi_x", idx), &mut stage.x);
                    if x_changed {
                        if !xy_independent {
                            stage.y = stage.x;
                        }
                        view.dirty_dpi = true;
                    }
                    commit_dpi |= x_commit;

                    if xy_independent {
                        ui.label("Y:");
                        let (y_changed, y_commit) =
                            dpi_axis_controls(ui, ("dpi_y", idx), &mut stage.y);
                        if y_changed {
                            view.dirty_dpi = true;
                        }
                        commit_dpi |= y_commit;
                    }

                    if is_active {
                        theme::badge(
                            ui,
                            s.active_badge,
                            STATUS_GREEN,
                            Color32::from_rgb(0x11, 0x2B, 0x1D),
                        );
                    }
                });
            });
            ui.add_space(4.0);
        }

        if commit_dpi {
            view.dirty_dpi = false;
            actions.send(WorkerCommand::SetDpiStages(view.draft_stages.clone()));
        }
    });
}

fn dpi_axis_controls(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut u16,
) -> (bool, bool) {
    let slider = ui.add(
        egui::Slider::new(value, MIN_DPI..=MAX_DPI)
            .step_by(DPI_STEP)
            .show_value(false),
    );
    let num = theme::numeric_input(ui, id_salt, value, MIN_DPI..=MAX_DPI, 50, 58.0, Some("DPI"));

    if slider.changed() {
        *value = round_dpi(*value);
    }
    (
        slider.changed() || num.changed,
        should_commit(&slider) || num.committed,
    )
}

fn show_polling_card(ui: &mut egui::Ui, s: &Strings, state: &MouseState, actions: &mut UiActions) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_title(ui, s.polling_rate);
            if state.connection_mode == ConnectionMode::Wired {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::muted_label(ui, s.polling_wireless_only);
                });
            }
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            for rate in PollingRate::ALL {
                let selected = state.polling_rate == rate;
                let wireless_only =
                    state.connection_mode == ConnectionMode::Wired && rate.hz() > 1000;
                let inner = ui.add_enabled_ui(!wireless_only, |ui| {
                    theme::pill_button(ui, selected, &rate.to_string())
                });
                if wireless_only {
                    inner.inner.on_disabled_hover_text(s.polling_wireless_only);
                } else if inner.inner.clicked() && !selected {
                    actions.send(WorkerCommand::SetPollingRate(rate));
                }
            }
        });
    });
}

fn show_sensor_and_power_card(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    state: &MouseState,
    view: &mut PerformanceViewState,
    actions: &mut UiActions,
) {
    show_sensor_and_power_card_measured(ui, s, lang, state, view, actions, None);
}

#[derive(Debug, Default)]
struct SensorPowerLayoutRects {
    sleep_pills: Option<egui::Rect>,
    tracking_pills: Option<egui::Rect>,
}

fn union_rect(acc: &mut Option<egui::Rect>, rect: egui::Rect) {
    *acc = Some(match *acc {
        Some(existing) => existing.union(rect),
        None => rect,
    });
}

fn sensor_setting_row(
    ui: &mut egui::Ui,
    label_width: f32,
    label: &str,
    add_controls: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(label_width, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(label);
            },
        );
        ui.add_space(12.0);
        ui.vertical(add_controls);
    });
}

fn show_sensor_and_power_card_measured(
    ui: &mut egui::Ui,
    s: &Strings,
    lang: Language,
    state: &MouseState,
    view: &mut PerformanceViewState,
    actions: &mut UiActions,
    mut rects: Option<&mut SensorPowerLayoutRects>,
) {
    theme::card_frame().show(ui, |ui| {
        theme::section_title(ui, s.sensor_power_title);
        ui.add_space(10.0);

        let body_font = egui::TextStyle::Body.resolve(ui.style());
        let label_width = [
            s.lod_label,
            s.debounce_label,
            s.sleep_time_label,
            s.tracking_mode,
        ]
        .into_iter()
        .map(|label| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), body_font.clone(), theme::TEXT_PRIMARY)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        .ceil();

        sensor_setting_row(ui, label_width, s.lod_label, |ui| {
            ui.horizontal_wrapped(|ui| {
                for lod in Lod::ALL {
                    let selected = state.lod == lod;
                    if theme::pill_button(ui, selected, s.lod_label(lod, lang)).clicked()
                        && !selected
                    {
                        actions.send(WorkerCommand::SetLod(lod));
                    }
                }
            });
        });
        ui.add_space(10.0);

        sensor_setting_row(ui, label_width, s.debounce_label, |ui| {
            ui.horizontal(|ui| {
                let slider = ui
                    .add(egui::Slider::new(&mut view.draft_debounce_ms, 0..=30).show_value(false));
                let num = theme::numeric_input(
                    ui,
                    "debounce_ms",
                    &mut view.draft_debounce_ms,
                    0..=30,
                    1,
                    40.0,
                    Some("ms"),
                );
                if should_commit(&slider) || num.committed {
                    actions.send(WorkerCommand::SetDebounce(view.draft_debounce_ms));
                }
            });
        });
        ui.add_space(10.0);

        sensor_setting_row(ui, label_width, s.sleep_time_label, |ui| {
            ui.horizontal_wrapped(|ui| {
                for &secs in SLEEP_PRESETS_SECS {
                    let selected = state.sleep_secs == secs;
                    let label = s.format_sleep(secs, lang);
                    let resp = theme::pill_button(ui, selected, &label);
                    if let Some(out) = rects.as_deref_mut() {
                        union_rect(&mut out.sleep_pills, resp.rect);
                    }
                    if resp.clicked() && !selected {
                        actions.send(WorkerCommand::SetSleepSecs(secs));
                    }
                }
            });
        });
        ui.add_space(10.0);

        sensor_setting_row(ui, label_width, s.tracking_mode, |ui| {
            ui.horizontal_wrapped(|ui| {
                let choices = [
                    (0u8, s.tracking_standard),
                    (1u8, s.tracking_high_speed),
                    (2u8, s.tracking_gaming),
                ];
                for (code, label) in choices {
                    let selected = state.tracking_mode == code;
                    let resp = theme::pill_button(ui, selected, label);
                    if let Some(out) = rects.as_deref_mut() {
                        union_rect(&mut out.tracking_pills, resp.rect);
                    }
                    if resp.clicked() && !selected {
                        actions.send(WorkerCommand::SetTrackingMode(code));
                    }
                }
            });
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);

        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            egui::Grid::new("sensor_toggles_grid")
                .num_columns(2)
                .spacing([28.0, 10.0])
                .show(ui, |ui| {
                    let mut motion_sync = state.motion_sync;
                    if ui.checkbox(&mut motion_sync, s.motion_sync).changed() {
                        actions.send(WorkerCommand::SetMotionSync(motion_sync));
                    }

                    let mut angle_snap = state.angle_snap;
                    if ui.checkbox(&mut angle_snap, s.angle_snap).changed() {
                        actions.send(WorkerCommand::SetAngleSnap(angle_snap));
                    }
                    ui.end_row();

                    let mut ripple = state.ripple_control;
                    if ui.checkbox(&mut ripple, s.ripple_control).changed() {
                        actions.send(WorkerCommand::SetRippleControl(ripple));
                    }

                    let dongle_available = matches!(
                        state.connection_mode,
                        ConnectionMode::Wireless8K | ConnectionMode::Mock
                    );
                    let mut dongle_led = state.dongle_led;
                    ui.add_enabled_ui(dongle_available, |ui| {
                        if ui.checkbox(&mut dongle_led, s.dongle_led).changed() {
                            actions.send(WorkerCommand::SetDongleLed(dongle_led));
                        }
                    });
                    ui.end_row();
                });
        });
    });
}

fn should_commit(resp: &egui::Response) -> bool {
    resp.drag_stopped() || resp.lost_focus() || (resp.changed() && !resp.dragged())
}

fn round_dpi(val: u16) -> u16 {
    ((val.saturating_add(25)) / 50)
        .saturating_mul(50)
        .clamp(MIN_DPI, MAX_DPI)
}

fn resize_dpi_stages(stages: &mut Vec<DpiStage>, target_len: usize) {
    let target = target_len.clamp(1, MAX_DPI_STAGES);
    while stages.len() < target {
        let idx = stages.len();
        let next_dpi = stages
            .last()
            .map_or(800, |s| s.x.saturating_add(800).min(MAX_DPI));
        stages.push(DpiStage {
            x: next_dpi,
            y: next_dpi,
            color: DEFAULT_STAGE_COLORS[idx % DEFAULT_STAGE_COLORS.len()],
        });
    }
    stages.truncate(target);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_and_round_dpi_helpers_respect_bounds() {
        assert_eq!(round_dpi(50), 50);
        assert_eq!(round_dpi(824), 800);
        assert_eq!(round_dpi(826), 850);
        assert_eq!(round_dpi(45_000), 42_000);

        let mut stages = vec![DpiStage::default()];
        resize_dpi_stages(&mut stages, 4);
        assert_eq!(stages.len(), 4);
        assert_eq!(stages[1].x, 1600);
        resize_dpi_stages(&mut stages, 2);
        assert_eq!(stages.len(), 2);
    }

    fn measure_sensor_card_rects(lang: Language, panel_width: f32) -> SensorPowerLayoutRects {
        let ctx = egui::Context::default();
        theme::configure_theme(&ctx);
        let s = Strings::for_lang(lang);
        let state = MouseState {
            connection_mode: ConnectionMode::Wireless8K,
            ..MouseState::default()
        };
        let mut view = PerformanceViewState::default();
        view.sync_from_state(&state);
        let mut actions = UiActions::default();
        let mut last_rects = SensorPowerLayoutRects::default();

        for _ in 0..2 {
            let mut rects = SensorPowerLayoutRects::default();
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(panel_width, 800.0),
                )),
                ..Default::default()
            };
            let mut full_output = ctx.run_ui(raw_input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show_sensor_and_power_card_measured(
                        ui,
                        s,
                        lang,
                        &state,
                        &mut view,
                        &mut actions,
                        Some(&mut rects),
                    );
                });
            });
            full_output.textures_delta.clear();
            last_rects = rects;
        }
        last_rects
    }

    #[test]
    fn sensor_sleep_timer_wraps_without_overlapping_tracking_mode() {
        for lang in [Language::Ru, Language::En] {
            for width in [580.0, 612.0, 900.0] {
                let rects = measure_sensor_card_rects(lang, width);
                let sleep = rects.sleep_pills.expect("sleep pills rect");
                let tracking = rects.tracking_pills.expect("tracking pills rect");
                assert!(
                    sleep.max.y <= tracking.min.y,
                    "overlap at lang={lang:?}, width={width}: sleep={sleep:?}, tracking={tracking:?}"
                );
            }
        }
    }
}
