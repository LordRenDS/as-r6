//! Stateful AttackShark R6 device communication, retry state machine, and state manager.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::commands::{
    self, BatteryStatus, ButtonAction, ButtonId, ConnectedDeviceIds, ConnectionMode, DpiStage,
    FirmwareVersion, Lod, MACRO_GET_CHUNK_MAX, MACRO_SET_CHUNK_MAX, MAX_MACRO_SLOTS, MacroEvent,
    PollingRate,
};
use super::{
    DEFAULT_DELAY_MS, HidDeviceSummary, HidTransport, MAX_BUSY_POLLS, MAX_OUTER_RETRIES,
    PID_R6_DONGLE_8K, PID_R6_WIRED, ProtocolError, REPORT_LEN, RealHidTransport, STATUS_ALT_OK,
    STATUS_OK, TARGET_DONGLE_MCU0, TARGET_DONGLE_RF_MCU1, TARGET_MOUSE,
};

/// Maximum quick busy-wait polls during single-attempt wake/battery probes.
const FAST_PROBE_BUSY_POLLS: usize = 3;

/// Complete configuration and telemetry snapshot for an AttackShark R6 mouse
/// and (when wireless) its 8K receiver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseState {
    /// Active connection mode (`Wired`, `Wireless8K`, `Disconnected`, or `Mock`).
    pub connection_mode: ConnectionMode,
    /// Whether the wireless mouse is currently asleep while the 8K dongle remains connected.
    #[serde(default)]
    pub mouse_asleep: bool,
    /// Currently selected onboard profile (`0..=3`).
    pub active_profile: u8,
    /// Mouse MCU firmware version (`dev_id = 2`).
    pub mouse_fw_version: Option<FirmwareVersion>,
    /// 8K Dongle AT405 MCU0 firmware version (`dev_id = 0`).
    pub dongle_fw_version: Option<FirmwareVersion>,
    /// 8K Dongle 820 RF MCU1 firmware version (`dev_id = 1`).
    pub dongle_rf_fw_version: Option<FirmwareVersion>,
    /// Latest battery charge status (`is_charging`, `percent`).
    pub battery: Option<BatteryStatus>,
    /// Active polling rate for the current profile.
    pub polling_rate: PollingRate,
    /// Currently active DPI stage index (`0..dpi_stages.len()`).
    pub active_dpi_stage: u8,
    /// Configured DPI stages (up to 6) with X/Y values and RGB indicator colors.
    pub dpi_stages: Vec<DpiStage>,
    /// Whether X and Y DPI values are configured independently.
    pub dpi_xy_independent: bool,
    /// Lift-off distance preset.
    pub lod: Lod,
    /// Button click debounce time in milliseconds.
    pub debounce_ms: u8,
    /// Wireless sleep timeout in seconds (`0xFFFF` = disabled).
    pub sleep_secs: u16,
    /// Angle snapping enable flag.
    pub angle_snap: bool,
    /// MotionSync enable flag.
    pub motion_sync: bool,
    /// Ripple control enable flag.
    pub ripple_control: bool,
    /// Sensor motion wake-up enable flag.
    pub sensor_move_wakeup: bool,
    /// Sensor tracking mode byte.
    pub tracking_mode: u8,
    /// 8K Dongle status LED enable flag.
    pub dongle_led: bool,
    /// Button bindings keyed by `ButtonId`.
    pub buttons: BTreeMap<ButtonId, ButtonAction>,
}

impl Default for MouseState {
    fn default() -> Self {
        let mut buttons = BTreeMap::new();
        buttons.insert(ButtonId::Left, ButtonAction::MouseButton(1));
        buttons.insert(ButtonId::Right, ButtonAction::MouseButton(2));
        buttons.insert(ButtonId::Middle, ButtonAction::MouseButton(3));
        buttons.insert(ButtonId::Backward, ButtonAction::MouseButton(4));
        buttons.insert(ButtonId::Forward, ButtonAction::MouseButton(5));
        buttons.insert(ButtonId::DpiLoopUp, ButtonAction::DpiCycleUp);

        Self {
            connection_mode: ConnectionMode::Disconnected,
            mouse_asleep: false,
            active_profile: 0,
            mouse_fw_version: None,
            dongle_fw_version: None,
            dongle_rf_fw_version: None,
            battery: None,
            polling_rate: PollingRate::Hz1000,
            active_dpi_stage: 1,
            dpi_stages: vec![
                DpiStage {
                    x: 400,
                    y: 400,
                    color: [0xFF, 0x3B, 0x30],
                },
                DpiStage {
                    x: 800,
                    y: 800,
                    color: [0x00, 0xA8, 0xFF],
                },
                DpiStage {
                    x: 1600,
                    y: 1600,
                    color: [0x34, 0xC7, 0x59],
                },
                DpiStage {
                    x: 3200,
                    y: 3200,
                    color: [0xAF, 0x52, 0xDE],
                },
            ],
            dpi_xy_independent: false,
            lod: Lod::Mm1_0,
            debounce_ms: 4,
            sleep_secs: 60,
            angle_snap: false,
            motion_sync: true,
            ripple_control: false,
            sensor_move_wakeup: false,
            tracking_mode: 0,
            dongle_led: true,
            buttons,
        }
    }
}

impl MouseState {
    /// Returns `true` when the mouse itself is connected and awake enough to accept commands.
    #[must_use]
    pub const fn is_mouse_reachable(&self) -> bool {
        !matches!(self.connection_mode, ConnectionMode::Disconnected) && !self.mouse_asleep
    }
}

/// High-level AttackShark R6 device session wrapping any `HidTransport`.
pub struct R6Device<T: HidTransport> {
    transport: T,
    delay_ms: u64,
}

impl<T: HidTransport> R6Device<T> {
    /// Creates a new `R6Device` using the default 30 ms protocol inter-packet delay.
    #[must_use]
    pub fn new(transport: T) -> Self {
        Self::with_delay_ms(transport, DEFAULT_DELAY_MS)
    }

    /// Creates a new `R6Device` with a custom inter-packet delay in milliseconds
    /// (pass `0` for zero-sleep unit tests).
    #[must_use]
    pub fn with_delay_ms(transport: T, delay_ms: u64) -> Self {
        Self {
            transport,
            delay_ms,
        }
    }

    /// Returns a shared reference to the underlying `HidTransport`.
    #[must_use]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Returns a mutable reference to the underlying `HidTransport`.
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Consumes this `R6Device` and returns the underlying `HidTransport`.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.transport
    }

    /// Executes one HID request/response exchange using the R6 retry state machine:
    ///
    /// - Outer loop retries up to `MAX_OUTER_RETRIES` (5) times.
    /// - Sends `req`, waits `delay_ms`, reads response.
    /// - If `resp[1] == STATUS_OK` (`0xA1`), returns `Ok(resp)`.
    /// - If `resp[1] < 0xA1` (device busy), polls `get_feature_report` up to
    ///   `MAX_BUSY_POLLS` (30) times waiting `delay_ms` between reads.
    /// - If `resp[1] > 0xA1` (command/CRC error) or busy polls are exhausted,
    ///   resends `req` in the outer loop.
    pub fn exchange_with_retry(
        &mut self,
        req: &[u8; REPORT_LEN],
        delay_ms: u64,
    ) -> Result<[u8; REPORT_LEN], ProtocolError> {
        exchange_hid_with_retry(
            &mut self.transport,
            req,
            delay_ms,
            delay_ms,
            false,
            &sleep_if_nonzero,
        )
    }

    fn exchange(&mut self, req: &[u8; REPORT_LEN]) -> Result<[u8; REPORT_LEN], ProtocolError> {
        self.exchange_with_retry(req, self.delay_ms)
    }

    fn send_ok(&mut self, req: [u8; REPORT_LEN]) -> Result<(), ProtocolError> {
        self.exchange(&req)?;
        Ok(())
    }

    fn query_profile_bool(
        &mut self,
        builder: fn(u8) -> Result<[u8; REPORT_LEN], ProtocolError>,
        profile: u8,
    ) -> Result<bool, ProtocolError> {
        let req = builder(profile)?;
        let resp = self.exchange(&req)?;
        Ok(commands::parse_profile_bool(&resp))
    }

    fn set_profile_bool(
        &mut self,
        builder: fn(u8, bool) -> Result<[u8; REPORT_LEN], ProtocolError>,
        profile: u8,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        self.send_ok(builder(profile, enabled)?)
    }

    // -----------------------------------------------------------------------
    // System / Identity / Battery / Profiles
    // -----------------------------------------------------------------------

    /// Reads the mouse battery status (`is_charging`, `percent`).
    pub fn get_battery(&mut self) -> Result<BatteryStatus, ProtocolError> {
        let resp = self.exchange(&commands::build_get_battery())?;
        Ok(commands::parse_battery(&resp))
    }

    /// Probes whether the mouse is awake using a single fast exchange without outer retries.
    pub fn probe_mouse_awake(&mut self) -> Result<(), ProtocolError> {
        exchange_hid_once(
            &mut self.transport,
            &commands::build_get_firmware_version(TARGET_MOUSE),
            self.delay_ms,
            &sleep_if_nonzero,
        )?;
        Ok(())
    }

    /// Reads mouse battery status using a single fast exchange without outer retries.
    pub fn probe_battery_fast(&mut self) -> Result<BatteryStatus, ProtocolError> {
        let resp = exchange_hid_once(
            &mut self.transport,
            &commands::build_get_battery(),
            self.delay_ms,
            &sleep_if_nonzero,
        )?;
        Ok(commands::parse_battery(&resp))
    }

    /// Reads the mouse MCU firmware version (`target = 2`).
    pub fn get_mouse_fw_version(&mut self) -> Result<FirmwareVersion, ProtocolError> {
        let resp = self.exchange(&commands::build_get_firmware_version(TARGET_MOUSE))?;
        Ok(commands::parse_firmware_version(&resp))
    }

    /// Reads the 8K dongle AT405 MCU0 firmware version (`target = 0`).
    pub fn get_dongle_fw_version(&mut self) -> Result<FirmwareVersion, ProtocolError> {
        let resp = self.exchange(&commands::build_get_firmware_version(TARGET_DONGLE_MCU0))?;
        Ok(commands::parse_firmware_version(&resp))
    }

    /// Reads the 8K dongle 820 RF MCU1 firmware version (`target = 1`).
    pub fn get_dongle_rf_fw_version(&mut self) -> Result<FirmwareVersion, ProtocolError> {
        let resp = self.exchange(&commands::build_get_firmware_version(TARGET_DONGLE_RF_MCU1))?;
        Ok(commands::parse_firmware_version(&resp))
    }

    /// Queries the connected wireless mouse VID/PID through the 8K dongle.
    pub fn get_connected_device_ids(&mut self) -> Result<ConnectedDeviceIds, ProtocolError> {
        let resp = self.exchange(&commands::build_get_connected_device_ids())?;
        Ok(commands::parse_connected_device_ids(&resp))
    }

    /// Reads the active onboard profile index (`0..=3`).
    pub fn get_active_profile(&mut self) -> Result<u8, ProtocolError> {
        let resp = self.exchange(&commands::build_get_profile())?;
        commands::parse_profile(&resp)
    }

    /// Switches the active onboard profile (`0..=3`).
    pub fn set_active_profile(&mut self, profile: u8) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_profile(profile)?)
    }

    /// Resets a single profile (`0..=3`) back to factory defaults.
    pub fn reset_profile(&mut self, profile: u8) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_reset_profile(profile)?)
    }

    /// Performs a full mouse factory reset.
    pub fn factory_reset(&mut self) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_factory_reset())
    }

    /// Reads the wireless sleep timeout in seconds (`0xFFFF` = disabled).
    pub fn get_sleep_time(&mut self, profile: u8) -> Result<u16, ProtocolError> {
        let resp = self.exchange(&commands::build_get_sleep_time(profile)?)?;
        Ok(commands::parse_sleep_time(&resp))
    }

    /// Sets the wireless sleep timeout in seconds (`0xFFFF` = disabled).
    pub fn set_sleep_time(&mut self, profile: u8, secs: u16) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_sleep_time(profile, secs)?)
    }

    /// Reads the button debounce time in milliseconds.
    pub fn get_debounce_time(&mut self, profile: u8) -> Result<u8, ProtocolError> {
        let resp = self.exchange(&commands::build_get_debounce_time(profile)?)?;
        Ok(commands::parse_profile_u8(&resp))
    }

    /// Sets the button debounce time in milliseconds.
    pub fn set_debounce_time(&mut self, profile: u8, ms: u8) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_debounce_time(profile, ms)?)
    }

    /// Triggers or updates 2.4G wireless pairing status on the 8K dongle.
    pub fn set_pair_status(&mut self, status: u8) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_pair_status(status))
    }

    /// Reads the current 2.4G wireless pairing status from the 8K dongle.
    pub fn get_pair_status(&mut self) -> Result<u8, ProtocolError> {
        let resp = self.exchange(&commands::build_get_pair_status())?;
        Ok(commands::parse_pair_status(&resp))
    }

    // -----------------------------------------------------------------------
    // Performance / DPI / Sensor Flags / Dongle LED
    // -----------------------------------------------------------------------

    /// Reads the polling rate for `profile`.
    pub fn get_polling_rate(&mut self, profile: u8) -> Result<PollingRate, ProtocolError> {
        let resp = self.exchange(&commands::build_get_polling_rate(profile)?)?;
        commands::parse_polling_rate(&resp)
    }

    /// Sets the polling rate for `profile`.
    pub fn set_polling_rate(
        &mut self,
        profile: u8,
        rate: PollingRate,
    ) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_polling_rate(profile, rate)?)
    }

    /// Reads the active DPI stage index (`0..5`) for `profile`.
    pub fn get_active_dpi_stage(&mut self, profile: u8) -> Result<u8, ProtocolError> {
        let resp = self.exchange(&commands::build_get_active_dpi_stage(profile)?)?;
        commands::parse_active_dpi_stage(&resp)
    }

    /// Sets the active DPI stage index (`0..5`) for `profile`.
    pub fn set_active_dpi_stage(&mut self, profile: u8, stage: u8) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_active_dpi_stage(profile, stage)?)
    }

    /// Reads all configured DPI stages and merges their RGB indicator colors.
    pub fn get_dpi_stages(&mut self, profile: u8) -> Result<Vec<DpiStage>, ProtocolError> {
        let stages_resp = self.exchange(&commands::build_get_dpi_stages(profile)?)?;
        let xy_list = commands::parse_dpi_stages(&stages_resp);
        let colors_resp = self.exchange(&commands::build_get_dpi_colors(profile)?)?;
        let colors = commands::parse_dpi_colors(&colors_resp);

        Ok(xy_list
            .into_iter()
            .enumerate()
            .map(|(i, (x, y))| DpiStage {
                x,
                y,
                color: colors[i],
            })
            .collect())
    }

    /// Writes DPI stage X/Y values and their corresponding RGB indicator colors.
    pub fn set_dpi_stages(
        &mut self,
        profile: u8,
        stages: &[DpiStage],
    ) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_dpi_stages(profile, stages)?)?;
        let colors: Vec<[u8; 3]> = stages.iter().map(|s| s.color).collect();
        self.send_ok(commands::build_set_dpi_colors(profile, &colors)?)
    }

    /// Reads whether DPI X/Y axes are edited independently.
    pub fn get_dpi_xy_independent(&mut self, profile: u8) -> Result<bool, ProtocolError> {
        self.query_profile_bool(commands::build_get_dpi_xy_independent, profile)
    }

    /// Sets whether DPI X/Y axes are edited independently.
    pub fn set_dpi_xy_independent(
        &mut self,
        profile: u8,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        self.set_profile_bool(commands::build_set_dpi_xy_independent, profile, enabled)
    }

    /// Reads the lift-off distance (LOD) preset.
    pub fn get_lod(&mut self, profile: u8) -> Result<Lod, ProtocolError> {
        let resp = self.exchange(&commands::build_get_lod(profile)?)?;
        commands::parse_lod(&resp)
    }

    /// Sets the lift-off distance (LOD) preset.
    pub fn set_lod(&mut self, profile: u8, lod: Lod) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_lod(profile, lod)?)
    }

    /// Reads Angle Snap state.
    pub fn get_angle_snap(&mut self, profile: u8) -> Result<bool, ProtocolError> {
        self.query_profile_bool(commands::build_get_angle_snap, profile)
    }

    /// Sets Angle Snap state.
    pub fn set_angle_snap(&mut self, profile: u8, enabled: bool) -> Result<(), ProtocolError> {
        self.set_profile_bool(commands::build_set_angle_snap, profile, enabled)
    }

    /// Reads MotionSync state.
    pub fn get_motion_sync(&mut self, profile: u8) -> Result<bool, ProtocolError> {
        self.query_profile_bool(commands::build_get_motion_sync, profile)
    }

    /// Sets MotionSync state.
    pub fn set_motion_sync(&mut self, profile: u8, enabled: bool) -> Result<(), ProtocolError> {
        self.set_profile_bool(commands::build_set_motion_sync, profile, enabled)
    }

    /// Reads Ripple Control state.
    pub fn get_ripple_control(&mut self, profile: u8) -> Result<bool, ProtocolError> {
        self.query_profile_bool(commands::build_get_ripple_control, profile)
    }

    /// Sets Ripple Control state.
    pub fn set_ripple_control(&mut self, profile: u8, enabled: bool) -> Result<(), ProtocolError> {
        self.set_profile_bool(commands::build_set_ripple_control, profile, enabled)
    }

    /// Reads Sensor Move Wakeup state.
    pub fn get_sensor_move_wakeup(&mut self, profile: u8) -> Result<bool, ProtocolError> {
        self.query_profile_bool(commands::build_get_sensor_move_wakeup, profile)
    }

    /// Sets Sensor Move Wakeup state.
    pub fn set_sensor_move_wakeup(
        &mut self,
        profile: u8,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        self.set_profile_bool(commands::build_set_sensor_move_wakeup, profile, enabled)
    }

    /// Reads sensor tracking mode byte.
    pub fn get_tracking_mode(&mut self, profile: u8) -> Result<u8, ProtocolError> {
        let resp = self.exchange(&commands::build_get_tracking_mode(profile)?)?;
        Ok(commands::parse_profile_u8(&resp))
    }

    /// Sets sensor tracking mode byte.
    pub fn set_tracking_mode(&mut self, profile: u8, mode: u8) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_tracking_mode(profile, mode)?)
    }

    /// Reads 8K dongle status LED state (`target = 0`).
    pub fn get_dongle_led(&mut self, profile: u8) -> Result<bool, ProtocolError> {
        self.query_profile_bool(commands::build_get_dongle_led, profile)
    }

    /// Sets 8K dongle status LED state (`target = 0`).
    pub fn set_dongle_led(&mut self, profile: u8, enabled: bool) -> Result<(), ProtocolError> {
        self.set_profile_bool(commands::build_set_dongle_led, profile, enabled)
    }

    // -----------------------------------------------------------------------
    // Buttons
    // -----------------------------------------------------------------------

    /// Reads the assigned action for `button` in `profile`.
    pub fn get_button(
        &mut self,
        profile: u8,
        button: ButtonId,
    ) -> Result<ButtonAction, ProtocolError> {
        let resp = self.exchange(&commands::build_get_button(profile, button)?)?;
        commands::parse_button_action(&resp)
    }

    /// Sets the assigned action for `button` in `profile`.
    pub fn set_button(
        &mut self,
        profile: u8,
        button: ButtonId,
        action: &ButtonAction,
    ) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_set_button(profile, button, action)?)
    }

    // -----------------------------------------------------------------------
    // Macros
    // -----------------------------------------------------------------------

    /// Scans macro slots `1..=29` and returns `(macro_id, byte_size)` for all existing macros.
    pub fn get_existing_macros(&mut self) -> Result<Vec<(u16, u32)>, ProtocolError> {
        let mut found = Vec::new();
        for macro_id in 1..=MAX_MACRO_SLOTS {
            let resp = self.exchange(&commands::build_get_exist_macro_info(macro_id))?;
            let size = commands::parse_macro_data_size(&resp);
            if size > 0 {
                found.push((macro_id, size));
            }
        }
        Ok(found)
    }

    /// Encodes `events`, allocates `macro_id` capacity, and uploads chunks of up to 51 bytes.
    pub fn upload_macro(
        &mut self,
        macro_id: u16,
        events: &[MacroEvent],
    ) -> Result<(), ProtocolError> {
        let encoded = commands::encode_macro_events(events);
        let total_size = u32::try_from(encoded.len()).map_err(|_| {
            ProtocolError::InvalidArgument("macro binary exceeds u32 length".to_owned())
        })?;
        self.send_ok(commands::build_allocate_macro_data_size(
            macro_id, total_size,
        ))?;

        for (chunk_idx, chunk) in encoded.chunks(MACRO_SET_CHUNK_MAX).enumerate() {
            let offset = (chunk_idx * MACRO_SET_CHUNK_MAX) as u32;
            self.send_ok(commands::build_set_macro_data(macro_id, offset, chunk)?)?;
        }
        Ok(())
    }

    /// Downloads raw macro bytes for `macro_id` in 50-byte chunks and decodes `MacroEvent`s.
    pub fn download_macro(&mut self, macro_id: u16) -> Result<Vec<MacroEvent>, ProtocolError> {
        let size_resp = self.exchange(&commands::build_get_macro_data_size(macro_id))?;
        let total_size = commands::parse_macro_data_size(&size_resp) as usize;
        if total_size == 0 {
            return Ok(Vec::new());
        }

        let mut raw = Vec::with_capacity(total_size);
        let mut offset = 0usize;
        while offset < total_size {
            let chunk_len = (total_size - offset).min(MACRO_GET_CHUNK_MAX);
            let req = commands::build_get_macro_data(macro_id, offset as u32, chunk_len as u8)?;
            let resp = self.exchange(&req)?;
            let slice = commands::parse_macro_data_chunk(&resp, chunk_len)?;
            raw.extend_from_slice(slice);
            offset += chunk_len;
        }

        commands::decode_macro_events(&raw)
    }

    /// Deletes macro `macro_id` from onboard mouse flash.
    pub fn delete_macro(&mut self, macro_id: u16) -> Result<(), ProtocolError> {
        self.send_ok(commands::build_delete_macro(macro_id))
    }

    // -----------------------------------------------------------------------
    // Full State Hydration
    // -----------------------------------------------------------------------

    /// Reads the complete `MouseState` for the currently active profile.
    ///
    /// When `mode == ConnectionMode::Disconnected`, returns dongle-only telemetry
    /// (`dongle_fw_version`, `dongle_rf_fw_version`, `dongle_led`).
    /// When `mode == ConnectionMode::Wireless8K`, reads dongle telemetry first and
    /// performs a single fast wake probe (`probe_mouse_awake`) so a sleeping mouse
    /// returns immediately with `mouse_asleep = true` and `battery = None`.
    /// During full mouse hydration, non-fatal `CommandFailed` / `InvalidResponse`
    /// errors fall back cleanly to `MouseState::default()`, while `Hid` transport
    /// errors propagate immediately.
    pub fn read_full_state(&mut self, mode: ConnectionMode) -> Result<MouseState, ProtocolError> {
        let defaults = MouseState::default();

        if mode == ConnectionMode::Disconnected {
            let dongle_fw_version = self.get_dongle_fw_version().ok();
            let dongle_rf_fw_version = self.get_dongle_rf_fw_version().ok();
            let dongle_led = self.get_dongle_led(0).unwrap_or(false);
            return Ok(MouseState {
                connection_mode: ConnectionMode::Disconnected,
                mouse_asleep: false,
                dongle_fw_version,
                dongle_rf_fw_version,
                dongle_led,
                ..defaults
            });
        }

        let (mut dongle_fw_version, mut dongle_rf_fw_version, mut dongle_led) =
            if mode == ConnectionMode::Wireless8K {
                let fw0 = resilient_read(self.get_dongle_fw_version().map(Some), None)?;
                let fw1 = resilient_read(self.get_dongle_rf_fw_version().map(Some), None)?;
                let led = resilient_read(self.get_dongle_led(0), true)?;
                match self.probe_mouse_awake() {
                    Ok(()) => (fw0, fw1, led),
                    Err(ProtocolError::DeviceBusyTimeout { .. }) => {
                        return Ok(MouseState {
                            connection_mode: ConnectionMode::Wireless8K,
                            mouse_asleep: true,
                            dongle_fw_version: fw0,
                            dongle_rf_fw_version: fw1,
                            dongle_led: led,
                            battery: None,
                            ..defaults
                        });
                    }
                    Err(err) => return Err(err),
                }
            } else {
                (None, None, false)
            };

        let active_profile = resilient_read(self.get_active_profile(), defaults.active_profile)?;
        let mouse_fw_version = resilient_read(self.get_mouse_fw_version().map(Some), None)?;

        match mode {
            ConnectionMode::Wireless8K => {
                dongle_led = resilient_read(self.get_dongle_led(active_profile), dongle_led)?;
            }
            ConnectionMode::Mock => {
                dongle_fw_version = resilient_read(self.get_dongle_fw_version().map(Some), None)?;
                dongle_rf_fw_version =
                    resilient_read(self.get_dongle_rf_fw_version().map(Some), None)?;
                dongle_led = resilient_read(self.get_dongle_led(active_profile), true)?;
            }
            ConnectionMode::Wired | ConnectionMode::Disconnected => {}
        }

        let initial_battery = resilient_read(self.get_battery().map(Some), None)?;
        let polling_rate =
            resilient_read(self.get_polling_rate(active_profile), defaults.polling_rate)?;
        let active_dpi_stage = resilient_read(
            self.get_active_dpi_stage(active_profile),
            defaults.active_dpi_stage,
        )?;
        let dpi_stages = resilient_read(self.get_dpi_stages(active_profile), defaults.dpi_stages)?;
        let dpi_xy_independent = resilient_read(
            self.get_dpi_xy_independent(active_profile),
            defaults.dpi_xy_independent,
        )?;
        let lod = resilient_read(self.get_lod(active_profile), defaults.lod)?;
        let debounce_ms =
            resilient_read(self.get_debounce_time(active_profile), defaults.debounce_ms)?;
        let sleep_secs = resilient_read(self.get_sleep_time(active_profile), defaults.sleep_secs)?;
        let angle_snap = resilient_read(self.get_angle_snap(active_profile), defaults.angle_snap)?;
        let motion_sync =
            resilient_read(self.get_motion_sync(active_profile), defaults.motion_sync)?;
        let ripple_control = resilient_read(
            self.get_ripple_control(active_profile),
            defaults.ripple_control,
        )?;
        let sensor_move_wakeup = false;
        let tracking_mode = resilient_read(
            self.get_tracking_mode(active_profile),
            defaults.tracking_mode,
        )?;

        let mut buttons = BTreeMap::new();
        for button in ButtonId::R6_SUPPORTED {
            let action = resilient_read(
                self.get_button(active_profile, button),
                ButtonAction::Disabled,
            )?;
            buttons.insert(button, action);
        }

        // Re-read battery after the full state burst so a freshly sampled reading
        // replaces any cached post-wake value returned by the initial warm-up query.
        let battery = resilient_read(self.get_battery().map(Some), initial_battery)?;

        Ok(MouseState {
            connection_mode: mode,
            mouse_asleep: false,
            active_profile,
            mouse_fw_version,
            dongle_fw_version,
            dongle_rf_fw_version,
            battery,
            polling_rate,
            active_dpi_stage,
            dpi_stages,
            dpi_xy_independent,
            lod,
            debounce_ms,
            sleep_secs,
            angle_snap,
            motion_sync,
            ripple_control,
            sensor_move_wakeup,
            tracking_mode,
            dongle_led,
            buttons,
        })
    }
}

/// High-level discovery and orchestration helper for AttackShark R6 devices.
pub struct R6DeviceManager;

impl R6DeviceManager {
    /// Enumerates matching AttackShark R6 HID interfaces on the system.
    pub fn find_devices() -> Result<Vec<HidDeviceSummary>, ProtocolError> {
        RealHidTransport::enumerate_devices()
    }

    /// Connects to the wired mouse (`0x0021`) if present, otherwise to the 8K
    /// receiver (`0x0022`), returning `ConnectionMode::Wireless8K` directly
    /// whenever the 8K dongle is plugged in.
    pub fn connect() -> Result<(R6Device<RealHidTransport>, ConnectionMode), ProtocolError> {
        if let Ok(wired) = RealHidTransport::open_pid(PID_R6_WIRED) {
            return Ok((R6Device::new(wired), ConnectionMode::Wired));
        }

        if let Ok(dongle) = RealHidTransport::open_pid(PID_R6_DONGLE_8K) {
            return Ok((R6Device::new(dongle), ConnectionMode::Wireless8K));
        }

        Err(ProtocolError::DeviceNotFound)
    }

    /// Probes the 8K dongle via `GetDevicePID` to check whether a paired mouse
    /// is awake and reachable (`Wireless8K`) or asleep/unpaired (`Disconnected`).
    pub fn determine_dongle_connection_mode<T: HidTransport>(
        device: &mut R6Device<T>,
    ) -> ConnectionMode {
        match device.get_connected_device_ids() {
            Ok(ids) if ids.pid != 0 => ConnectionMode::Wireless8K,
            _ => ConnectionMode::Disconnected,
        }
    }

    /// Loads the full `MouseState` from an active `R6Device`.
    pub fn load_state<T: HidTransport>(
        device: &mut R6Device<T>,
        mode: ConnectionMode,
    ) -> Result<MouseState, ProtocolError> {
        device.read_full_state(mode)
    }

    /// Switches the active profile and reloads the resulting `MouseState`.
    pub fn switch_profile_and_reload<T: HidTransport>(
        device: &mut R6Device<T>,
        mode: ConnectionMode,
        profile: u8,
    ) -> Result<MouseState, ProtocolError> {
        device.set_active_profile(profile)?;
        device.read_full_state(mode)
    }

    /// Applies a polling rate change and updates `state` on success.
    pub fn apply_polling_rate<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        rate: PollingRate,
    ) -> Result<(), ProtocolError> {
        device.set_polling_rate(state.active_profile, rate)?;
        state.polling_rate = rate;
        Ok(())
    }

    /// Applies DPI stages/colors and updates `state` on success.
    pub fn apply_dpi_stages<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        stages: Vec<DpiStage>,
    ) -> Result<(), ProtocolError> {
        device.set_dpi_stages(state.active_profile, &stages)?;
        state.dpi_stages = stages;
        Ok(())
    }

    /// Applies active DPI stage selection and updates `state` on success.
    pub fn apply_active_dpi_stage<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        stage: u8,
    ) -> Result<(), ProtocolError> {
        device.set_active_dpi_stage(state.active_profile, stage)?;
        state.active_dpi_stage = stage;
        Ok(())
    }

    /// Applies DPI X/Y independence toggle and updates `state` on success.
    pub fn apply_dpi_xy_independent<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        device.set_dpi_xy_independent(state.active_profile, enabled)?;
        state.dpi_xy_independent = enabled;
        Ok(())
    }

    /// Applies lift-off distance preset and updates `state` on success.
    pub fn apply_lod<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        lod: Lod,
    ) -> Result<(), ProtocolError> {
        device.set_lod(state.active_profile, lod)?;
        state.lod = lod;
        Ok(())
    }

    /// Applies debounce time in milliseconds and updates `state` on success.
    pub fn apply_debounce_time<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        ms: u8,
    ) -> Result<(), ProtocolError> {
        device.set_debounce_time(state.active_profile, ms)?;
        state.debounce_ms = ms;
        Ok(())
    }

    /// Applies sleep timeout in seconds and updates `state` on success.
    pub fn apply_sleep_time<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        secs: u16,
    ) -> Result<(), ProtocolError> {
        device.set_sleep_time(state.active_profile, secs)?;
        state.sleep_secs = secs;
        Ok(())
    }

    /// Applies Angle Snap flag and updates `state` on success.
    pub fn apply_angle_snap<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        device.set_angle_snap(state.active_profile, enabled)?;
        state.angle_snap = enabled;
        Ok(())
    }

    /// Applies MotionSync flag and updates `state` on success.
    pub fn apply_motion_sync<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        device.set_motion_sync(state.active_profile, enabled)?;
        state.motion_sync = enabled;
        Ok(())
    }

    /// Applies Ripple Control flag and updates `state` on success.
    pub fn apply_ripple_control<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        device.set_ripple_control(state.active_profile, enabled)?;
        state.ripple_control = enabled;
        Ok(())
    }

    /// Applies Sensor Move Wakeup flag and updates `state` on success.
    pub fn apply_sensor_move_wakeup<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        device.set_sensor_move_wakeup(state.active_profile, enabled)?;
        state.sensor_move_wakeup = enabled;
        Ok(())
    }

    /// Applies sensor tracking mode byte and updates `state` on success.
    pub fn apply_tracking_mode<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        mode: u8,
    ) -> Result<(), ProtocolError> {
        device.set_tracking_mode(state.active_profile, mode)?;
        state.tracking_mode = mode;
        Ok(())
    }

    /// Applies 8K dongle LED toggle and updates `state` on success.
    pub fn apply_dongle_led<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        enabled: bool,
    ) -> Result<(), ProtocolError> {
        device.set_dongle_led(state.active_profile, enabled)?;
        state.dongle_led = enabled;
        Ok(())
    }

    /// Applies a single button binding and updates `state` on success.
    pub fn apply_button<T: HidTransport>(
        device: &mut R6Device<T>,
        state: &mut MouseState,
        button: ButtonId,
        action: ButtonAction,
    ) -> Result<(), ProtocolError> {
        device.set_button(state.active_profile, button, &action)?;
        state.buttons.insert(button, action);
        Ok(())
    }

    /// Uploads a macro event sequence to `macro_id`.
    pub fn upload_macro<T: HidTransport>(
        device: &mut R6Device<T>,
        macro_id: u16,
        events: &[MacroEvent],
    ) -> Result<(), ProtocolError> {
        device.upload_macro(macro_id, events)
    }

    /// Downloads and decodes a macro event sequence from `macro_id`.
    pub fn download_macro<T: HidTransport>(
        device: &mut R6Device<T>,
        macro_id: u16,
    ) -> Result<Vec<MacroEvent>, ProtocolError> {
        device.download_macro(macro_id)
    }
}

fn resilient_read<V>(res: Result<V, ProtocolError>, fallback: V) -> Result<V, ProtocolError> {
    match res {
        Ok(val) => Ok(val),
        Err(ProtocolError::Hid(e)) => Err(ProtocolError::Hid(e)),
        Err(_) => Ok(fallback),
    }
}

/// Single-attempt HID request/response exchange with up to 3 quick busy checks (~90-120 ms).
pub fn exchange_hid_once<T: HidTransport + ?Sized>(
    transport: &mut T,
    req: &[u8; REPORT_LEN],
    delay_ms: u64,
    sleep_fn: &dyn Fn(u64),
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    exchange_hid_core(
        transport,
        req,
        1,
        FAST_PROBE_BUSY_POLLS,
        delay_ms,
        delay_ms,
        false,
        sleep_fn,
    )
}

/// Shared HID request/response exchange with busy-polling and outer resend retries.
///
/// Used by both normal configuration sessions (`accept_alt_ok = false`) and DFU
/// bootloader sessions (`accept_alt_ok = true`, accepting both `STATUS_OK` `0xA1`
/// and `STATUS_ALT_OK` `0x02`).
pub fn exchange_hid_with_retry<T: HidTransport + ?Sized>(
    transport: &mut T,
    req: &[u8; REPORT_LEN],
    initial_delay_ms: u64,
    retry_delay_ms: u64,
    accept_alt_ok: bool,
    sleep_fn: &dyn Fn(u64),
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    exchange_hid_core(
        transport,
        req,
        MAX_OUTER_RETRIES,
        MAX_BUSY_POLLS,
        initial_delay_ms,
        retry_delay_ms,
        accept_alt_ok,
        sleep_fn,
    )
}

#[allow(clippy::too_many_arguments)]
fn exchange_hid_core<T: HidTransport + ?Sized>(
    transport: &mut T,
    req: &[u8; REPORT_LEN],
    max_attempts: usize,
    max_busy_polls: usize,
    initial_delay_ms: u64,
    retry_delay_ms: u64,
    accept_alt_ok: bool,
    sleep_fn: &dyn Fn(u64),
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let mut last_status = 0u8;
    for attempt in 0..max_attempts {
        if attempt > 0 {
            sleep_fn(retry_delay_ms);
        }
        transport.send_feature_report(req)?;
        sleep_fn(if attempt == 0 {
            initial_delay_ms
        } else {
            retry_delay_ms
        });

        let mut resp = transport.get_feature_report()?;
        let mut polls = 0usize;
        loop {
            last_status = resp[1];
            let is_ok = last_status == STATUS_OK || (accept_alt_ok && last_status == STATUS_ALT_OK);
            if is_ok {
                return Ok(resp);
            }
            if last_status > STATUS_OK || polls >= max_busy_polls {
                break;
            }
            polls += 1;
            sleep_fn(retry_delay_ms);
            resp = transport.get_feature_report()?;
        }
    }

    if last_status < STATUS_OK {
        Err(ProtocolError::DeviceBusyTimeout {
            polls: max_busy_polls,
            last_status,
        })
    } else {
        Err(ProtocolError::CommandFailed {
            attempts: max_attempts,
            status: last_status,
        })
    }
}

fn sleep_if_nonzero(delay_ms: u64) {
    if delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(delay_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::REPORT_ID;
    use crate::protocol::mock::MockHidTransport;

    #[test]
    fn retry_polls_busy_responses_up_to_30_times_then_succeeds() {
        let mut transport = MockHidTransport::new();
        // Initial read + 29 busy polls (< 0xA1), then 30th poll returns 0xA1.
        for _ in 0..30 {
            transport.push_response(MockHidTransport::status_response(0x00));
        }
        let mut ok = MockHidTransport::status_response(STATUS_OK);
        ok[7] = 1;
        ok[8] = 72;
        transport.push_response(ok);

        let mut dev = R6Device::with_delay_ms(transport, 0);
        let bat = dev.get_battery().unwrap();
        assert_eq!(
            bat,
            BatteryStatus {
                is_charging: true,
                percent: 72
            }
        );
        // Should succeed on first outer send without resending.
        assert_eq!(dev.transport().sent_reports().len(), 1);
    }

    #[test]
    fn retry_resends_after_busy_poll_exhaustion_or_error_status() {
        let mut transport = MockHidTransport::new();
        // Attempt 1: initial + 30 busy responses (0x01 < 0xA1).
        for _ in 0..=MAX_BUSY_POLLS {
            transport.push_response(MockHidTransport::status_response(0x01));
        }
        // Attempt 2: immediate protocol error (> 0xA1).
        transport.push_response(MockHidTransport::status_response(0xE0));
        // Attempt 3: success (via 64-byte response missing Report ID 0!).
        let mut raw_64 = vec![0u8; 64];
        raw_64[0] = STATUS_OK;
        raw_64[7] = 64; // polling rate 4000 Hz at normalized resp[8]
        transport.push_raw_response(raw_64);

        let mut dev = R6Device::with_delay_ms(transport, 0);
        let rate = dev.get_polling_rate(0).unwrap();
        assert_eq!(rate, PollingRate::Hz4000);
        assert_eq!(dev.transport().sent_reports().len(), 3);
    }

    #[test]
    fn retry_fails_with_busy_timeout_or_command_failed_after_5_attempts() {
        // Case 1: busy timeout on all 5 attempts.
        let mut busy_transport = MockHidTransport::new();
        for _ in 0..(MAX_OUTER_RETRIES * (MAX_BUSY_POLLS + 1)) {
            busy_transport.push_response(MockHidTransport::status_response(0x03));
        }
        let mut busy_dev = R6Device::with_delay_ms(busy_transport, 0);
        let err = busy_dev.get_battery().unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::DeviceBusyTimeout {
                polls: MAX_BUSY_POLLS,
                last_status: 0x03
            }
        ));
        assert_eq!(busy_dev.transport().sent_reports().len(), MAX_OUTER_RETRIES);

        // Case 2: error status > 0xA1 on all 5 attempts.
        let mut err_transport = MockHidTransport::new();
        for _ in 0..MAX_OUTER_RETRIES {
            err_transport.push_response(MockHidTransport::status_response(0xFA));
        }
        let mut err_dev = R6Device::with_delay_ms(err_transport, 0);
        let err = err_dev.get_battery().unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::CommandFailed {
                attempts: MAX_OUTER_RETRIES,
                status: 0xFA
            }
        ));
        assert_eq!(err_dev.transport().sent_reports().len(), MAX_OUTER_RETRIES);
    }

    #[test]
    fn macro_upload_and_download_chunks_across_51_and_50_byte_boundaries() {
        // 60 KeyDown+KeyUp pairs = 120 bytes -> 3 upload chunks (51 + 51 + 18),
        // 3 download chunks (50 + 50 + 20).
        let mut events = Vec::new();
        for i in 0..30u8 {
            events.push(MacroEvent::KeyDown(0x04 + (i % 20)));
            events.push(MacroEvent::KeyUp(0x04 + (i % 20)));
        }
        assert_eq!(commands::encode_macro_events(&events).len(), 120);

        let mut stored: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
        let transport = MockHidTransport::with_handler(move |req| {
            let cat = req[5];
            let op = req[6];
            let mut resp = [0u8; REPORT_LEN];
            resp[0] = REPORT_ID;
            resp[1] = STATUS_OK;
            resp[3..7].copy_from_slice(&req[3..7]);

            if cat == crate::protocol::CAT_MACROS {
                let macro_id = u16::from_be_bytes([req[7], req[8]]);
                match op {
                    0x01 => {
                        let size = u32::from_be_bytes([req[9], req[10], req[11], req[12]]) as usize;
                        stored.insert(macro_id, vec![0u8; size]);
                    }
                    0x03 => {
                        let offset =
                            u32::from_be_bytes([req[9], req[10], req[11], req[12]]) as usize;
                        let len = usize::from(req[13]);
                        if let Some(buf) = stored.get_mut(&macro_id) {
                            buf[offset..offset + len].copy_from_slice(&req[14..14 + len]);
                        }
                    }
                    0x81 => {
                        let size = stored.get(&macro_id).map_or(0, Vec::len) as u32;
                        resp[9..13].copy_from_slice(&size.to_be_bytes());
                    }
                    0x83 => {
                        let offset =
                            u32::from_be_bytes([req[9], req[10], req[11], req[12]]) as usize;
                        let len = usize::from(req[13]);
                        if let Some(buf) = stored.get(&macro_id) {
                            resp[14..14 + len].copy_from_slice(&buf[offset..offset + len]);
                        }
                    }
                    0x02 => {
                        stored.remove(&macro_id);
                    }
                    _ => {}
                }
            }

            vec![Ok(resp.to_vec())]
        });

        let mut dev = R6Device::with_delay_ms(transport, 0);
        dev.upload_macro(4, &events).unwrap();

        let existing = dev.get_existing_macros().unwrap();
        assert_eq!(existing, vec![(4, 120)]);

        let downloaded = dev.download_macro(4).unwrap();
        assert_eq!(downloaded, events);

        dev.delete_macro(4).unwrap();
        assert!(dev.get_existing_macros().unwrap().is_empty());
    }

    #[test]
    fn full_state_hydration_and_manager_helpers() {
        let transport = MockHidTransport::with_handler(|req| {
            let target = req[3];
            let cat = req[5];
            let op = req[6];
            let mut resp = MockHidTransport::ok_response_for(req, &[]);

            // R6 does not implement 0x91; verify read_full_state never queries it.
            assert_ne!((cat, op), (1, 0x91));

            match (target, cat, op) {
                (1, 0, 0x8B) => {
                    // GetDevicePID -> VID 0x373E, PID 0x0021
                    resp[9..13].copy_from_slice(&[0x37, 0x3E, 0x00, 0x21]);
                }
                (2, 0, 0x85) => resp[7] = 2, // wire 2 -> active profile 1
                (2, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 1]),
                (0, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 0]),
                (1, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 0]),
                (2, 0, 0x83) => {
                    resp[7] = 0;
                    resp[8] = 88;
                }
                (2, 1, 0x80) => {
                    assert_eq!(req[7], 2);
                    resp[8] = 16; // 1000 Hz read alias!
                }
                (2, 1, 0x82) => {
                    assert_eq!(req[7], 2);
                    resp[8] = 2; // wire 2 -> active DPI stage 1
                }
                (2, 1, 0x81) => {
                    assert_eq!(req[7], 2);
                    resp[8] = 2; // 2 stages
                    resp[9..13].copy_from_slice(&[0x01, 0x90, 0x01, 0x90]); // 400/400
                    resp[13..17].copy_from_slice(&[0x06, 0x40, 0x06, 0x40]); // 1600/1600
                }
                (2, 2, 0x81) => {
                    assert_eq!(req[7], 2);
                    resp[8..11].copy_from_slice(&[0xFF, 0x00, 0x00]);
                    resp[11..14].copy_from_slice(&[0x00, 0xFF, 0x00]);
                }
                (2, 1, 0x8D) => resp[8] = 1,    // X/Y independent
                (2, 1, 0x88) => resp[8] = 0x87, // 0.7mm LOD
                (2, 0, 0x88) => resp[8] = 2,    // 2ms debounce
                (2, 0, 0x87) => resp[8..10].copy_from_slice(&300u16.to_be_bytes()),
                (2, 1, 0x84) => resp[8] = 1,
                (2, 1, 0x89) => resp[8] = 1,
                (2, 1, 0x8A) => resp[8] = 0,
                (2, 1, 0x93) => resp[8] = 2,
                (0, 2, 0x84) => resp[8] = 1,
                (2, 3, 0x80) => {
                    let btn = req[8];
                    if btn == ButtonId::Left.as_u8() {
                        resp[10] = 1;
                        resp[11] = 1;
                        resp[12] = 1;
                    } else if btn == ButtonId::Forward.as_u8() {
                        resp[10] = 16;
                        resp[11] = 3;
                        resp[12..15].copy_from_slice(&[0x00, 0x05, 0x02]);
                    } else {
                        resp[10] = 0;
                        resp[11] = 0;
                    }
                }
                _ => {}
            }

            vec![Ok(resp.to_vec())]
        });

        let mut dev = R6Device::with_delay_ms(transport, 0);
        let mode = R6DeviceManager::determine_dongle_connection_mode(&mut dev);
        assert_eq!(mode, ConnectionMode::Wireless8K);

        let mut state = R6DeviceManager::load_state(&mut dev, mode).unwrap();
        assert!(!state.mouse_asleep);
        assert!(state.is_mouse_reachable());
        assert_eq!(state.active_profile, 1);
        assert_eq!(state.active_dpi_stage, 1);
        assert!(!state.sensor_move_wakeup);
        assert_eq!(
            state.mouse_fw_version.unwrap().format_padded(),
            "00.00.03.01"
        );
        assert_eq!(state.dongle_fw_version.unwrap().format_short(), "0.0.3.0");
        assert_eq!(
            state.battery,
            Some(BatteryStatus {
                is_charging: false,
                percent: 88
            })
        );
        assert_eq!(state.polling_rate, PollingRate::Hz1000);
        assert_eq!(state.lod, Lod::Mm0_7);
        assert_eq!(state.sleep_secs, 300);
        assert_eq!(state.dpi_stages.len(), 2);
        assert_eq!(state.dpi_stages[1].x, 1600);
        assert_eq!(state.dpi_stages[1].color, [0x00, 0xFF, 0x00]);
        assert_eq!(
            state.buttons.get(&ButtonId::Forward),
            Some(&ButtonAction::MacroI {
                macro_id: 5,
                loops: 2
            })
        );
        assert_eq!(state.buttons.len(), ButtonId::R6_SUPPORTED.len());

        R6DeviceManager::apply_polling_rate(&mut dev, &mut state, PollingRate::Hz8000).unwrap();
        assert_eq!(state.polling_rate, PollingRate::Hz8000);
    }

    #[test]
    fn fast_probe_returns_busy_timeout_or_command_failed_in_one_attempt() {
        let mut busy_transport = MockHidTransport::new();
        for _ in 0..=FAST_PROBE_BUSY_POLLS {
            busy_transport.push_response(MockHidTransport::status_response(0x02));
        }
        let mut busy_dev = R6Device::with_delay_ms(busy_transport, 0);
        let err = busy_dev.probe_mouse_awake().unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::DeviceBusyTimeout {
                polls: FAST_PROBE_BUSY_POLLS,
                last_status: 0x02
            }
        ));
        assert_eq!(busy_dev.transport().sent_reports().len(), 1);

        let mut fail_transport = MockHidTransport::new();
        fail_transport.push_response(MockHidTransport::status_response(0xA3));
        let mut fail_dev = R6Device::with_delay_ms(fail_transport, 0);
        let err = fail_dev.probe_battery_fast().unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::CommandFailed {
                attempts: 1,
                status: 0xA3
            }
        ));
        assert_eq!(fail_dev.transport().sent_reports().len(), 1);
    }

    #[test]
    fn wireless_8k_sleeping_mouse_detected_fast_with_dongle_telemetry() {
        let transport = MockHidTransport::with_handler(|req| {
            let target = req[3];
            let cat = req[5];
            let op = req[6];
            match (target, cat, op) {
                (0, 0, 0x81) => {
                    let mut resp = MockHidTransport::ok_response_for(req, &[]);
                    resp[7..11].copy_from_slice(&[0, 0, 3, 0]);
                    vec![Ok(resp.to_vec())]
                }
                (1, 0, 0x81) => {
                    let mut resp = MockHidTransport::ok_response_for(req, &[]);
                    resp[7..11].copy_from_slice(&[0, 0, 3, 2]);
                    vec![Ok(resp.to_vec())]
                }
                (0, 2, 0x84) => {
                    let mut resp = MockHidTransport::ok_response_for(req, &[]);
                    resp[8] = 0;
                    vec![Ok(resp.to_vec())]
                }
                (2, 0, 0x81) => (0..4)
                    .map(|_| Ok(MockHidTransport::status_response(0x00).to_vec()))
                    .collect(),
                _ => panic!(
                    "unexpected command while mouse sleeping: target={target}, cat={cat}, op={op:#04X}"
                ),
            }
        });

        let mut dev = R6Device::with_delay_ms(transport, 0);
        let state = dev.read_full_state(ConnectionMode::Wireless8K).unwrap();
        assert_eq!(state.connection_mode, ConnectionMode::Wireless8K);
        assert!(state.mouse_asleep);
        assert!(!state.is_mouse_reachable());
        assert_eq!(
            state.dongle_fw_version,
            Some(FirmwareVersion::from_parts(0, 0, 3, 0))
        );
        assert_eq!(
            state.dongle_rf_fw_version,
            Some(FirmwareVersion::from_parts(0, 0, 3, 2))
        );
        assert!(!state.dongle_led);
        assert!(state.battery.is_none());
        // 3 dongle queries + 1 single-attempt wake probe = 4 packets total.
        assert_eq!(dev.transport().sent_reports().len(), 4);
    }

    #[test]
    fn read_full_state_tolerates_0xa3_errors_and_propagates_hid_errors() {
        let defaults = MouseState::default();

        let tolerant_transport = MockHidTransport::with_handler(|req| {
            let target = req[3];
            let cat = req[5];
            let op = req[6];
            if (target, cat, op) == (2, 1, 0x80)
                || (target, cat, op) == (2, 1, 0x88)
                || ((target, cat, op) == (2, 3, 0x80) && req[8] == ButtonId::DpiLoopUp.as_u8())
            {
                return vec![Ok(MockHidTransport::status_response(0xA3).to_vec())];
            }
            let mut resp = MockHidTransport::ok_response_for(req, &[]);
            match (target, cat, op) {
                (2, 0, 0x85) => resp[7] = 1,
                (2, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 1]),
                (2, 0, 0x83) => resp[8] = 65,
                (2, 1, 0x82) => resp[8] = 1,
                (2, 1, 0x81) => {
                    resp[8] = 1;
                    resp[9..13].copy_from_slice(&[0x03, 0x20, 0x03, 0x20]);
                }
                (2, 3, 0x80) => {
                    resp[10] = 1;
                    resp[11] = 1;
                    resp[12] = req[8];
                }
                _ => {}
            }
            vec![Ok(resp.to_vec())]
        });

        let mut dev = R6Device::with_delay_ms(tolerant_transport, 0);
        let state = dev.read_full_state(ConnectionMode::Wired).unwrap();
        assert_eq!(state.connection_mode, ConnectionMode::Wired);
        assert!(!state.mouse_asleep);
        assert!(state.is_mouse_reachable());
        assert_eq!(state.polling_rate, defaults.polling_rate);
        assert_eq!(state.lod, defaults.lod);
        assert!(!state.sensor_move_wakeup);
        assert_eq!(
            state.buttons.get(&ButtonId::DpiLoopUp),
            Some(&ButtonAction::Disabled)
        );
        assert_eq!(
            state.buttons.get(&ButtonId::Left),
            Some(&ButtonAction::MouseButton(1))
        );

        let hid_fail_transport = MockHidTransport::with_handler(|req| {
            if req[3] == 2 && req[5] == 1 && req[6] == 0x80 {
                return vec![Err(ProtocolError::Hid(hidapi::HidError::HidApiError {
                    message: "device unplugged".to_owned(),
                }))];
            }
            let mut resp = MockHidTransport::ok_response_for(req, &[]);
            if (req[3], req[5], req[6]) == (2, 0, 0x85) {
                resp[7] = 1;
            }
            vec![Ok(resp.to_vec())]
        });

        let mut fail_dev = R6Device::with_delay_ms(hid_fail_transport, 0);
        let err = fail_dev.read_full_state(ConnectionMode::Wired).unwrap_err();
        assert!(matches!(err, ProtocolError::Hid(_)));
    }

    #[test]
    fn dongle_idle_when_pid_is_zero_returns_disconnected_state() {
        let transport = MockHidTransport::with_handler(|req| {
            let mut resp = MockHidTransport::ok_response_for(req, &[]);
            if req[3] == 1 && req[5] == 0 && req[6] == 0x8B {
                // PID = 0 -> mouse asleep / unpaired
                resp[9..13].copy_from_slice(&[0, 0, 0, 0]);
            } else if req[3] == 0 && req[5] == 0 && req[6] == 0x81 {
                resp[7..11].copy_from_slice(&[0, 0, 3, 0]);
            }
            vec![Ok(resp.to_vec())]
        });

        let mut dev = R6Device::with_delay_ms(transport, 0);
        let mode = R6DeviceManager::determine_dongle_connection_mode(&mut dev);
        assert_eq!(mode, ConnectionMode::Disconnected);

        let state = R6DeviceManager::load_state(&mut dev, mode).unwrap();
        assert_eq!(state.connection_mode, ConnectionMode::Disconnected);
        assert_eq!(state.dongle_fw_version.unwrap().format_short(), "0.0.3.0");
        assert!(state.mouse_fw_version.is_none());
    }

    #[test]
    fn pairing_and_manager_apply_helpers_update_state_and_emit_expected_packets() {
        let transport = MockHidTransport::with_handler(|req| {
            let mut resp = MockHidTransport::ok_response_for(req, &[]);
            if req[3] == 1 && req[5] == 0 && req[6] == 0x8C {
                resp[7] = 2; // paired ok
            }
            vec![Ok(resp.to_vec())]
        });

        let mut dev = R6Device::with_delay_ms(transport, 0);
        dev.set_pair_status(1).unwrap();
        assert_eq!(dev.get_pair_status().unwrap(), 2);

        let mut state = MouseState::default();
        R6DeviceManager::apply_lod(&mut dev, &mut state, Lod::Mm2_0).unwrap();
        assert_eq!(state.lod, Lod::Mm2_0);
        R6DeviceManager::apply_sleep_time(&mut dev, &mut state, 120).unwrap();
        assert_eq!(state.sleep_secs, 120);
        R6DeviceManager::apply_debounce_time(&mut dev, &mut state, 8).unwrap();
        assert_eq!(state.debounce_ms, 8);
        R6DeviceManager::apply_angle_snap(&mut dev, &mut state, true).unwrap();
        assert!(state.angle_snap);
        R6DeviceManager::apply_motion_sync(&mut dev, &mut state, false).unwrap();
        assert!(!state.motion_sync);
        R6DeviceManager::apply_ripple_control(&mut dev, &mut state, true).unwrap();
        assert!(state.ripple_control);
        R6DeviceManager::apply_sensor_move_wakeup(&mut dev, &mut state, false).unwrap();
        assert!(!state.sensor_move_wakeup);
        R6DeviceManager::apply_dongle_led(&mut dev, &mut state, false).unwrap();
        assert!(!state.dongle_led);
        R6DeviceManager::apply_button(
            &mut dev,
            &mut state,
            ButtonId::Middle,
            ButtonAction::BatteryIndicator,
        )
        .unwrap();
        assert_eq!(
            state.buttons.get(&ButtonId::Middle),
            Some(&ButtonAction::BatteryIndicator)
        );
    }

    #[test]
    fn read_full_state_prefers_final_fresh_battery_reading_over_initial_cached_value() {
        use std::sync::atomic::{AtomicU8, Ordering};

        let battery_reads = AtomicU8::new(0);
        let transport = MockHidTransport::with_handler(move |req| {
            let mut resp = MockHidTransport::ok_response_for(req, &[]);
            match (req[3], req[5], req[6]) {
                (2, 0, 0x85) => resp[7] = 1,
                (2, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 1]),
                (0 | 1, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 0]),
                (2, 0, 0x83) => {
                    let idx = battery_reads.fetch_add(1, Ordering::SeqCst);
                    resp[7] = 0;
                    resp[8] = if idx == 0 { 51 } else { 49 };
                }
                (2, 1, 0x82) => resp[8] = 1,
                (2, 1, 0x81) => {
                    resp[8] = 1;
                    resp[9..13].copy_from_slice(&[0x03, 0x20, 0x03, 0x20]);
                }
                (2, 3, 0x80) => {
                    resp[10] = 1;
                    resp[11] = 1;
                    resp[12] = req[8];
                }
                _ => {}
            }
            vec![Ok(resp.to_vec())]
        });

        let mut dev = R6Device::with_delay_ms(transport, 0);
        let state = dev.read_full_state(ConnectionMode::Wireless8K).unwrap();
        assert_eq!(
            state.battery,
            Some(BatteryStatus {
                is_charging: false,
                percent: 49,
            })
        );
        let battery_req_count = dev
            .transport()
            .sent_reports()
            .iter()
            .filter(|r| (r[3], r[5], r[6]) == (2, 0, 0x83))
            .count();
        assert_eq!(battery_req_count, 2);
    }
}
