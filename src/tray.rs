//! Windows system tray integration, dynamic battery icon renderer, and context menu.
//!
//! Renders a crisp `32x32` RGBA battery badge directly in memory (zero runtime asset
//! decoding overhead), formats localized RU/EN Win32 tooltips safely bounded to
//! `120` characters, and manages menu/click events via [`TrayController`].

use std::sync::{Arc, Mutex, Once, mpsc};

use thiserror::Error;
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::Language;
use crate::protocol::commands::{BatteryStatus, ConnectionMode, MAX_PROFILES};

/// Width and height in pixels of the generated RGBA tray icon badge.
pub const TRAY_ICON_SIZE: u32 = 32;

const MAX_TOOLTIP_CHARS: usize = 120;

const BG_COLOR: [u8; 4] = [0x14, 0x17, 0x1F, 0xFF];
const TRACK_COLOR: [u8; 4] = [0x26, 0x2B, 0x38, 0xFF];
const TEXT_COLOR: [u8; 4] = [0xF8, 0xFA, 0xFC, 0xFF];
const SLATE_ACCENT: [u8; 4] = [100, 116, 139, 255];
const EMERALD_ACCENT: [u8; 4] = [34, 197, 94, 255];
const AMBER_ACCENT: [u8; 4] = [245, 158, 11, 255];
const CRIMSON_ACCENT: [u8; 4] = [239, 68, 68, 255];
const CHARGING_BOLT_COLOR: [u8; 4] = [250, 204, 21, 255];

const BAR_X: usize = 3;
const BAR_Y: usize = 26;
const BAR_WIDTH: usize = 26;
const BAR_HEIGHT: usize = 2;

const GLYPH_Y: usize = 6;
const GLYPH_SCALE: usize = 2;
const BOLT_Y: usize = 8;

/// 4x7 bitmap rows for digits `0..=9` (MSB on left).
const DIGITS_4X7: [[u8; 7]; 10] = [
    [0b0110, 0b1001, 0b1001, 0b1001, 0b1001, 0b1001, 0b0110], // 0
    [0b0010, 0b0110, 0b1010, 0b0010, 0b0010, 0b0010, 0b1111], // 1
    [0b0110, 0b1001, 0b0001, 0b0010, 0b0100, 0b1000, 0b1111], // 2
    [0b1110, 0b0001, 0b0001, 0b0110, 0b0001, 0b0001, 0b1110], // 3
    [0b1001, 0b1001, 0b1001, 0b1111, 0b0001, 0b0001, 0b0001], // 4
    [0b1111, 0b1000, 0b1110, 0b0001, 0b0001, 0b1001, 0b0110], // 5
    [0b0110, 0b1000, 0b1000, 0b1110, 0b1001, 0b1001, 0b0110], // 6
    [0b1111, 0b0001, 0b0010, 0b0100, 0b0100, 0b0100, 0b0100], // 7
    [0b0110, 0b1001, 0b1001, 0b0110, 0b1001, 0b1001, 0b0110], // 8
    [0b0110, 0b1001, 0b1001, 0b0111, 0b0001, 0b0001, 0b0110], // 9
];

const DASH_4X7: [u8; 7] = [0b0000, 0b0000, 0b0000, 0b1111, 0b0000, 0b0000, 0b0000];

const COMPACT_ONE_2X7: [u8; 7] = [0b01, 0b11, 0b01, 0b01, 0b01, 0b01, 0b01];
const COMPACT_ZERO_3X7: [u8; 7] = [0b111, 0b101, 0b101, 0b101, 0b101, 0b101, 0b111];

/// 6x10 charging lightning bolt bitmap (1x resolution for crisp diagonal edges).
#[allow(clippy::unreadable_literal)]
const BOLT_6X10: [u8; 10] = [
    0b000111, 0b001110, 0b011100, 0b111110, 0b111111, 0b011111, 0b001110, 0b011100, 0b111000,
    0b110000,
];

/// Errors returned while rendering tray icons or managing the system tray menu.
#[derive(Debug, Error)]
pub enum TrayError {
    /// Invalid RGBA dimensions or OS icon creation failure.
    #[error("tray icon image error: {0}")]
    Icon(#[from] tray_icon::BadIcon),

    /// Native system tray creation or update failure.
    #[error("system tray error: {0}")]
    Tray(#[from] tray_icon::Error),

    /// Context menu construction or mutation failure.
    #[error("tray menu error: {0}")]
    Menu(#[from] tray_icon::menu::Error),
}

/// Returns the semantic RGBA accent color for a battery level and connection state.
///
/// - Disconnected or unknown (`None`): slate `[100, 116, 139, 255]`
/// - `>= 50%`: emerald green `[34, 197, 94, 255]`
/// - `20..=49%`: amber `[245, 158, 11, 255]`
/// - `< 20%`: crimson red `[239, 68, 68, 255]`
#[must_use]
pub const fn battery_accent_color(percent: Option<u8>, connected: bool) -> [u8; 4] {
    if !connected {
        return SLATE_ACCENT;
    }
    match percent {
        None => SLATE_ACCENT,
        Some(50..) => EMERALD_ACCENT,
        Some(20..=49) => AMBER_ACCENT,
        Some(0..=19) => CRIMSON_ACCENT,
    }
}

/// Renders a `32x32` RGBA battery status badge (`32 * 32 * 4 = 4096` bytes).
///
/// Features a `#14171F` rounded dark badge, a crisp 2px bottom fill bar in the
/// semantic accent color, pixel-art bitmap digits (`0..=99`, compact `100`, or
/// `"--"` when disconnected/unknown), and an amber-yellow charging bolt when
/// `is_charging && connected`.
#[must_use]
pub fn render_battery_rgba(percent: Option<u8>, is_charging: bool, connected: bool) -> Vec<u8> {
    let size = TRAY_ICON_SIZE as usize;
    let mut buf = vec![0u8; size * size * 4];

    for y in 0..size {
        for x in 0..size {
            if is_inside_rounded_badge(x, y) {
                set_pixel(&mut buf, x, y, BG_COLOR);
            }
        }
    }

    let clamped = if connected {
        percent.map(|p| p.min(100))
    } else {
        None
    };
    let accent = battery_accent_color(clamped, connected);
    let show_bolt = is_charging && connected;

    fill_rect(&mut buf, BAR_X, BAR_Y, BAR_WIDTH, BAR_HEIGHT, TRACK_COLOR);
    if let Some(pct) = clamped {
        let fill_w = if pct == 0 {
            0
        } else {
            ((usize::from(pct) * BAR_WIDTH) + 50)
                .div_euclid(100)
                .clamp(1, BAR_WIDTH)
        };
        fill_rect(&mut buf, BAR_X, BAR_Y, fill_w, BAR_HEIGHT, accent);
    }

    match clamped {
        None => {
            let x0 = if show_bolt { 3 } else { 7 };
            draw_bitmap(
                &mut buf,
                &DASH_4X7,
                4,
                x0,
                GLYPH_Y,
                GLYPH_SCALE,
                SLATE_ACCENT,
            );
            draw_bitmap(
                &mut buf,
                &DASH_4X7,
                4,
                x0 + 10,
                GLYPH_Y,
                GLYPH_SCALE,
                SLATE_ACCENT,
            );
            if show_bolt {
                draw_bitmap(&mut buf, &BOLT_6X10, 6, 23, BOLT_Y, 1, CHARGING_BOLT_COLOR);
            }
        }
        Some(100) => {
            let x0 = if show_bolt { 2 } else { 6 };
            draw_bitmap(
                &mut buf,
                &COMPACT_ONE_2X7,
                2,
                x0,
                GLYPH_Y,
                GLYPH_SCALE,
                TEXT_COLOR,
            );
            draw_bitmap(
                &mut buf,
                &COMPACT_ZERO_3X7,
                3,
                x0 + 6,
                GLYPH_Y,
                GLYPH_SCALE,
                TEXT_COLOR,
            );
            draw_bitmap(
                &mut buf,
                &COMPACT_ZERO_3X7,
                3,
                x0 + 14,
                GLYPH_Y,
                GLYPH_SCALE,
                TEXT_COLOR,
            );
            if show_bolt {
                draw_bitmap(&mut buf, &BOLT_6X10, 6, 24, BOLT_Y, 1, CHARGING_BOLT_COLOR);
            }
        }
        Some(pct) if pct < 10 => {
            let x0 = if show_bolt { 8 } else { 12 };
            draw_bitmap(
                &mut buf,
                &DIGITS_4X7[usize::from(pct)],
                4,
                x0,
                GLYPH_Y,
                GLYPH_SCALE,
                TEXT_COLOR,
            );
            if show_bolt {
                draw_bitmap(&mut buf, &BOLT_6X10, 6, 18, BOLT_Y, 1, CHARGING_BOLT_COLOR);
            }
        }
        Some(pct) => {
            let tens = usize::from(pct / 10);
            let ones = usize::from(pct % 10);
            let x0 = if show_bolt { 3 } else { 7 };
            draw_bitmap(
                &mut buf,
                &DIGITS_4X7[tens],
                4,
                x0,
                GLYPH_Y,
                GLYPH_SCALE,
                TEXT_COLOR,
            );
            draw_bitmap(
                &mut buf,
                &DIGITS_4X7[ones],
                4,
                x0 + 10,
                GLYPH_Y,
                GLYPH_SCALE,
                TEXT_COLOR,
            );
            if show_bolt {
                draw_bitmap(&mut buf, &BOLT_6X10, 6, 23, BOLT_Y, 1, CHARGING_BOLT_COLOR);
            }
        }
    }

    buf
}

/// Builds a native [`tray_icon::Icon`] from the dynamically rendered battery badge.
pub fn create_battery_icon(
    percent: Option<u8>,
    is_charging: bool,
    connected: bool,
) -> Result<tray_icon::Icon, TrayError> {
    let rgba = render_battery_rgba(percent, is_charging, connected);
    Ok(tray_icon::Icon::from_rgba(
        rgba,
        TRAY_ICON_SIZE,
        TRAY_ICON_SIZE,
    )?)
}

fn is_inside_rounded_badge(x: usize, y: usize) -> bool {
    let dx = if x < 4 {
        4 - x
    } else if x >= 28 {
        x - 27
    } else {
        0
    };
    let dy = if y < 4 {
        4 - y
    } else if y >= 28 {
        y - 27
    } else {
        0
    };
    dx * dx + dy * dy <= 19
}

fn set_pixel(buf: &mut [u8], x: usize, y: usize, color: [u8; 4]) {
    let size = TRAY_ICON_SIZE as usize;
    if x < size && y < size {
        let idx = (y * size + x) * 4;
        buf[idx..idx + 4].copy_from_slice(&color);
    }
}

fn fill_rect(buf: &mut [u8], x0: usize, y0: usize, w: usize, h: usize, color: [u8; 4]) {
    for y in y0..y0.saturating_add(h) {
        for x in x0..x0.saturating_add(w) {
            set_pixel(buf, x, y, color);
        }
    }
}

fn draw_bitmap(
    buf: &mut [u8],
    rows: &[u8],
    width: usize,
    x0: usize,
    y0: usize,
    scale: usize,
    color: [u8; 4],
) {
    for (row_idx, &bits) in rows.iter().enumerate() {
        for col in 0..width {
            let mask = 1u8 << (width - 1 - col);
            if bits & mask != 0 {
                fill_rect(
                    buf,
                    x0 + col * scale,
                    y0 + row_idx * scale,
                    scale,
                    scale,
                    color,
                );
            }
        }
    }
}

/// Snapshot of application and device state reflected in the system tray UI.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayStateSnapshot {
    /// Active UI and tray localization language.
    pub language: Language,
    /// Current device connection mode.
    pub connection_mode: ConnectionMode,
    /// Latest reported mouse battery status.
    pub battery: Option<BatteryStatus>,
    /// Active X/main DPI value if connected and known.
    pub active_dpi: Option<u16>,
    /// Active USB/wireless polling rate in Hertz if connected and known.
    pub polling_rate_hz: Option<u16>,
    /// Active onboard profile index (`0..=3`).
    pub active_profile: u8,
    /// Whether closing the main window minimizes to the system tray.
    pub minimize_to_tray: bool,
    /// Whether Windows startup autostart is enabled.
    pub autostart: bool,
}

struct TrayLabels {
    status_prefix: &'static str,
    disconnected: &'static str,
    open_settings: &'static str,
    firmware_update: &'static str,
    refresh_battery: &'static str,
    profile_submenu: &'static str,
    profile_items: [&'static str; MAX_PROFILES as usize],
    minimize_to_tray: &'static str,
    autostart: &'static str,
    exit: &'static str,
}

const RU_LABELS: TrayLabels = TrayLabels {
    status_prefix: "Статус",
    disconnected: "Не подключена",
    open_settings: "Открыть настройки",
    firmware_update: "Обновление ПО (DFU)",
    refresh_battery: "Обновить заряд",
    profile_submenu: "Профиль",
    profile_items: ["Профиль 1", "Профиль 2", "Профиль 3", "Профиль 4"],
    minimize_to_tray: "Сворачивать в трей",
    autostart: "Автозапуск (в трее)",
    exit: "Выход",
};

const EN_LABELS: TrayLabels = TrayLabels {
    status_prefix: "Status",
    disconnected: "Disconnected",
    open_settings: "Open Settings",
    firmware_update: "Firmware Update (OTA/DFU)",
    refresh_battery: "Refresh Battery",
    profile_submenu: "Profile",
    profile_items: ["Profile 1", "Profile 2", "Profile 3", "Profile 4"],
    minimize_to_tray: "Minimize to Tray",
    autostart: "Start with Windows (Tray)",
    exit: "Exit",
};

const fn labels_for(language: Language) -> &'static TrayLabels {
    match language {
        Language::Ru => &RU_LABELS,
        Language::En => &EN_LABELS,
    }
}

const fn is_connected(mode: ConnectionMode) -> bool {
    !matches!(mode, ConnectionMode::Disconnected)
}

const fn mode_label(mode: ConnectionMode, language: Language) -> &'static str {
    match (mode, language) {
        (ConnectionMode::Wired, Language::Ru) => "Провод",
        (ConnectionMode::Wired, Language::En) => "Wired",
        (ConnectionMode::Wireless8K, Language::Ru) => "8K Ресивер",
        (ConnectionMode::Wireless8K, Language::En) => "8K Receiver",
        (ConnectionMode::Mock, Language::Ru) => "Демо",
        (ConnectionMode::Mock, Language::En) => "Demo",
        (ConnectionMode::Disconnected, Language::Ru) => RU_LABELS.disconnected,
        (ConnectionMode::Disconnected, Language::En) => EN_LABELS.disconnected,
    }
}

fn icon_params(snapshot: &TrayStateSnapshot) -> (Option<u8>, bool, bool) {
    let connected = is_connected(snapshot.connection_mode);
    if !connected {
        return (None, false, false);
    }
    let percent = snapshot.battery.map(|b| b.percent.min(100));
    let is_charging = snapshot.battery.is_some_and(|b| b.is_charging);
    (percent, is_charging, true)
}

fn format_battery_summary(battery: Option<BatteryStatus>) -> String {
    match battery {
        Some(batt) => {
            let bolt = if batt.is_charging { " ⚡" } else { "" };
            format!("{}%{}", batt.percent.min(100), bolt)
        }
        None => "--%".to_owned(),
    }
}

fn format_connection_summary(snapshot: &TrayStateSnapshot) -> String {
    let mode = mode_label(snapshot.connection_mode, snapshot.language);
    if !is_connected(snapshot.connection_mode) {
        return mode.to_owned();
    }
    format!("{} ({mode})", format_battery_summary(snapshot.battery))
}

fn format_status_header(snapshot: &TrayStateSnapshot) -> String {
    let labels = labels_for(snapshot.language);
    format!(
        "{}: {}",
        labels.status_prefix,
        format_connection_summary(snapshot)
    )
}

fn truncate_tooltip(text: &str) -> String {
    text.chars().take(MAX_TOOLTIP_CHARS).collect()
}

/// Formats a localized RU/EN tooltip string bounded to `<= 120` characters for Win32 `NOTIFYICONDATAW`.
#[must_use]
pub fn format_tray_tooltip(snapshot: &TrayStateSnapshot) -> String {
    let summary = format_connection_summary(snapshot);
    let mut parts = vec![format!("AttackShark R6 — {summary}")];

    if is_connected(snapshot.connection_mode) {
        if let Some(dpi) = snapshot.active_dpi {
            parts.push(format!("{dpi} DPI"));
        }
        if let Some(hz) = snapshot.polling_rate_hz {
            parts.push(format!("{hz} Hz"));
        }
    }

    truncate_tooltip(&parts.join(" | "))
}

const fn normalized_profile(profile: u8) -> u8 {
    if profile < MAX_PROFILES { profile } else { 0 }
}

/// User actions emitted by the system tray icon or its context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Restore and focus the main application window.
    OpenWindow,
    /// Trigger an immediate battery telemetry poll.
    RefreshBattery,
    /// Switch the active onboard mouse profile (`0..=3`).
    SelectProfile(u8),
    /// Toggle minimizing to the system tray when closing the main window.
    ToggleMinimizeToTray,
    /// Toggle Windows startup registration.
    ToggleAutostart,
    /// Open the firmware OTA/DFU updater view.
    OpenFirmwareUpdate,
    /// Terminate the application completely.
    Exit,
}

struct TrayWakeupSink {
    menu_tx: mpsc::Sender<MenuEvent>,
    tray_tx: mpsc::Sender<TrayIconEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct TrayWakeupHub {
    sink: Mutex<Option<TrayWakeupSink>>,
}

impl TrayWakeupHub {
    const fn new() -> Self {
        Self {
            sink: Mutex::new(None),
        }
    }

    fn install(
        &self,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> (mpsc::Receiver<MenuEvent>, mpsc::Receiver<TrayIconEvent>) {
        let (menu_tx, menu_rx) = mpsc::channel();
        let (tray_tx, tray_rx) = mpsc::channel();
        let mut guard = self
            .sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(TrayWakeupSink {
            menu_tx,
            tray_tx,
            wake: Arc::new(wake),
        });
        (menu_rx, tray_rx)
    }

    fn clear(&self) {
        let mut guard = self
            .sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = None;
    }

    fn dispatch_menu(&self, event: MenuEvent) {
        let wake = {
            let guard = self
                .sink
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().and_then(|sink| {
                sink.menu_tx
                    .send(event)
                    .ok()
                    .map(|()| Arc::clone(&sink.wake))
            })
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    fn dispatch_tray(&self, event: TrayIconEvent) {
        let wake = {
            let guard = self
                .sink
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().and_then(|sink| {
                sink.tray_tx
                    .send(event)
                    .ok()
                    .map(|()| Arc::clone(&sink.wake))
            })
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}

static TRAY_WAKEUP_HUB: TrayWakeupHub = TrayWakeupHub::new();
static TRAY_HANDLERS_INSTALLED: Once = Once::new();

/// Stateful controller owning the native [`TrayIcon`] and its localized [`Menu`].
pub struct TrayController {
    tray_icon: TrayIcon,
    status_item: MenuItem,
    open_item: MenuItem,
    fw_item: MenuItem,
    refresh_item: MenuItem,
    profile_submenu: Submenu,
    profile_items: [CheckMenuItem; MAX_PROFILES as usize],
    minimize_item: CheckMenuItem,
    autostart_item: CheckMenuItem,
    exit_item: MenuItem,
    last_snapshot: TrayStateSnapshot,
    menu_rx: Option<mpsc::Receiver<MenuEvent>>,
    tray_rx: Option<mpsc::Receiver<TrayIconEvent>>,
}

impl Drop for TrayController {
    fn drop(&mut self) {
        if self.menu_rx.is_some() || self.tray_rx.is_some() {
            TRAY_WAKEUP_HUB.clear();
        }
    }
}

impl TrayController {
    /// Creates and registers the native system tray icon and context menu for `initial` state.
    pub fn new(initial: &TrayStateSnapshot) -> Result<Self, TrayError> {
        let labels = labels_for(initial.language);
        let active_profile = normalized_profile(initial.active_profile);

        let status_item = MenuItem::new(format_status_header(initial), false, None);
        let open_item = MenuItem::new(labels.open_settings, true, None);
        let fw_item = MenuItem::new(labels.firmware_update, true, None);
        let refresh_item = MenuItem::new(labels.refresh_battery, true, None);

        let profile_items: [CheckMenuItem; MAX_PROFILES as usize] = std::array::from_fn(|idx| {
            CheckMenuItem::new(
                labels.profile_items[idx],
                true,
                idx as u8 == active_profile,
                None,
            )
        });
        let profile_refs: [&dyn tray_icon::menu::IsMenuItem; MAX_PROFILES as usize] = [
            &profile_items[0],
            &profile_items[1],
            &profile_items[2],
            &profile_items[3],
        ];
        let profile_submenu = Submenu::with_items(labels.profile_submenu, true, &profile_refs)?;

        let minimize_item = CheckMenuItem::new(
            labels.minimize_to_tray,
            true,
            initial.minimize_to_tray,
            None,
        );
        let autostart_item = CheckMenuItem::new(labels.autostart, true, initial.autostart, None);
        let exit_item = MenuItem::new(labels.exit, true, None);

        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();
        let sep3 = PredefinedMenuItem::separator();

        let menu = Menu::with_items(&[
            &status_item,
            &sep1,
            &open_item,
            &fw_item,
            &refresh_item,
            &profile_submenu,
            &sep2,
            &minimize_item,
            &autostart_item,
            &sep3,
            &exit_item,
        ])?;

        let (percent, is_charging, connected) = icon_params(initial);
        let icon = create_battery_icon(percent, is_charging, connected)?;
        let tooltip = format_tray_tooltip(initial);

        let tray_icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .with_tooltip(tooltip)
            .with_icon(icon)
            .build()?;

        Ok(Self {
            tray_icon,
            status_item,
            open_item,
            fw_item,
            refresh_item,
            profile_submenu,
            profile_items,
            minimize_item,
            autostart_item,
            exit_item,
            last_snapshot: initial.clone(),
            menu_rx: None,
            tray_rx: None,
        })
    }

    /// Routes tray icon and context menu events to an internal channel and calls
    /// `wake` immediately when an event arrives, eliminating timer polling.
    pub fn install_event_wakeup(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let (menu_rx, tray_rx) = TRAY_WAKEUP_HUB.install(wake);
        self.menu_rx = Some(menu_rx);
        self.tray_rx = Some(tray_rx);

        TRAY_HANDLERS_INSTALLED.call_once(|| {
            MenuEvent::set_event_handler(Some(|event| {
                TRAY_WAKEUP_HUB.dispatch_menu(event);
            }));
            TrayIconEvent::set_event_handler(Some(|event| {
                TRAY_WAKEUP_HUB.dispatch_tray(event);
            }));
        });

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            TRAY_WAKEUP_HUB.dispatch_menu(event);
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            TRAY_WAKEUP_HUB.dispatch_tray(event);
        }
    }

    /// Updates the tray icon, tooltip, and menu state only if `snapshot` differs from the last applied state.
    pub fn update(&mut self, snapshot: &TrayStateSnapshot) -> Result<(), TrayError> {
        if snapshot == &self.last_snapshot {
            return Ok(());
        }

        if icon_params(snapshot) != icon_params(&self.last_snapshot) {
            let (percent, is_charging, connected) = icon_params(snapshot);
            let icon = create_battery_icon(percent, is_charging, connected)?;
            self.tray_icon.set_icon(Some(icon))?;
        }

        let new_tooltip = format_tray_tooltip(snapshot);
        if new_tooltip != format_tray_tooltip(&self.last_snapshot) {
            self.tray_icon.set_tooltip(Some(new_tooltip))?;
        }

        let new_header = format_status_header(snapshot);
        if new_header != format_status_header(&self.last_snapshot) {
            self.status_item.set_text(new_header);
        }

        if snapshot.language != self.last_snapshot.language {
            let labels = labels_for(snapshot.language);
            self.open_item.set_text(labels.open_settings);
            self.fw_item.set_text(labels.firmware_update);
            self.refresh_item.set_text(labels.refresh_battery);
            self.profile_submenu.set_text(labels.profile_submenu);
            for (item, label) in self.profile_items.iter().zip(labels.profile_items) {
                item.set_text(label);
            }
            self.minimize_item.set_text(labels.minimize_to_tray);
            self.autostart_item.set_text(labels.autostart);
            self.exit_item.set_text(labels.exit);
        }

        let active_profile = normalized_profile(snapshot.active_profile);
        if active_profile != normalized_profile(self.last_snapshot.active_profile) {
            for (idx, item) in self.profile_items.iter().enumerate() {
                item.set_checked(idx as u8 == active_profile);
            }
        }

        if snapshot.minimize_to_tray != self.last_snapshot.minimize_to_tray {
            self.minimize_item.set_checked(snapshot.minimize_to_tray);
        }

        if snapshot.autostart != self.last_snapshot.autostart {
            self.autostart_item.set_checked(snapshot.autostart);
        }

        self.last_snapshot = snapshot.clone();
        Ok(())
    }

    /// Polls pending tray menu and tray icon click events without blocking.
    #[must_use]
    pub fn poll_action(&self) -> Option<TrayAction> {
        if let Some(rx) = self.menu_rx.as_ref() {
            while let Ok(event) = rx.try_recv() {
                if let Some(action) = self.map_menu_id(&event.id) {
                    return Some(action);
                }
            }
        } else {
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if let Some(action) = self.map_menu_id(&event.id) {
                    return Some(action);
                }
            }
        }

        if let Some(rx) = self.tray_rx.as_ref() {
            while let Ok(event) = rx.try_recv() {
                if let Some(action) = self.map_tray_event(&event) {
                    return Some(action);
                }
            }
        } else {
            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if let Some(action) = self.map_tray_event(&event) {
                    return Some(action);
                }
            }
        }

        None
    }

    fn map_tray_event(&self, event: &TrayIconEvent) -> Option<TrayAction> {
        if event.id() != self.tray_icon.id() {
            return None;
        }
        match event {
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
            | TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => Some(TrayAction::OpenWindow),
            _ => None,
        }
    }

    /// Returns the most recently applied [`TrayStateSnapshot`].
    #[must_use]
    pub fn last_snapshot(&self) -> &TrayStateSnapshot {
        &self.last_snapshot
    }

    fn map_menu_id(&self, id: &MenuId) -> Option<TrayAction> {
        if id == self.open_item.id() {
            return Some(TrayAction::OpenWindow);
        }
        if id == self.fw_item.id() {
            return Some(TrayAction::OpenFirmwareUpdate);
        }
        if id == self.refresh_item.id() {
            return Some(TrayAction::RefreshBattery);
        }
        if id == self.minimize_item.id() {
            // Keep native checkmark synchronized with committed snapshot until `update` runs.
            self.minimize_item
                .set_checked(self.last_snapshot.minimize_to_tray);
            return Some(TrayAction::ToggleMinimizeToTray);
        }
        if id == self.autostart_item.id() {
            self.autostart_item
                .set_checked(self.last_snapshot.autostart);
            return Some(TrayAction::ToggleAutostart);
        }
        if id == self.exit_item.id() {
            return Some(TrayAction::Exit);
        }

        let active_profile = normalized_profile(self.last_snapshot.active_profile);
        for (idx, item) in self.profile_items.iter().enumerate() {
            if id == item.id() {
                item.set_checked(idx as u8 == active_profile);
                return Some(TrayAction::SelectProfile(idx as u8));
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_rgba_pixel(rgba: &[u8], expected: [u8; 4]) -> bool {
        rgba.as_chunks::<4>().0.contains(&expected)
    }

    #[test]
    fn battery_accent_color_covers_all_thresholds() {
        assert_eq!(battery_accent_color(None, false), SLATE_ACCENT);
        assert_eq!(battery_accent_color(Some(90), false), SLATE_ACCENT);
        assert_eq!(battery_accent_color(None, true), SLATE_ACCENT);
        assert_eq!(battery_accent_color(Some(50), true), EMERALD_ACCENT);
        assert_eq!(battery_accent_color(Some(100), true), EMERALD_ACCENT);
        assert_eq!(battery_accent_color(Some(49), true), AMBER_ACCENT);
        assert_eq!(battery_accent_color(Some(20), true), AMBER_ACCENT);
        assert_eq!(battery_accent_color(Some(19), true), CRIMSON_ACCENT);
        assert_eq!(battery_accent_color(Some(0), true), CRIMSON_ACCENT);
    }

    #[test]
    fn render_battery_rgba_has_expected_dimensions_and_state_colors() {
        let expected_len = (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize;

        let high = render_battery_rgba(Some(85), false, true);
        let medium = render_battery_rgba(Some(35), false, true);
        let low = render_battery_rgba(Some(10), false, true);
        let single_charging = render_battery_rgba(Some(5), true, true);
        let charging = render_battery_rgba(Some(85), true, true);
        let full = render_battery_rgba(Some(100), false, true);
        let full_charging = render_battery_rgba(Some(100), true, true);
        let disconnected = render_battery_rgba(Some(85), true, false);

        for buf in [
            &high,
            &medium,
            &low,
            &single_charging,
            &charging,
            &full,
            &full_charging,
            &disconnected,
        ] {
            assert_eq!(buf.len(), expected_len);
            // Rounded top-left corner pixel is transparent, center badge uses BG_COLOR.
            assert_eq!(&buf[0..4], &[0, 0, 0, 0]);
            assert!(contains_rgba_pixel(buf, BG_COLOR));
        }

        assert!(contains_rgba_pixel(&high, EMERALD_ACCENT));
        assert!(!contains_rgba_pixel(&high, CHARGING_BOLT_COLOR));

        assert!(contains_rgba_pixel(&medium, AMBER_ACCENT));
        assert!(!contains_rgba_pixel(&medium, EMERALD_ACCENT));

        assert!(contains_rgba_pixel(&low, CRIMSON_ACCENT));
        assert!(!contains_rgba_pixel(&low, AMBER_ACCENT));

        assert!(contains_rgba_pixel(&single_charging, CRIMSON_ACCENT));
        assert!(contains_rgba_pixel(&single_charging, CHARGING_BOLT_COLOR));

        assert!(contains_rgba_pixel(&charging, EMERALD_ACCENT));
        assert!(contains_rgba_pixel(&charging, CHARGING_BOLT_COLOR));

        assert!(contains_rgba_pixel(&full, EMERALD_ACCENT));
        assert!(!contains_rgba_pixel(&full, CHARGING_BOLT_COLOR));
        assert!(contains_rgba_pixel(&full_charging, CHARGING_BOLT_COLOR));

        assert!(contains_rgba_pixel(&disconnected, SLATE_ACCENT));
        assert!(!contains_rgba_pixel(&disconnected, CHARGING_BOLT_COLOR));
        assert!(!contains_rgba_pixel(&disconnected, EMERALD_ACCENT));

        assert_ne!(high, charging);
        assert_ne!(high, medium);
        assert_ne!(medium, low);
        assert_ne!(low, disconnected);
    }

    #[test]
    fn create_battery_icon_builds_valid_native_icon() {
        assert!(create_battery_icon(Some(85), true, true).is_ok());
        assert!(create_battery_icon(Some(100), false, true).is_ok());
        assert!(create_battery_icon(None, false, false).is_ok());
    }

    #[test]
    fn format_tray_tooltip_formats_ru_en_and_truncates_to_120_chars() {
        let ru_wireless = TrayStateSnapshot {
            language: Language::Ru,
            connection_mode: ConnectionMode::Wireless8K,
            battery: Some(BatteryStatus {
                is_charging: true,
                percent: 85,
            }),
            active_dpi: Some(1600),
            polling_rate_hz: Some(4000),
            active_profile: 0,
            minimize_to_tray: true,
            autostart: false,
        };
        let tip_ru = format_tray_tooltip(&ru_wireless);
        assert_eq!(
            tip_ru,
            "AttackShark R6 — 85% ⚡ (8K Ресивер) | 1600 DPI | 4000 Hz"
        );
        assert!(tip_ru.chars().count() <= MAX_TOOLTIP_CHARS);

        let ru_disconnected = TrayStateSnapshot {
            language: Language::Ru,
            connection_mode: ConnectionMode::Disconnected,
            ..TrayStateSnapshot::default()
        };
        assert_eq!(
            format_tray_tooltip(&ru_disconnected),
            "AttackShark R6 — Не подключена"
        );

        let en_wired = TrayStateSnapshot {
            language: Language::En,
            connection_mode: ConnectionMode::Wired,
            battery: Some(BatteryStatus {
                is_charging: false,
                percent: 62,
            }),
            active_dpi: Some(800),
            polling_rate_hz: Some(1000),
            ..TrayStateSnapshot::default()
        };
        let tip_en = format_tray_tooltip(&en_wired);
        assert_eq!(tip_en, "AttackShark R6 — 62% (Wired) | 800 DPI | 1000 Hz");
        assert!(tip_en.chars().count() <= MAX_TOOLTIP_CHARS);

        let en_disconnected = TrayStateSnapshot {
            language: Language::En,
            connection_mode: ConnectionMode::Disconnected,
            ..TrayStateSnapshot::default()
        };
        assert_eq!(
            format_tray_tooltip(&en_disconnected),
            "AttackShark R6 — Disconnected"
        );

        let long_utf8 = "Заряд ⚡ ".repeat(30);
        let truncated = truncate_tooltip(&long_utf8);
        assert_eq!(truncated.chars().count(), MAX_TOOLTIP_CHARS);
    }

    #[test]
    fn tray_wakeup_hub_routes_and_reinstalls_across_clear() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tray_icon::TrayIconId;

        let hub = TrayWakeupHub::new();
        let wakes_1 = Arc::new(AtomicUsize::new(0));
        let wakes_1_cb = Arc::clone(&wakes_1);
        let (menu_rx_1, tray_rx_1) = hub.install(move || {
            wakes_1_cb.fetch_add(1, Ordering::SeqCst);
        });

        hub.dispatch_menu(MenuEvent {
            id: MenuId::new("open"),
        });
        hub.dispatch_tray(TrayIconEvent::Click {
            id: TrayIconId::new("tray"),
            position: tray_icon::dpi::PhysicalPosition::new(0.0, 0.0),
            rect: tray_icon::Rect::default(),
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
        });

        assert_eq!(wakes_1.load(Ordering::SeqCst), 2);
        assert_eq!(menu_rx_1.try_recv().unwrap().id.as_ref(), "open");
        assert!(tray_rx_1.try_recv().is_ok());

        // Clearing releases the first sink; subsequent events don't wake sink 1.
        hub.clear();
        hub.dispatch_menu(MenuEvent {
            id: MenuId::new("ignored"),
        });
        assert_eq!(wakes_1.load(Ordering::SeqCst), 2);
        assert!(menu_rx_1.try_recv().is_err());

        // Re-installing (e.g. after eframe recovery) routes to the new sink.
        let wakes_2 = Arc::new(AtomicUsize::new(0));
        let wakes_2_cb = Arc::clone(&wakes_2);
        let (menu_rx_2, _tray_rx_2) = hub.install(move || {
            wakes_2_cb.fetch_add(1, Ordering::SeqCst);
        });

        hub.dispatch_menu(MenuEvent {
            id: MenuId::new("exit"),
        });
        assert_eq!(wakes_1.load(Ordering::SeqCst), 2);
        assert_eq!(wakes_2.load(Ordering::SeqCst), 1);
        assert_eq!(menu_rx_2.try_recv().unwrap().id.as_ref(), "exit");
    }
}
