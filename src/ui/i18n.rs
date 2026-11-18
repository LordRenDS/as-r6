//! Bilingual (`Ru` / `En`) UI localization strings and label formatters.

use crate::config::Language;
use crate::dfu::DfuPhase;
use crate::protocol::commands::{ButtonAction, ButtonId, ConnectionMode, FirmwareVersion, Lod};

/// Complete set of localized UI labels, headings, and status messages.
#[derive(Debug, Clone, Copy)]
pub struct Strings {
    // App & Header
    pub app_title: &'static str,
    pub profile_word: &'static str,
    pub demo_mode: &'static str,
    pub demo_mode_hint: &'static str,
    pub reconnect: &'static str,
    pub refresh: &'static str,
    pub dismiss: &'static str,
    pub status_ready: &'static str,

    // Connection badges
    pub conn_wired: &'static str,
    pub conn_wireless_8k: &'static str,
    pub conn_disconnected: &'static str,
    pub conn_demo: &'static str,

    // Sidebar tabs
    pub tab_dashboard: &'static str,
    pub tab_performance: &'static str,
    pub tab_buttons: &'static str,
    pub tab_macros: &'static str,
    pub tab_firmware: &'static str,
    pub tab_system: &'static str,

    // Dashboard
    pub device_overview: &'static str,
    pub battery_level: &'static str,
    pub charging: &'static str,
    pub firmware_versions: &'static str,
    pub mouse_fw: &'static str,
    pub dongle_fw: &'static str,
    pub update_available: &'static str,
    pub mouse_sleeping_banner: &'static str,
    pub mouse_asleep_short: &'static str,
    pub quick_controls: &'static str,
    pub active_profile: &'static str,
    pub active_dpi_stage: &'static str,
    pub polling_rate: &'static str,
    pub wireless_pairing: &'static str,
    pub pair_button: &'static str,
    pub pair_modal_title: &'static str,
    pub pair_step_1: &'static str,
    pub pair_step_2: &'static str,
    pub pair_step_3: &'static str,
    pub start_pairing: &'static str,
    pub check_pairing: &'static str,
    pub close: &'static str,
    pub disconnected_banner: &'static str,

    // Performance
    pub dpi_stages_title: &'static str,
    pub stage_count: &'static str,
    pub independent_xy: &'static str,
    pub stage_word: &'static str,
    pub active_badge: &'static str,
    pub activate: &'static str,
    pub apply_dpi: &'static str,
    pub polling_wireless_only: &'static str,
    pub sensor_power_title: &'static str,
    pub lod_label: &'static str,
    pub debounce_label: &'static str,
    pub sleep_time_label: &'static str,
    pub sleep_disabled: &'static str,
    pub motion_sync: &'static str,
    pub angle_snap: &'static str,
    pub ripple_control: &'static str,
    pub sensor_wakeup: &'static str,
    pub dongle_led: &'static str,
    pub tracking_mode: &'static str,
    pub tracking_standard: &'static str,
    pub tracking_high_speed: &'static str,
    pub tracking_gaming: &'static str,

    // Buttons
    pub select_button: &'static str,
    pub button_editor: &'static str,
    pub action_type: &'static str,
    pub apply_binding: &'static str,
    pub left_click_warning: &'static str,
    pub act_disabled: &'static str,
    pub act_mouse_btn: &'static str,
    pub act_fire_click: &'static str,
    pub act_keyboard_combo: &'static str,
    pub act_media_key: &'static str,
    pub act_power_key: &'static str,
    pub act_dpi: &'static str,
    pub act_profile: &'static str,
    pub act_battery: &'static str,
    pub act_macro: &'static str,
    pub fire_button: &'static str,
    pub fire_count: &'static str,
    pub fire_delay_ms: &'static str,
    pub modifiers_label: &'static str,
    pub hid_key_label: &'static str,
    pub dpi_action_label: &'static str,
    pub dpi_lock_value: &'static str,
    pub profile_action_label: &'static str,
    pub macro_mode_label: &'static str,
    pub macro_slot_label: &'static str,
    pub macro_loops_label: &'static str,
    pub macro_mode_count: &'static str,
    pub macro_mode_toggle: &'static str,
    pub macro_mode_hold: &'static str,

    // Macros
    pub macro_slots_title: &'static str,
    pub macro_editor_title: &'static str,
    pub macro_name: &'static str,
    pub scan_device_macros: &'static str,
    pub new_macro: &'static str,
    pub read_from_mouse: &'static str,
    pub write_to_mouse: &'static str,
    pub delete_from_mouse: &'static str,
    pub save_local: &'static str,
    pub delete_local: &'static str,
    pub saved_local_macros: &'static str,
    pub device_macro_slots: &'static str,
    pub quick_add_key: &'static str,
    pub add_key_press_release: &'static str,
    pub add_key_down: &'static str,
    pub add_key_up: &'static str,
    pub add_mod_down: &'static str,
    pub add_mod_up: &'static str,
    pub add_mouse_down: &'static str,
    pub add_mouse_up: &'static str,
    pub add_scroll_up: &'static str,
    pub add_scroll_down: &'static str,
    pub add_delay: &'static str,
    pub empty_macro_hint: &'static str,
    pub encoded_bytes: &'static str,

    // Firmware
    pub fw_check_online: &'static str,
    pub fw_source_label: &'static str,
    pub fw_source_online: &'static str,
    pub fw_source_bundled: &'static str,
    pub fw_source_local: &'static str,
    pub fw_mouse_title: &'static str,
    pub fw_receiver_title: &'static str,
    pub fw_current_version: &'static str,
    pub fw_target_version: &'static str,
    pub fw_update_mouse: &'static str,
    pub fw_update_receiver: &'static str,
    pub fw_pick_mouse_hex: &'static str,
    pub fw_pick_at405_hex: &'static str,
    pub fw_pick_820_hex: &'static str,
    pub fw_no_file_selected: &'static str,
    pub fw_wired_hint: &'static str,
    pub fw_receiver_hint: &'static str,
    pub fw_local_receiver_note: &'static str,
    pub fw_up_to_date: &'static str,
    pub fw_reinstall: &'static str,
    pub fw_checking_hint: &'static str,
    pub fw_progress_title: &'static str,
    pub fw_demo_blocked: &'static str,

    // System
    pub sys_app_prefs: &'static str,
    pub sys_language: &'static str,
    pub sys_autostart: &'static str,
    pub sys_start_minimized: &'static str,
    pub sys_minimize_to_tray: &'static str,
    pub sys_battery_poll: &'static str,
    pub sys_backup_title: &'static str,
    pub sys_export_json: &'static str,
    pub sys_import_json: &'static str,
    pub sys_danger_zone: &'static str,
    pub sys_reset_profile: &'static str,
    pub sys_factory_reset: &'static str,
    pub sys_confirm_action: &'static str,
    pub sys_cancel: &'static str,
    pub sys_confirm_reset_profile: &'static str,
    pub sys_confirm_factory_reset: &'static str,
    pub sys_settings_path: &'static str,
}

const RU_STRINGS: Strings = Strings {
    app_title: "ATTACK SHARK R6",
    profile_word: "Профиль",
    demo_mode: "Демо-режим",
    demo_mode_hint: "Симуляция мыши без подключения по USB",
    reconnect: "Переподключить",
    refresh: "Обновить",
    dismiss: "Скрыть",
    status_ready: "Готово",

    conn_wired: "Провод (USB)",
    conn_wireless_8k: "8K Ресивер",
    conn_disconnected: "Не подключена",
    conn_demo: "Демо-устройство",

    tab_dashboard: "Обзор",
    tab_performance: "Сенсор и DPI",
    tab_buttons: "Кнопки",
    tab_macros: "Макросы",
    tab_firmware: "Прошивка",
    tab_system: "Система",

    device_overview: "Состояние устройства",
    battery_level: "Заряд батареи",
    charging: "Зарядка",
    firmware_versions: "Версии прошивки",
    mouse_fw: "Мышь (MCU)",
    dongle_fw: "8K Ресивер",
    update_available: "Доступно обновление",
    mouse_sleeping_banner:
        "8K ресивер подключён. Мышь в режиме сна — подвиньте или нажмите кнопку мыши для синхронизации настроек.",
    mouse_asleep_short: "Спит (подвиньте мышь)",
    quick_controls: "Быстрые настройки",
    active_profile: "Активный профиль",
    active_dpi_stage: "Ступень DPI",
    polling_rate: "Частота опроса",
    wireless_pairing: "Сопряжение 2.4 ГГц",
    pair_button: "Сопряжение 8K ресивера",
    pair_modal_title: "Сопряжение с 8K приёмником",
    pair_step_1: "1. Подключите 8K ресивер к USB и переведите мышь в режим 2.4G.",
    pair_step_2: "2. Зажмите Левую + Среднюю + Правую кнопки на 3 секунды до мигания.",
    pair_step_3: "3. Нажмите «Начать сопряжение» и держите мышь рядом с ресивером.",
    start_pairing: "Начать сопряжение",
    check_pairing: "Проверить статус",
    close: "Закрыть",
    disconnected_banner:
        "Устройство не обнаружено. Подключите мышь/8K ресивер или включите Демо-режим.",

    dpi_stages_title: "Ступени DPI и цвета",
    stage_count: "Число ступеней",
    independent_xy: "Раздельный X / Y DPI",
    stage_word: "Ступень",
    active_badge: "Активна",
    activate: "Выбрать",
    apply_dpi: "Применить DPI",
    polling_wireless_only: "2000–8000 Гц доступны по беспроводному каналу 8K",
    sensor_power_title: "Сенсор PAW3950 и питание",
    lod_label: "Высота отрыва (LOD)",
    debounce_label: "Задержка клика (Debounce)",
    sleep_time_label: "Таймер сна",
    sleep_disabled: "Выкл",
    motion_sync: "Motion Sync",
    angle_snap: "Привязка углов (Angle Snap)",
    ripple_control: "Сглаживание (Ripple Control)",
    sensor_wakeup: "Пробуждение движением",
    dongle_led: "Индикатор 8K ресивера",
    tracking_mode: "Режим трекинга",
    tracking_standard: "Стандартный",
    tracking_high_speed: "Высокая скорость",
    tracking_gaming: "Игровой (Corded)",

    select_button: "Выберите кнопку",
    button_editor: "Назначение действия",
    action_type: "Тип действия",
    apply_binding: "Применить кнопку",
    left_click_warning: "Внимание: левый клик желательно оставить хотя бы на одной кнопке.",
    act_disabled: "Отключена",
    act_mouse_btn: "Кнопка мыши",
    act_fire_click: "Тройной/быстрый клик",
    act_keyboard_combo: "Клавиша / сочетание",
    act_media_key: "Мультимедиа",
    act_power_key: "Питание системы",
    act_dpi: "Управление DPI",
    act_profile: "Переключение профиля",
    act_battery: "Индикатор заряда",
    act_macro: "Макрос",
    fire_button: "Кнопка",
    fire_count: "Повторов",
    fire_delay_ms: "Пауза (мс)",
    modifiers_label: "Модификаторы",
    hid_key_label: "Клавиша (HID)",
    dpi_action_label: "Действие DPI",
    dpi_lock_value: "DPI удержания",
    profile_action_label: "Действие профиля",
    macro_mode_label: "Режим воспроизведения",
    macro_slot_label: "Слот макроса",
    macro_loops_label: "Циклов",
    macro_mode_count: "Режим I (N раз)",
    macro_mode_toggle: "Режим II (до нажатия)",
    macro_mode_hold: "Режим III (пока удерживается)",

    macro_slots_title: "Слоты и библиотека",
    macro_editor_title: "Редактор последовательности",
    macro_name: "Название",
    scan_device_macros: "Сканировать мышь",
    new_macro: "Новый",
    read_from_mouse: "Считать с мыши",
    write_to_mouse: "Записать в мышь",
    delete_from_mouse: "Удалить с мыши",
    save_local: "Сохранить локально",
    delete_local: "Удалить локально",
    saved_local_macros: "Локальные макросы",
    device_macro_slots: "Слоты на устройстве (1..29)",
    quick_add_key: "Нажатие + отпускание",
    add_key_press_release: "+ Нажать/Отпустить",
    add_key_down: "+ Клавиша ↓",
    add_key_up: "+ Клавиша ↑",
    add_mod_down: "+ Мод. ↓",
    add_mod_up: "+ Мод. ↑",
    add_mouse_down: "+ Клик ↓",
    add_mouse_up: "+ Клик ↑",
    add_scroll_up: "+ Скролл ↑",
    add_scroll_down: "+ Скролл ↓",
    add_delay: "+ Задержка",
    empty_macro_hint: "Последовательность пуста. Добавьте шаги кнопками ниже.",
    encoded_bytes: "Размер потока",

    fw_check_online: "Проверить обновления",
    fw_source_label: "Источник прошивки",
    fw_source_online: "Онлайн-обновление",
    fw_source_bundled: "Встроенная (Офлайн)",
    fw_source_local: "Ручной выбор (.hex)",
    fw_mouse_title: "Мышь AttackShark R6",
    fw_receiver_title: "8K Ресивер",
    fw_current_version: "Текущая версия",
    fw_target_version: "Целевая версия",
    fw_update_mouse: "Обновить прошивку мыши",
    fw_update_receiver: "Обновить 8K ресивер",
    fw_pick_mouse_hex: "Выбрать .hex мыши",
    fw_pick_at405_hex: "Выбрать AT405 (MCU0)",
    fw_pick_820_hex: "Выбрать 820 RF (MCU1)",
    fw_no_file_selected: "Файл не выбран",
    fw_wired_hint: "Для прошивки мыши подключите её напрямую по USB-кабелю (PID 0x0021).",
    fw_receiver_hint: "Не отключайте 8K ресивер во время обновления.",
    fw_local_receiver_note:
        "Для 8K ресивера требуются два .hex файла из комплекта (AT405 + 820 RF).",
    fw_up_to_date: "✓ Актуальная версия установлена",
    fw_reinstall: "Переустановить прошивку",
    fw_checking_hint:
        "Нажмите «Проверить обновления», чтобы узнать актуальные версии с сервера.",
    fw_progress_title: "Ход обновления DFU",
    fw_demo_blocked: "Отключите Демо-режим для прошивки реального устройства.",

    sys_app_prefs: "Параметры приложения и трея",
    sys_language: "Язык интерфейса",
    sys_autostart: "Автозапуск с Windows (--minimized)",
    sys_start_minimized: "Запускать свёрнутым в трей",
    sys_minimize_to_tray: "Сворачивать в трей при закрытии",
    sys_battery_poll: "Интервал опроса батареи (сек)",
    sys_backup_title: "Импорт и экспорт профиля (JSON)",
    sys_export_json: "Экспорт профиля JSON",
    sys_import_json: "Импорт и применение JSON",
    sys_danger_zone: "Сброс и диагностика",
    sys_reset_profile: "Сбросить текущий профиль",
    sys_factory_reset: "Полный сброс до заводских",
    sys_confirm_action: "Подтвердить",
    sys_cancel: "Отмена",
    sys_confirm_reset_profile: "Сбросить все параметры текущего профиля?",
    sys_confirm_factory_reset: "Выполнить полный заводской сброс всех профилей мыши?",
    sys_settings_path: "Файл настроек",
};

const EN_STRINGS: Strings = Strings {
    app_title: "ATTACK SHARK R6",
    profile_word: "Profile",
    demo_mode: "Demo Mode",
    demo_mode_hint: "Simulate mouse locally without USB hardware",
    reconnect: "Reconnect",
    refresh: "Refresh",
    dismiss: "Dismiss",
    status_ready: "Ready",

    conn_wired: "Wired USB",
    conn_wireless_8k: "8K Receiver",
    conn_disconnected: "Disconnected",
    conn_demo: "Demo Device",

    tab_dashboard: "Dashboard",
    tab_performance: "Performance",
    tab_buttons: "Buttons",
    tab_macros: "Macros",
    tab_firmware: "Firmware",
    tab_system: "System",

    device_overview: "Device Overview",
    battery_level: "Battery Level",
    charging: "Charging",
    firmware_versions: "Firmware Versions",
    mouse_fw: "Mouse (MCU)",
    dongle_fw: "8K Receiver",
    update_available: "Update Available",
    mouse_sleeping_banner:
        "8K receiver is connected. Mouse is asleep — move or click the mouse to sync settings.",
    mouse_asleep_short: "Asleep (move mouse)",
    quick_controls: "Quick Controls",
    active_profile: "Active Profile",
    active_dpi_stage: "DPI Stage",
    polling_rate: "Polling Rate",
    wireless_pairing: "2.4G Wireless Pairing",
    pair_button: "Pair 8K Receiver",
    pair_modal_title: "Pair Mouse with 8K Receiver",
    pair_step_1: "1. Plug in the 8K USB receiver and switch the mouse to 2.4G mode.",
    pair_step_2: "2. Hold Left + Middle + Right buttons for 3 seconds until LED blinks.",
    pair_step_3: "3. Click Start Pairing and keep the mouse close to the receiver.",
    start_pairing: "Start Pairing",
    check_pairing: "Check Status",
    close: "Close",
    disconnected_banner:
        "No device detected. Connect your R6 mouse/8K receiver or enable Demo Mode.",

    dpi_stages_title: "DPI Stages & Colors",
    stage_count: "Stage Count",
    independent_xy: "Independent X / Y DPI",
    stage_word: "Stage",
    active_badge: "Active",
    activate: "Select",
    apply_dpi: "Apply DPI",
    polling_wireless_only: "2000–8000 Hz rates are available via 8K Wireless Receiver",
    sensor_power_title: "PAW3950 Sensor & Power",
    lod_label: "Lift-off Distance (LOD)",
    debounce_label: "Click Debounce",
    sleep_time_label: "Sleep Timeout",
    sleep_disabled: "Off",
    motion_sync: "Motion Sync",
    angle_snap: "Angle Snapping",
    ripple_control: "Ripple Control",
    sensor_wakeup: "Sensor Motion Wakeup",
    dongle_led: "8K Dongle Status LED",
    tracking_mode: "Tracking Mode",
    tracking_standard: "Standard",
    tracking_high_speed: "High Speed",
    tracking_gaming: "Gaming (Corded)",

    select_button: "Select Button",
    button_editor: "Action Editor",
    action_type: "Action Type",
    apply_binding: "Apply Binding",
    left_click_warning: "Warning: keep Primary Left Click assigned to at least one button.",
    act_disabled: "Disabled",
    act_mouse_btn: "Mouse Button",
    act_fire_click: "Fire / Rapid Click",
    act_keyboard_combo: "Keyboard Combo",
    act_media_key: "Media Key",
    act_power_key: "Power Key",
    act_dpi: "DPI Control",
    act_profile: "Profile Switch",
    act_battery: "Battery Indicator",
    act_macro: "Macro",
    fire_button: "Button",
    fire_count: "Clicks",
    fire_delay_ms: "Delay (ms)",
    modifiers_label: "Modifiers",
    hid_key_label: "HID Key",
    dpi_action_label: "DPI Action",
    dpi_lock_value: "Lock DPI",
    profile_action_label: "Profile Action",
    macro_mode_label: "Playback Mode",
    macro_slot_label: "Macro Slot",
    macro_loops_label: "Repeats",
    macro_mode_count: "Mode I (Repeat N times)",
    macro_mode_toggle: "Mode II (Loop until pressed)",
    macro_mode_hold: "Mode III (Loop while held)",

    macro_slots_title: "Macro Slots & Library",
    macro_editor_title: "Sequence Editor",
    macro_name: "Name",
    scan_device_macros: "Scan Mouse",
    new_macro: "New",
    read_from_mouse: "Read from Mouse",
    write_to_mouse: "Write to Mouse",
    delete_from_mouse: "Delete from Mouse",
    save_local: "Save Locally",
    delete_local: "Delete Local",
    saved_local_macros: "Saved Local Macros",
    device_macro_slots: "Onboard Device Slots (1..29)",
    quick_add_key: "Key Press + Release",
    add_key_press_release: "+ Key Tap",
    add_key_down: "+ Key Down",
    add_key_up: "+ Key Up",
    add_mod_down: "+ Mod Down",
    add_mod_up: "+ Mod Up",
    add_mouse_down: "+ Mouse Down",
    add_mouse_up: "+ Mouse Up",
    add_scroll_up: "+ Scroll Up",
    add_scroll_down: "+ Scroll Down",
    add_delay: "+ Delay",
    empty_macro_hint: "Sequence is empty. Add steps using the controls below.",
    encoded_bytes: "Encoded Size",

    fw_check_online: "Check for Updates",
    fw_source_label: "Firmware Source",
    fw_source_online: "Online Update",
    fw_source_bundled: "Bundled (Offline)",
    fw_source_local: "Manual (.hex files)",
    fw_mouse_title: "AttackShark R6 Mouse",
    fw_receiver_title: "8K Receiver",
    fw_current_version: "Current Version",
    fw_target_version: "Target Version",
    fw_update_mouse: "Update Mouse Firmware",
    fw_update_receiver: "Update 8K Receiver Firmware",
    fw_pick_mouse_hex: "Pick Mouse .hex",
    fw_pick_at405_hex: "Pick AT405 (MCU0)",
    fw_pick_820_hex: "Pick 820 RF (MCU1)",
    fw_no_file_selected: "No file selected",
    fw_wired_hint: "Connect the mouse directly via USB cable (PID 0x0021) for mouse DFU.",
    fw_receiver_hint: "Do not unplug the 8K receiver during firmware update.",
    fw_local_receiver_note: "The 8K receiver update requires two .hex files (AT405 + 820 RF).",
    fw_up_to_date: "✓ Up to date",
    fw_reinstall: "Reinstall Firmware",
    fw_checking_hint: "Click \"Check for Updates\" to query the latest versions from the server.",
    fw_progress_title: "DFU Update Progress",
    fw_demo_blocked: "Disable Demo Mode to flash real USB hardware.",

    sys_app_prefs: "Application & Tray Preferences",
    sys_language: "UI Language",
    sys_autostart: "Start with Windows (--minimized)",
    sys_start_minimized: "Start Minimized to Tray",
    sys_minimize_to_tray: "Minimize to Tray on Close",
    sys_battery_poll: "Battery Poll Interval (sec)",
    sys_backup_title: "Profile Backup (JSON)",
    sys_export_json: "Export Profile JSON",
    sys_import_json: "Import & Apply JSON",
    sys_danger_zone: "Reset & Diagnostics",
    sys_reset_profile: "Reset Current Profile",
    sys_factory_reset: "Factory Reset Mouse",
    sys_confirm_action: "Confirm",
    sys_cancel: "Cancel",
    sys_confirm_reset_profile: "Reset all parameters in the active profile?",
    sys_confirm_factory_reset: "Perform a full factory reset of all mouse profiles?",
    sys_settings_path: "Settings File",
};

impl Strings {
    /// Returns the static localization table for `language`.
    #[must_use]
    pub const fn for_lang(language: Language) -> &'static Self {
        match language {
            Language::Ru => &RU_STRINGS,
            Language::En => &EN_STRINGS,
        }
    }

    /// Formats a localized label for a [`ConnectionMode`].
    #[must_use]
    pub const fn connection_label(&self, mode: ConnectionMode) -> &'static str {
        match mode {
            ConnectionMode::Wired => self.conn_wired,
            ConnectionMode::Wireless8K => self.conn_wireless_8k,
            ConnectionMode::Disconnected => self.conn_disconnected,
            ConnectionMode::Mock => self.conn_demo,
        }
    }

    /// Formats `"Профиль N"` / `"Profile N"` for `0..4`.
    #[must_use]
    pub fn profile_label(&self, profile: u8) -> String {
        format!("{} {}", self.profile_word, profile + 1)
    }

    /// Formats an optional firmware version or `"--"`.
    #[must_use]
    pub fn format_fw(&self, fw: Option<FirmwareVersion>) -> String {
        fw.map_or_else(|| "--".to_owned(), |v| v.format_padded())
    }

    /// Formats a localized [`Lod`] preset label.
    #[must_use]
    pub fn lod_label(&self, lod: Lod, language: Language) -> &'static str {
        match (lod, language) {
            (Lod::Mm0_7, Language::Ru) => "0.7 мм",
            (Lod::Mm0_7, Language::En) => "0.7 mm",
            (Lod::Mm1_0, Language::Ru) => "1.0 мм",
            (Lod::Mm1_0, Language::En) => "1.0 mm",
            (Lod::Mm2_0, Language::Ru) => "2.0 мм",
            (Lod::Mm2_0, Language::En) => "2.0 mm",
        }
    }

    /// Formats a sleep timeout in seconds (`0xFFFF` -> Off).
    #[must_use]
    pub fn format_sleep(&self, secs: u16, language: Language) -> String {
        if secs == crate::protocol::commands::SLEEP_TIME_DISABLED {
            return self.sleep_disabled.to_owned();
        }
        if secs < 60 {
            return match language {
                Language::Ru => format!("{secs} сек"),
                Language::En => format!("{secs}s"),
            };
        }
        let mins = secs / 60;
        match language {
            Language::Ru => format!("{mins} мин"),
            Language::En => format!("{mins} min"),
        }
    }

    /// Returns a localized label for a physical [`ButtonId`].
    #[must_use]
    pub const fn button_name(&self, button: ButtonId, language: Language) -> &'static str {
        match (button, language) {
            (ButtonId::Left, Language::Ru) => "Левая кнопка",
            (ButtonId::Left, Language::En) => "Left Click",
            (ButtonId::Right, Language::Ru) => "Правая кнопка",
            (ButtonId::Right, Language::En) => "Right Click",
            (ButtonId::Middle, Language::Ru) => "Средняя (Колесо)",
            (ButtonId::Middle, Language::En) => "Middle Click",
            (ButtonId::Backward, Language::Ru) => "Боковая Назад",
            (ButtonId::Backward, Language::En) => "Side Back",
            (ButtonId::Forward, Language::Ru) => "Боковая Вперёд",
            (ButtonId::Forward, Language::En) => "Side Forward",
            (ButtonId::ScrollUp, Language::Ru) => "Колесо Вверх",
            (ButtonId::ScrollUp, Language::En) => "Scroll Up",
            (ButtonId::ScrollDown, Language::Ru) => "Колесо Вниз",
            (ButtonId::ScrollDown, Language::En) => "Scroll Down",
            (ButtonId::DpiUp, Language::Ru) => "DPI +",
            (ButtonId::DpiUp, Language::En) => "DPI +",
            (ButtonId::DpiDown, Language::Ru) => "DPI −",
            (ButtonId::DpiDown, Language::En) => "DPI −",
            (ButtonId::DpiLoopUp, Language::Ru) => "Цикл DPI +",
            (ButtonId::DpiLoopUp, Language::En) => "DPI Loop +",
            (ButtonId::DpiLoopDown, Language::Ru) => "Цикл DPI −",
            (ButtonId::DpiLoopDown, Language::En) => "DPI Loop −",
        }
    }

    /// Formats a concise localized summary for a [`ButtonAction`].
    #[must_use]
    pub fn action_summary(&self, action: &ButtonAction, language: Language) -> String {
        match action {
            ButtonAction::Disabled => self.act_disabled.to_owned(),
            ButtonAction::MouseButton(code) => mouse_code_name(*code, language).to_owned(),
            ButtonAction::FireClick {
                button,
                count,
                delay_ms,
            } => format!(
                "{} {} ×{count} ({delay_ms} ms)",
                self.act_fire_click,
                mouse_code_name(*button, language)
            ),
            ButtonAction::KeyboardCombo { modifiers, hid_key } => {
                format_combo(*modifiers, *hid_key)
            }
            ButtonAction::MediaKey(code) => format!("Media 0x{code:04X}"),
            ButtonAction::PowerKey(code) => format!("Power 0x{code:02X}"),
            ButtonAction::DpiCycleUp => "DPI Cycle +".to_owned(),
            ButtonAction::DpiCycleDown => "DPI Cycle −".to_owned(),
            ButtonAction::DpiStageUp => "DPI Stage +".to_owned(),
            ButtonAction::DpiStageDown => "DPI Stage −".to_owned(),
            ButtonAction::DpiLock(dpi) => format!("DPI Lock ({dpi})"),
            ButtonAction::ProfileAction(code) => format!("{} #{code}", self.profile_word),
            ButtonAction::BatteryIndicator => self.act_battery.to_owned(),
            ButtonAction::MacroI { macro_id, loops } => {
                format!("{} #{macro_id} ×{loops}", self.act_macro)
            }
            ButtonAction::MacroII(macro_id) => format!("{} #{macro_id} (II)", self.act_macro),
            ButtonAction::MacroIII(macro_id) => format!("{} #{macro_id} (III)", self.act_macro),
            ButtonAction::Raw { function_id, data } => {
                format!("Raw 0x{function_id:02X} ({} B)", data.len())
            }
        }
    }

    /// Formats a localized label for a [`DfuPhase`].
    #[must_use]
    pub const fn dfu_phase_label(&self, phase: DfuPhase, language: Language) -> &'static str {
        match (phase, language) {
            (DfuPhase::Idle, Language::Ru) => "Ожидание",
            (DfuPhase::Idle, Language::En) => "Idle",
            (DfuPhase::Downloading, Language::Ru) => "Загрузка прошивки",
            (DfuPhase::Downloading, Language::En) => "Downloading",
            (DfuPhase::EnteringBootloader, Language::Ru) => "Переход в Bootloader",
            (DfuPhase::EnteringBootloader, Language::En) => "Entering Bootloader",
            (DfuPhase::WaitingBootloaderDevice, Language::Ru) => "Ожидание Bootloader",
            (DfuPhase::WaitingBootloaderDevice, Language::En) => "Waiting Bootloader",
            (DfuPhase::CheckingBootloader, Language::Ru) => "Проверка Bootloader",
            (DfuPhase::CheckingBootloader, Language::En) => "Checking Bootloader",
            (DfuPhase::Erasing, Language::Ru) => "Очистка флеш-памяти",
            (DfuPhase::Erasing, Language::En) => "Erasing Flash",
            (DfuPhase::Programming, Language::Ru) => "Запись прошивки",
            (DfuPhase::Programming, Language::En) => "Programming",
            (DfuPhase::Verifying, Language::Ru) => "Верификация",
            (DfuPhase::Verifying, Language::En) => "Verifying",
            (DfuPhase::Rebooting, Language::Ru) => "Перезапуск MCU",
            (DfuPhase::Rebooting, Language::En) => "Rebooting",
            (DfuPhase::WaitingAppDevice, Language::Ru) => "Ожидание устройства",
            (DfuPhase::WaitingAppDevice, Language::En) => "Waiting Device",
            (DfuPhase::Completed, Language::Ru) => "Завершено",
            (DfuPhase::Completed, Language::En) => "Completed",
            (DfuPhase::Failed, Language::Ru) => "Ошибка",
            (DfuPhase::Failed, Language::En) => "Failed",
        }
    }
}

/// Human-readable mouse button name for codes `1..=5`.
#[must_use]
pub const fn mouse_code_name(code: u8, language: Language) -> &'static str {
    match (code, language) {
        (1, Language::Ru) => "ЛКМ",
        (1, Language::En) => "Left",
        (2, Language::Ru) => "ПКМ",
        (2, Language::En) => "Right",
        (3, Language::Ru) => "СКМ",
        (3, Language::En) => "Middle",
        (4, Language::Ru) => "Назад",
        (4, Language::En) => "Back",
        (5, Language::Ru) => "Вперёд",
        (5, Language::En) => "Forward",
        (_, Language::Ru) => "Кнопка",
        (_, Language::En) => "Button",
    }
}

/// Common USB HID Keyboard Usage IDs and human-readable names.
pub const HID_KEY_CHOICES: &[(u8, &str)] = &[
    (0x04, "A"),
    (0x05, "B"),
    (0x06, "C"),
    (0x07, "D"),
    (0x08, "E"),
    (0x09, "F"),
    (0x0A, "G"),
    (0x0B, "H"),
    (0x0C, "I"),
    (0x0D, "J"),
    (0x0E, "K"),
    (0x0F, "L"),
    (0x10, "M"),
    (0x11, "N"),
    (0x12, "O"),
    (0x13, "P"),
    (0x14, "Q"),
    (0x15, "R"),
    (0x16, "S"),
    (0x17, "T"),
    (0x18, "U"),
    (0x19, "V"),
    (0x1A, "W"),
    (0x1B, "X"),
    (0x1C, "Y"),
    (0x1D, "Z"),
    (0x1E, "1"),
    (0x1F, "2"),
    (0x20, "3"),
    (0x21, "4"),
    (0x22, "5"),
    (0x23, "6"),
    (0x24, "7"),
    (0x25, "8"),
    (0x26, "9"),
    (0x27, "0"),
    (0x28, "Enter"),
    (0x29, "Esc"),
    (0x2A, "Backspace"),
    (0x2B, "Tab"),
    (0x2C, "Space"),
    (0x3A, "F1"),
    (0x3B, "F2"),
    (0x3C, "F3"),
    (0x3D, "F4"),
    (0x3E, "F5"),
    (0x3F, "F6"),
    (0x40, "F7"),
    (0x41, "F8"),
    (0x42, "F9"),
    (0x43, "F10"),
    (0x44, "F11"),
    (0x45, "F12"),
    (0x49, "Insert"),
    (0x4A, "Home"),
    (0x4B, "Page Up"),
    (0x4C, "Delete"),
    (0x4D, "End"),
    (0x4E, "Page Down"),
    (0x4F, "Right Arrow"),
    (0x50, "Left Arrow"),
    (0x51, "Down Arrow"),
    (0x52, "Up Arrow"),
];

/// Returns a display name for a USB HID keyboard usage byte.
#[must_use]
pub fn hid_key_name(hid_key: u8) -> String {
    HID_KEY_CHOICES
        .iter()
        .find(|(code, _)| *code == hid_key)
        .map_or_else(
            || format!("0x{hid_key:02X}"),
            |(_, name)| (*name).to_owned(),
        )
}

/// Formats a modifier bitmask + HID key into a readable shortcut string (e.g., `"Ctrl + C"`).
#[must_use]
pub fn format_combo(modifiers: u8, hid_key: u8) -> String {
    let mut parts = Vec::new();
    if modifiers & 0x01 != 0 {
        parts.push("Ctrl".to_owned());
    }
    if modifiers & 0x02 != 0 {
        parts.push("Shift".to_owned());
    }
    if modifiers & 0x04 != 0 {
        parts.push("Alt".to_owned());
    }
    if modifiers & 0x08 != 0 {
        parts.push("Win".to_owned());
    }
    if hid_key != 0 || parts.is_empty() {
        parts.push(hid_key_name(hid_key));
    }
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ru_and_en_tables_have_non_empty_strings_and_parity() {
        let ru = Strings::for_lang(Language::Ru);
        let en = Strings::for_lang(Language::En);

        let ru_fields = [
            ru.app_title,
            ru.tab_dashboard,
            ru.tab_performance,
            ru.tab_buttons,
            ru.tab_macros,
            ru.tab_firmware,
            ru.tab_system,
            ru.device_overview,
            ru.dongle_fw,
            ru.mouse_sleeping_banner,
            ru.mouse_asleep_short,
            ru.dpi_stages_title,
            ru.button_editor,
            ru.macro_editor_title,
            ru.fw_check_online,
            ru.fw_source_online,
            ru.fw_source_local,
            ru.fw_receiver_title,
            ru.fw_receiver_hint,
            ru.fw_local_receiver_note,
            ru.fw_up_to_date,
            ru.fw_reinstall,
            ru.fw_checking_hint,
            ru.sys_app_prefs,
        ];
        let en_fields = [
            en.app_title,
            en.tab_dashboard,
            en.tab_performance,
            en.tab_buttons,
            en.tab_macros,
            en.tab_firmware,
            en.tab_system,
            en.device_overview,
            en.dongle_fw,
            en.mouse_sleeping_banner,
            en.mouse_asleep_short,
            en.dpi_stages_title,
            en.button_editor,
            en.macro_editor_title,
            en.fw_check_online,
            en.fw_source_online,
            en.fw_source_local,
            en.fw_receiver_title,
            en.fw_receiver_hint,
            en.fw_local_receiver_note,
            en.fw_up_to_date,
            en.fw_reinstall,
            en.fw_checking_hint,
            en.sys_app_prefs,
        ];

        for (r, e) in ru_fields.iter().zip(en_fields.iter()) {
            assert!(!r.trim().is_empty());
            assert!(!e.trim().is_empty());
        }
        assert_ne!(ru.tab_dashboard, en.tab_dashboard);
        assert_ne!(ru.tab_firmware, en.tab_firmware);
        assert_eq!(ru.profile_label(0), "Профиль 1");
        assert_eq!(en.profile_label(0), "Profile 1");
    }

    #[test]
    fn combo_and_action_summary_formatting() {
        assert_eq!(format_combo(0x01 | 0x02, 0x06), "Ctrl + Shift + C");
        assert_eq!(hid_key_name(0x28), "Enter");
        let en = Strings::for_lang(Language::En);
        assert_eq!(
            en.action_summary(
                &ButtonAction::KeyboardCombo {
                    modifiers: 0x01,
                    hid_key: 0x06
                },
                Language::En
            ),
            "Ctrl + C"
        );
    }
}
