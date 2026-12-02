//! Background device I/O, telemetry polling, DFU execution, and demo-mode worker.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::{AppSettings, MAX_BATTERY_POLL_SECS, MIN_BATTERY_POLL_SECS};
use crate::dfu::manifest::{
    FirmwareSource, R6FirmwareManifest, fetch_r6_manifest, load_mouse_image,
    load_receiver_8k_images,
};
use crate::dfu::updater::{DfuTiming, RealHidOpener, update_mouse, update_receiver_8k};
use crate::dfu::{DfuPhase, DfuProgress, DfuTarget};
use crate::protocol::commands::{
    BatteryStatus, ButtonAction, ButtonId, ConnectionMode, DpiStage, FirmwareVersion, Lod,
    MAX_PROFILES, MacroEvent, PollingRate,
};
use crate::protocol::device::{MouseState, R6Device, R6DeviceManager};
use crate::protocol::{HidTransport, ProtocolError, RealHidTransport, UsbTopologySnapshot};

const COMMAND_POLL_INTERVAL: Duration = Duration::from_millis(120);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
const TOPOLOGY_POLL_INTERVAL: Duration = Duration::from_secs(1);
const BATTERY_SETTLE_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopologyAction {
    NoChange,
    Disconnect,
    Reconnect,
}

/// Decides whether the active HID session matches the currently enumerated USB topology.
fn decide_topology_action(
    has_device: bool,
    current_mode: ConnectionMode,
    active_path: Option<&str>,
    snapshot: &UsbTopologySnapshot,
) -> TopologyAction {
    let expected = snapshot.preferred_mode();
    if expected == ConnectionMode::Disconnected {
        return if has_device || current_mode != ConnectionMode::Disconnected {
            TopologyAction::Disconnect
        } else {
            TopologyAction::NoChange
        };
    }

    if !has_device || current_mode != expected {
        return TopologyAction::Reconnect;
    }

    if active_path.is_some_and(|path| !snapshot.contains_path(expected, path)) {
        return TopologyAction::Reconnect;
    }

    TopologyAction::NoChange
}

/// Commands sent from the UI thread to the background device worker.
#[derive(Debug, Clone)]
pub enum WorkerCommand {
    /// Attempt an immediate HID reconnection and full state refresh.
    Reconnect,
    /// Refresh battery and device state immediately.
    RefreshTelemetry,
    /// Toggle offline Demo/Mock device simulation mode.
    EnableDemoMode(bool),
    /// Switch active onboard profile (`0..=3`) and reload profile settings.
    SetProfile(u8),
    /// Reset a single onboard profile (`0..=3`) to factory defaults.
    ResetProfile(u8),
    /// Perform a full factory reset across all profiles.
    FactoryReset,
    /// Set USB/wireless polling rate for the active profile.
    SetPollingRate(PollingRate),
    /// Set active DPI stage index (`0..dpi_stages.len()`).
    SetActiveDpiStage(u8),
    /// Update DPI stage X/Y values and indicator RGB colors for the active profile.
    SetDpiStages(Vec<DpiStage>),
    /// Toggle independent X/Y DPI editing for the active profile.
    SetDpiXyIndependent(bool),
    /// Set lift-off distance preset for the active profile.
    SetLod(Lod),
    /// Set button click debounce time in milliseconds (`0..=30`).
    SetDebounce(u8),
    /// Set wireless sleep timeout in seconds (`0xFFFF` = disabled).
    SetSleepSecs(u16),
    /// Toggle Angle Snapping for the active profile.
    SetAngleSnap(bool),
    /// Toggle MotionSync for the active profile.
    SetMotionSync(bool),
    /// Toggle Ripple Control for the active profile.
    SetRippleControl(bool),
    /// Toggle Sensor Motion Wakeup for the active profile.
    SetSensorMoveWakeup(bool),
    /// Set sensor tracking mode byte for the active profile.
    SetTrackingMode(u8),
    /// Toggle 8K dongle status LED for the active profile.
    SetDongleLed(bool),
    /// Assign an action to a physical button on the active profile.
    SetButton {
        /// Target physical mouse input.
        button: ButtonId,
        /// Action to bind.
        action: ButtonAction,
    },
    /// Apply a complete imported profile snapshot to the active profile.
    ApplyProfileSnapshot(Box<MouseState>),
    /// Scan onboard macro slots `1..=29` and report occupied sizes.
    ScanMacros,
    /// Download and decode a macro sequence from onboard slot `1..=29`.
    ReadMacro(u16),
    /// Encode and upload a macro sequence to onboard slot `1..=29`.
    WriteMacro {
        /// Onboard macro slot (`1..=29`).
        macro_id: u16,
        /// Sequence of recorded/edited macro steps.
        events: Vec<MacroEvent>,
    },
    /// Delete a macro from onboard mouse flash (`1..=29`).
    DeleteMacro(u16),
    /// Initiate 2.4G wireless pairing on the 8K dongle.
    StartPairing,
    /// Query current 2.4G pairing status from the 8K dongle.
    CheckPairingStatus,
    /// Fetch `env-models.json` online firmware catalog from AttackShark's server.
    CheckOnlineFirmware,
    /// Run wired mouse DFU firmware update (`0x0021` ↔ `0xB021`).
    StartMouseDfu(FirmwareSource),
    /// Run dual-MCU 8K receiver DFU firmware update (`0x0022` ↔ `0xB022`).
    StartReceiverDfu(FirmwareSource),
    /// Update periodic battery polling interval in seconds.
    UpdatePollInterval(u64),
    /// Terminate the worker thread cleanly.
    Shutdown,
}

/// Asynchronous events emitted by the background worker back to the GUI.
#[derive(Debug, Clone)]
pub enum WorkerEvent {
    /// Full [`MouseState`] snapshot refreshed or modified.
    StateUpdated(Box<MouseState>),
    /// Periodic battery status update.
    BatteryUpdated(Option<BatteryStatus>),
    /// Discovered non-empty onboard macro slots `(macro_id, byte_size)`.
    MacrosScanned(Vec<(u16, u32)>),
    /// Decoded macro events downloaded from onboard flash.
    MacroLoaded {
        /// Onboard macro slot ID.
        macro_id: u16,
        /// Decoded timeline steps.
        events: Vec<MacroEvent>,
    },
    /// Latest 2.4G pairing status byte reported by the 8K dongle.
    PairingStatus(u8),
    /// Parsed `env-models.json` firmware catalog retrieved online.
    OnlineManifestLoaded(Box<R6FirmwareManifest>),
    /// Live DFU flashing progress update.
    DfuProgress(DfuProgress),
    /// DFU firmware update succeeded.
    DfuCompleted(DfuTarget),
    /// DFU firmware update aborted with an error message.
    DfuFailed {
        /// Target hardware assembly that failed.
        target: DfuTarget,
        /// Human-readable error message.
        error: String,
    },
    /// Non-error informational notification.
    StatusInfo(String),
    /// Error notification from device I/O or network operation.
    Error(String),
}

/// Handle to the spawned background worker thread.
pub struct WorkerHandle {
    /// Sender used by the UI thread to queue commands.
    pub cmd_tx: Sender<WorkerCommand>,
    /// Receiver polled by the UI thread for state and status events.
    pub event_rx: Receiver<WorkerEvent>,
    join_handle: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    /// Sends [`WorkerCommand::Shutdown`] and joins the background worker thread.
    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Spawns the background AttackShark R6 device worker thread.
#[must_use]
pub fn spawn_device_worker(
    egui_ctx: egui::Context,
    initial_settings: &AppSettings,
) -> WorkerHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    let poll_secs = initial_settings
        .battery_poll_secs
        .clamp(MIN_BATTERY_POLL_SECS, MAX_BATTERY_POLL_SECS);

    let manifest_event_tx = event_tx.clone();
    let manifest_egui_ctx = egui_ctx.clone();
    let _ = thread::Builder::new()
        .name("as-r6-manifest-fetch".to_owned())
        .spawn(move || {
            if let Ok(manifest) = fetch_r6_manifest() {
                let _ =
                    manifest_event_tx.send(WorkerEvent::OnlineManifestLoaded(Box::new(manifest)));
                manifest_egui_ctx.request_repaint();
            }
        });

    let join_handle = thread::Builder::new()
        .name("as-r6-device-worker".to_owned())
        .spawn(move || {
            let mut worker = DeviceWorker::new(poll_secs, move |evt| {
                let _ = event_tx.send(evt);
                egui_ctx.request_repaint();
            });
            worker.run_loop(&cmd_rx);
        })
        .expect("spawn as-r6 device worker thread");

    WorkerHandle {
        cmd_tx,
        event_rx,
        join_handle: Some(join_handle),
    }
}

fn demo_initial_state() -> MouseState {
    MouseState {
        connection_mode: ConnectionMode::Mock,
        active_profile: 0,
        mouse_fw_version: Some(FirmwareVersion::from_parts(0, 0, 3, 1)),
        dongle_fw_version: Some(FirmwareVersion::from_parts(0, 0, 3, 0)),
        dongle_rf_fw_version: Some(FirmwareVersion::from_parts(0, 0, 3, 0)),
        battery: Some(BatteryStatus {
            is_charging: false,
            percent: 84,
        }),
        ..MouseState::default()
    }
}

fn demo_initial_macros() -> BTreeMap<u16, Vec<MacroEvent>> {
    let mut map = BTreeMap::new();
    map.insert(
        1,
        vec![
            MacroEvent::KeyDown(0x04),
            MacroEvent::DelayMs(35),
            MacroEvent::KeyUp(0x04),
        ],
    );
    map
}

struct DeviceWorker<T: HidTransport, E: FnMut(WorkerEvent)> {
    device: Option<R6Device<T>>,
    active_device_path: Option<String>,
    hid_api: Option<hidapi::HidApi>,
    state: MouseState,
    demo_mode: bool,
    demo_profiles: [MouseState; MAX_PROFILES as usize],
    demo_macros: BTreeMap<u16, Vec<MacroEvent>>,
    poll_interval: Duration,
    last_battery_poll: Instant,
    last_reconnect_attempt: Instant,
    last_topology_check: Instant,
    pending_battery_confirm_at: Option<Instant>,
    last_failed_topology: Option<UsbTopologySnapshot>,
    emit: E,
}

impl<E: FnMut(WorkerEvent)> DeviceWorker<RealHidTransport, E> {
    fn new(poll_secs: u64, emit: E) -> Self {
        let base_demo = demo_initial_state();
        let demo_profiles = std::array::from_fn(|idx| {
            let mut profile_state = base_demo.clone();
            profile_state.active_profile = idx as u8;
            profile_state
        });
        let now = Instant::now();
        Self {
            device: None,
            active_device_path: None,
            hid_api: hidapi::HidApi::new().ok(),
            state: MouseState::default(),
            demo_mode: false,
            demo_profiles,
            demo_macros: demo_initial_macros(),
            poll_interval: Duration::from_secs(poll_secs),
            last_battery_poll: now,
            last_reconnect_attempt: now.checked_sub(RECONNECT_INTERVAL).unwrap_or(now),
            last_topology_check: now,
            pending_battery_confirm_at: None,
            last_failed_topology: None,
            emit,
        }
    }

    fn run_loop(&mut self, cmd_rx: &Receiver<WorkerCommand>) {
        self.try_connect_and_hydrate();

        loop {
            match cmd_rx.recv_timeout(COMMAND_POLL_INTERVAL) {
                Ok(WorkerCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(cmd) => {
                    self.handle_real_command(cmd);
                    while let Ok(next_cmd) = cmd_rx.try_recv() {
                        if matches!(next_cmd, WorkerCommand::Shutdown) {
                            return;
                        }
                        self.handle_real_command(next_cmd);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }

            self.tick_periodic_real();
        }
    }

    fn scan_topology(&mut self) -> Option<UsbTopologySnapshot> {
        if let Some(api) = self.hid_api.as_mut() {
            RealHidTransport::scan_usb_topology(api).ok()
        } else {
            RealHidTransport::enumerate_devices()
                .ok()
                .map(|summaries| UsbTopologySnapshot::from_summaries(&summaries))
        }
    }

    fn reconcile_usb_topology(&mut self, now: Instant) -> bool {
        let Some(snapshot) = self.scan_topology() else {
            return false;
        };

        match decide_topology_action(
            self.device.is_some(),
            self.state.connection_mode,
            self.active_device_path.as_deref(),
            &snapshot,
        ) {
            TopologyAction::NoChange => {
                self.last_failed_topology = None;
                false
            }
            TopologyAction::Disconnect => {
                self.clear_active_device();
                self.last_failed_topology = None;
                self.reset_to_disconnected();
                true
            }
            TopologyAction::Reconnect => {
                if self.device.is_none()
                    && self.last_failed_topology.as_ref() == Some(&snapshot)
                    && now.duration_since(self.last_reconnect_attempt) < RECONNECT_INTERVAL
                {
                    return false;
                }

                self.clear_active_device();
                self.try_connect_and_hydrate();
                if self.device.is_none() {
                    self.last_failed_topology = Some(snapshot);
                } else {
                    self.last_failed_topology = None;
                }
                true
            }
        }
    }

    fn try_connect_and_hydrate(&mut self) {
        self.last_reconnect_attempt = Instant::now();
        match R6DeviceManager::connect() {
            Ok((mut dev, mode)) => match R6DeviceManager::load_state(&mut dev, mode) {
                Ok(loaded) => {
                    let path = dev.transport().summary().path.clone();
                    let now = Instant::now();
                    self.state = merge_loaded_state(&self.state, loaded);
                    self.device = Some(dev);
                    self.active_device_path = Some(path);
                    self.last_battery_poll = now;
                    self.pending_battery_confirm_at =
                        (!self.state.mouse_asleep).then(|| now + BATTERY_SETTLE_DELAY);
                    self.last_failed_topology = None;
                    self.emit_state();
                }
                Err(err) => {
                    self.clear_active_device();
                    self.reset_to_disconnected();
                    (self.emit)(WorkerEvent::Error(err.to_string()));
                }
            },
            Err(ProtocolError::DeviceNotFound) => {
                let was_connected = self.device.is_some()
                    || self.state.connection_mode != ConnectionMode::Disconnected;
                self.clear_active_device();
                if was_connected {
                    self.reset_to_disconnected();
                }
            }
            Err(err) => {
                self.clear_active_device();
                self.reset_to_disconnected();
                (self.emit)(WorkerEvent::Error(err.to_string()));
            }
        }
    }

    fn tick_periodic_real(&mut self) {
        if self.demo_mode {
            return;
        }

        let now = Instant::now();
        if now.duration_since(self.last_topology_check) >= TOPOLOGY_POLL_INTERVAL {
            self.last_topology_check = now;
            if self.reconcile_usb_topology(now) {
                return;
            }
        }

        if self.device.is_none() {
            if now.duration_since(self.last_reconnect_attempt) >= RECONNECT_INTERVAL {
                self.try_connect_and_hydrate();
            }
            return;
        }

        if self.state.connection_mode == ConnectionMode::Wireless8K && self.state.mouse_asleep {
            if now.duration_since(self.last_reconnect_attempt) >= RECONNECT_INTERVAL {
                self.probe_sleeping_mouse(now);
            }
            return;
        }

        if self.state.connection_mode == ConnectionMode::Disconnected {
            if now.duration_since(self.last_reconnect_attempt) >= RECONNECT_INTERVAL {
                self.clear_active_device();
                self.try_connect_and_hydrate();
            }
            return;
        }

        self.tick_battery_confirmation_or_poll(now);
    }

    fn poll_battery_real(&mut self) {
        self.poll_battery_with_device();
    }

    fn handle_real_command(&mut self, cmd: WorkerCommand) {
        match cmd {
            WorkerCommand::Reconnect => {
                if self.demo_mode {
                    self.emit_state();
                } else {
                    self.clear_active_device();
                    self.last_failed_topology = None;
                    self.try_connect_and_hydrate();
                }
            }
            WorkerCommand::RefreshTelemetry => {
                if self.demo_mode {
                    self.emit_state();
                    return;
                }
                let now = Instant::now();
                self.last_topology_check = now;
                if self.reconcile_usb_topology(now) {
                    return;
                }
                if self.device.is_some()
                    && matches!(
                        self.state.connection_mode,
                        ConnectionMode::Wired | ConnectionMode::Wireless8K
                    )
                {
                    self.pending_battery_confirm_at = None;
                    self.poll_battery_real();
                } else {
                    self.try_connect_and_hydrate();
                }
            }
            WorkerCommand::EnableDemoMode(false) => {
                self.demo_mode = false;
                self.clear_active_device();
                self.last_failed_topology = None;
                self.try_connect_and_hydrate();
            }
            WorkerCommand::CheckOnlineFirmware => match fetch_r6_manifest() {
                Ok(manifest) => {
                    (self.emit)(WorkerEvent::OnlineManifestLoaded(Box::new(manifest)));
                    (self.emit)(WorkerEvent::StatusInfo(
                        "Online firmware catalog updated".to_owned(),
                    ));
                }
                Err(err) => (self.emit)(WorkerEvent::Error(err.to_string())),
            },
            WorkerCommand::StartMouseDfu(source) => {
                if self.demo_mode {
                    (self.emit)(WorkerEvent::DfuFailed {
                        target: DfuTarget::Mouse,
                        error: "Demo Mode active".to_owned(),
                    });
                    return;
                }
                self.run_mouse_dfu(&source);
            }
            WorkerCommand::StartReceiverDfu(source) => {
                if self.demo_mode {
                    (self.emit)(WorkerEvent::DfuFailed {
                        target: DfuTarget::Receiver8K,
                        error: "Demo Mode active".to_owned(),
                    });
                    return;
                }
                self.run_receiver_dfu(&source);
            }
            other => self.handle_device_or_demo_command(other),
        }
    }

    fn run_mouse_dfu(&mut self, source: &FirmwareSource) {
        // Release active HID interface before entering bootloader 0xB021.
        self.clear_active_device();
        (self.emit)(WorkerEvent::DfuProgress(DfuProgress {
            mcu_label: "Mouse".to_owned(),
            phase: DfuPhase::Downloading,
            percent: 0.0,
            detail: "Loading mouse firmware image...".to_owned(),
        }));

        let (image, _) = match load_mouse_image(source) {
            Ok(loaded) => loaded,
            Err(err) => {
                (self.emit)(WorkerEvent::DfuFailed {
                    target: DfuTarget::Mouse,
                    error: err.to_string(),
                });
                self.try_connect_and_hydrate();
                return;
            }
        };

        let mut opener = RealHidOpener;
        let emit = &mut self.emit;
        let result = update_mouse(&mut opener, &image, DfuTiming::mcu0_fast(), |progress| {
            emit(WorkerEvent::DfuProgress(progress));
        });

        match result {
            Ok(_) => {
                (self.emit)(WorkerEvent::DfuCompleted(DfuTarget::Mouse));
                self.try_connect_and_hydrate();
            }
            Err(err) => {
                (self.emit)(WorkerEvent::DfuFailed {
                    target: DfuTarget::Mouse,
                    error: err.to_string(),
                });
                self.try_connect_and_hydrate();
            }
        }
    }

    fn run_receiver_dfu(&mut self, source: &FirmwareSource) {
        // Release active HID interface before entering bootloader 0xB022.
        self.clear_active_device();
        (self.emit)(WorkerEvent::DfuProgress(DfuProgress {
            mcu_label: "8K Receiver MCU0 (AT405)".to_owned(),
            phase: DfuPhase::Downloading,
            percent: 0.0,
            detail: "Loading 8K receiver dual-MCU firmware images...".to_owned(),
        }));

        let (mcu0, mcu1) = match load_receiver_8k_images(source) {
            Ok(loaded) => loaded,
            Err(err) => {
                (self.emit)(WorkerEvent::DfuFailed {
                    target: DfuTarget::Receiver8K,
                    error: err.to_string(),
                });
                self.try_connect_and_hydrate();
                return;
            }
        };

        let mut opener = RealHidOpener;
        let emit = &mut self.emit;
        let result = update_receiver_8k(
            &mut opener,
            &mcu0,
            &mcu1,
            DfuTiming::mcu0_fast(),
            DfuTiming::mcu1_rf(),
            |progress| emit(WorkerEvent::DfuProgress(progress)),
        );

        match result {
            Ok(_) => {
                (self.emit)(WorkerEvent::DfuCompleted(DfuTarget::Receiver8K));
                self.try_connect_and_hydrate();
            }
            Err(err) => {
                (self.emit)(WorkerEvent::DfuFailed {
                    target: DfuTarget::Receiver8K,
                    error: err.to_string(),
                });
                self.try_connect_and_hydrate();
            }
        }
    }
}

impl<T: HidTransport, E: FnMut(WorkerEvent)> DeviceWorker<T, E> {
    fn emit_state(&mut self) {
        (self.emit)(WorkerEvent::StateUpdated(Box::new(self.state.clone())));
    }

    fn clear_active_device(&mut self) {
        self.device = None;
        self.active_device_path = None;
        self.pending_battery_confirm_at = None;
    }

    fn reset_to_disconnected(&mut self) {
        self.state = MouseState::default();
        self.emit_state();
    }

    fn tick_battery_confirmation_or_poll(&mut self, now: Instant) {
        if matches!(self.pending_battery_confirm_at, Some(confirm_at) if now >= confirm_at) {
            self.pending_battery_confirm_at = None;
            self.poll_battery_with_device();
        } else if now.duration_since(self.last_battery_poll) >= self.poll_interval {
            self.poll_battery_with_device();
        }
    }

    fn probe_sleeping_mouse(&mut self, now: Instant) {
        self.last_reconnect_attempt = now;
        let Some(dev) = self.device.as_mut() else {
            return;
        };
        match dev.probe_mouse_awake() {
            Ok(()) => match R6DeviceManager::load_state(dev, ConnectionMode::Wireless8K) {
                Ok(loaded) => {
                    self.state = merge_loaded_state(&self.state, loaded);
                    self.last_battery_poll = now;
                    self.pending_battery_confirm_at =
                        (!self.state.mouse_asleep).then(|| now + BATTERY_SETTLE_DELAY);
                    self.emit_state();
                }
                Err(ProtocolError::Hid(_)) => {
                    self.clear_active_device();
                    self.reset_to_disconnected();
                }
                Err(_) => {}
            },
            Err(ProtocolError::Hid(_)) => {
                self.clear_active_device();
                self.reset_to_disconnected();
            }
            Err(ProtocolError::DeviceBusyTimeout { .. }) => {}
            Err(_) => {
                if matches!(dev.get_dongle_fw_version(), Err(ProtocolError::Hid(_))) {
                    self.clear_active_device();
                    self.reset_to_disconnected();
                }
            }
        }
    }

    fn poll_battery_with_device(&mut self) {
        let now = Instant::now();
        self.last_battery_poll = now;
        let Some(dev) = self.device.as_mut() else {
            return;
        };

        match dev.probe_battery_fast() {
            Ok(bat) => {
                if self.state.mouse_asleep {
                    self.state.mouse_asleep = false;
                    match R6DeviceManager::load_state(dev, self.state.connection_mode) {
                        Ok(loaded) => {
                            self.state = merge_loaded_state(&self.state, loaded);
                            self.pending_battery_confirm_at =
                                (!self.state.mouse_asleep).then(|| now + BATTERY_SETTLE_DELAY);
                            self.emit_state();
                        }
                        Err(ProtocolError::Hid(_)) => {
                            self.clear_active_device();
                            self.reset_to_disconnected();
                        }
                        Err(_) => {
                            self.state.battery = Some(bat);
                            self.pending_battery_confirm_at = Some(now + BATTERY_SETTLE_DELAY);
                            self.emit_state();
                        }
                    }
                } else {
                    self.state.battery = Some(bat);
                    (self.emit)(WorkerEvent::BatteryUpdated(Some(bat)));
                }
            }
            Err(ProtocolError::Hid(_)) => {
                self.clear_active_device();
                self.reset_to_disconnected();
            }
            Err(ProtocolError::DeviceBusyTimeout { .. })
                if self.state.connection_mode == ConnectionMode::Wireless8K =>
            {
                if dev.get_dongle_fw_version().is_ok() {
                    self.state.mouse_asleep = true;
                    self.state.battery = None;
                    self.pending_battery_confirm_at = None;
                    self.emit_state();
                } else {
                    self.clear_active_device();
                    self.reset_to_disconnected();
                }
            }
            Err(err) => {
                self.clear_active_device();
                self.reset_to_disconnected();
                (self.emit)(WorkerEvent::Error(err.to_string()));
            }
        }
    }

    fn handle_device_or_demo_command(&mut self, cmd: WorkerCommand) {
        match cmd {
            WorkerCommand::EnableDemoMode(enabled) => {
                self.demo_mode = enabled;
                if enabled {
                    let active_idx = usize::from(self.state.active_profile.min(MAX_PROFILES - 1));
                    self.state = self.demo_profiles[active_idx].clone();
                    self.state.connection_mode = ConnectionMode::Mock;
                    self.emit_state();
                    let macro_list: Vec<(u16, u32)> = self
                        .demo_macros
                        .iter()
                        .map(|(&id, ev)| {
                            (
                                id,
                                crate::protocol::commands::encode_macro_events(ev).len() as u32,
                            )
                        })
                        .collect();
                    (self.emit)(WorkerEvent::MacrosScanned(macro_list));
                } else if self.device.is_some() {
                    if let Some(dev) = self.device.as_mut() {
                        let mode = self.state.connection_mode;
                        let target_mode = if mode == ConnectionMode::Mock {
                            ConnectionMode::Disconnected
                        } else {
                            mode
                        };
                        if let Ok(loaded) = R6DeviceManager::load_state(dev, target_mode) {
                            self.state = loaded;
                            self.emit_state();
                            return;
                        }
                    }
                    self.clear_active_device();
                    self.reset_to_disconnected();
                } else {
                    self.clear_active_device();
                    self.reset_to_disconnected();
                }
            }
            WorkerCommand::UpdatePollInterval(secs) => {
                let clamped = secs.clamp(MIN_BATTERY_POLL_SECS, MAX_BATTERY_POLL_SECS);
                self.poll_interval = Duration::from_secs(clamped);
            }
            other => {
                if self.demo_mode {
                    self.handle_demo_command(other);
                } else {
                    self.handle_hardware_command(other);
                }
            }
        }
    }

    fn handle_demo_command(&mut self, cmd: WorkerCommand) {
        let cur_idx = usize::from(self.state.active_profile.min(MAX_PROFILES - 1));
        self.demo_profiles[cur_idx] = self.state.clone();

        match cmd {
            WorkerCommand::SetProfile(profile) => {
                let p = profile.min(MAX_PROFILES - 1);
                self.state = self.demo_profiles[usize::from(p)].clone();
                self.state.active_profile = p;
                self.state.connection_mode = ConnectionMode::Mock;
                self.emit_state();
            }
            WorkerCommand::ResetProfile(profile) => {
                let p = profile.min(MAX_PROFILES - 1);
                let mut reset = demo_initial_state();
                reset.active_profile = p;
                self.demo_profiles[usize::from(p)] = reset.clone();
                if self.state.active_profile == p {
                    self.state = reset;
                    self.emit_state();
                }
            }
            WorkerCommand::FactoryReset => {
                let base = demo_initial_state();
                for (idx, slot) in self.demo_profiles.iter_mut().enumerate() {
                    *slot = base.clone();
                    slot.active_profile = idx as u8;
                }
                self.state = self.demo_profiles[0].clone();
                self.emit_state();
            }
            WorkerCommand::SetPollingRate(rate) => {
                self.state.polling_rate = rate;
                self.emit_state();
            }
            WorkerCommand::SetActiveDpiStage(stage) => {
                let max_idx = self.state.dpi_stages.len().saturating_sub(1) as u8;
                self.state.active_dpi_stage = stage.min(max_idx);
                self.emit_state();
            }
            WorkerCommand::SetDpiStages(stages) => {
                if !stages.is_empty() {
                    let max_idx = stages.len().saturating_sub(1) as u8;
                    self.state.dpi_stages = stages;
                    self.state.active_dpi_stage = self.state.active_dpi_stage.min(max_idx);
                    self.emit_state();
                }
            }
            WorkerCommand::SetDpiXyIndependent(enabled) => {
                self.state.dpi_xy_independent = enabled;
                self.emit_state();
            }
            WorkerCommand::SetLod(lod) => {
                self.state.lod = lod;
                self.emit_state();
            }
            WorkerCommand::SetDebounce(ms) => {
                self.state.debounce_ms = ms;
                self.emit_state();
            }
            WorkerCommand::SetSleepSecs(secs) => {
                self.state.sleep_secs = secs;
                self.emit_state();
            }
            WorkerCommand::SetAngleSnap(enabled) => {
                self.state.angle_snap = enabled;
                self.emit_state();
            }
            WorkerCommand::SetMotionSync(enabled) => {
                self.state.motion_sync = enabled;
                self.emit_state();
            }
            WorkerCommand::SetRippleControl(enabled) => {
                self.state.ripple_control = enabled;
                self.emit_state();
            }
            WorkerCommand::SetSensorMoveWakeup(enabled) => {
                self.state.sensor_move_wakeup = enabled;
                self.emit_state();
            }
            WorkerCommand::SetTrackingMode(mode) => {
                self.state.tracking_mode = mode;
                self.emit_state();
            }
            WorkerCommand::SetDongleLed(enabled) => {
                self.state.dongle_led = enabled;
                self.emit_state();
            }
            WorkerCommand::SetButton { button, action } => {
                self.state.buttons.insert(button, action);
                self.emit_state();
            }
            WorkerCommand::ApplyProfileSnapshot(snapshot) => {
                let active_profile = self.state.active_profile;
                let fw_m = self.state.mouse_fw_version;
                let fw_d = self.state.dongle_fw_version;
                let fw_rf = self.state.dongle_rf_fw_version;
                let batt = self.state.battery;
                self.state = *snapshot;
                self.state.connection_mode = ConnectionMode::Mock;
                self.state.active_profile = active_profile;
                self.state.mouse_fw_version = fw_m;
                self.state.dongle_fw_version = fw_d;
                self.state.dongle_rf_fw_version = fw_rf;
                self.state.battery = batt;
                self.emit_state();
            }
            WorkerCommand::ScanMacros => {
                let list: Vec<(u16, u32)> = self
                    .demo_macros
                    .iter()
                    .map(|(&id, ev)| {
                        (
                            id,
                            crate::protocol::commands::encode_macro_events(ev).len() as u32,
                        )
                    })
                    .collect();
                (self.emit)(WorkerEvent::MacrosScanned(list));
            }
            WorkerCommand::ReadMacro(macro_id) => {
                let events = self.demo_macros.get(&macro_id).cloned().unwrap_or_default();
                (self.emit)(WorkerEvent::MacroLoaded { macro_id, events });
            }
            WorkerCommand::WriteMacro { macro_id, events } => {
                self.demo_macros.insert(macro_id, events);
                let list: Vec<(u16, u32)> = self
                    .demo_macros
                    .iter()
                    .map(|(&id, ev)| {
                        (
                            id,
                            crate::protocol::commands::encode_macro_events(ev).len() as u32,
                        )
                    })
                    .collect();
                (self.emit)(WorkerEvent::MacrosScanned(list));
                (self.emit)(WorkerEvent::StatusInfo(format!(
                    "Demo macro slot #{macro_id} updated"
                )));
            }
            WorkerCommand::DeleteMacro(macro_id) => {
                self.demo_macros.remove(&macro_id);
                let list: Vec<(u16, u32)> = self
                    .demo_macros
                    .iter()
                    .map(|(&id, ev)| {
                        (
                            id,
                            crate::protocol::commands::encode_macro_events(ev).len() as u32,
                        )
                    })
                    .collect();
                (self.emit)(WorkerEvent::MacrosScanned(list));
            }
            WorkerCommand::StartPairing => {
                (self.emit)(WorkerEvent::PairingStatus(1));
            }
            WorkerCommand::CheckPairingStatus => {
                (self.emit)(WorkerEvent::PairingStatus(2));
            }
            WorkerCommand::Reconnect
            | WorkerCommand::RefreshTelemetry
            | WorkerCommand::EnableDemoMode(_)
            | WorkerCommand::UpdatePollInterval(_)
            | WorkerCommand::CheckOnlineFirmware
            | WorkerCommand::StartMouseDfu(_)
            | WorkerCommand::StartReceiverDfu(_)
            | WorkerCommand::Shutdown => {}
        }

        let updated_idx = usize::from(self.state.active_profile.min(MAX_PROFILES - 1));
        self.demo_profiles[updated_idx] = self.state.clone();
    }

    fn handle_hardware_command(&mut self, cmd: WorkerCommand) {
        let Some(dev) = self.device.as_mut() else {
            (self.emit)(WorkerEvent::Error(ProtocolError::NotConnected.to_string()));
            return;
        };
        let mode = self.state.connection_mode;

        let res: Result<bool, ProtocolError> = (|| match cmd {
            WorkerCommand::SetProfile(profile) => {
                self.state = R6DeviceManager::switch_profile_and_reload(dev, mode, profile)?;
                Ok(true)
            }
            WorkerCommand::ResetProfile(profile) => {
                dev.reset_profile(profile)?;
                self.state = R6DeviceManager::load_state(dev, mode)?;
                Ok(true)
            }
            WorkerCommand::FactoryReset => {
                dev.factory_reset()?;
                self.state = R6DeviceManager::load_state(dev, mode)?;
                Ok(true)
            }
            WorkerCommand::SetPollingRate(rate) => {
                R6DeviceManager::apply_polling_rate(dev, &mut self.state, rate)?;
                Ok(true)
            }
            WorkerCommand::SetActiveDpiStage(stage) => {
                R6DeviceManager::apply_active_dpi_stage(dev, &mut self.state, stage)?;
                Ok(true)
            }
            WorkerCommand::SetDpiStages(stages) => {
                R6DeviceManager::apply_dpi_stages(dev, &mut self.state, stages)?;
                Ok(true)
            }
            WorkerCommand::SetDpiXyIndependent(enabled) => {
                R6DeviceManager::apply_dpi_xy_independent(dev, &mut self.state, enabled)?;
                Ok(true)
            }
            WorkerCommand::SetLod(lod) => {
                R6DeviceManager::apply_lod(dev, &mut self.state, lod)?;
                Ok(true)
            }
            WorkerCommand::SetDebounce(ms) => {
                R6DeviceManager::apply_debounce_time(dev, &mut self.state, ms)?;
                Ok(true)
            }
            WorkerCommand::SetSleepSecs(secs) => {
                R6DeviceManager::apply_sleep_time(dev, &mut self.state, secs)?;
                Ok(true)
            }
            WorkerCommand::SetAngleSnap(enabled) => {
                R6DeviceManager::apply_angle_snap(dev, &mut self.state, enabled)?;
                Ok(true)
            }
            WorkerCommand::SetMotionSync(enabled) => {
                R6DeviceManager::apply_motion_sync(dev, &mut self.state, enabled)?;
                Ok(true)
            }
            WorkerCommand::SetRippleControl(enabled) => {
                R6DeviceManager::apply_ripple_control(dev, &mut self.state, enabled)?;
                Ok(true)
            }
            WorkerCommand::SetSensorMoveWakeup(enabled) => {
                R6DeviceManager::apply_sensor_move_wakeup(dev, &mut self.state, enabled)?;
                Ok(true)
            }
            WorkerCommand::SetTrackingMode(tracking_mode) => {
                R6DeviceManager::apply_tracking_mode(dev, &mut self.state, tracking_mode)?;
                Ok(true)
            }
            WorkerCommand::SetDongleLed(enabled) => {
                R6DeviceManager::apply_dongle_led(dev, &mut self.state, enabled)?;
                Ok(true)
            }
            WorkerCommand::SetButton { button, action } => {
                R6DeviceManager::apply_button(dev, &mut self.state, button, action)?;
                Ok(true)
            }
            WorkerCommand::ApplyProfileSnapshot(snapshot) => {
                apply_snapshot_to_device(dev, &mut self.state, *snapshot)?;
                Ok(true)
            }
            WorkerCommand::ScanMacros => {
                let list = dev.get_existing_macros()?;
                (self.emit)(WorkerEvent::MacrosScanned(list));
                Ok(false)
            }
            WorkerCommand::ReadMacro(macro_id) => {
                let events = dev.download_macro(macro_id)?;
                (self.emit)(WorkerEvent::MacroLoaded { macro_id, events });
                Ok(false)
            }
            WorkerCommand::WriteMacro { macro_id, events } => {
                R6DeviceManager::upload_macro(dev, macro_id, &events)?;
                let list = dev.get_existing_macros()?;
                (self.emit)(WorkerEvent::MacrosScanned(list));
                (self.emit)(WorkerEvent::StatusInfo(format!(
                    "Macro slot #{macro_id} written to mouse"
                )));
                Ok(false)
            }
            WorkerCommand::DeleteMacro(macro_id) => {
                dev.delete_macro(macro_id)?;
                let list = dev.get_existing_macros()?;
                (self.emit)(WorkerEvent::MacrosScanned(list));
                Ok(false)
            }
            WorkerCommand::StartPairing => {
                dev.set_pair_status(1)?;
                let status = dev.get_pair_status().unwrap_or(1);
                (self.emit)(WorkerEvent::PairingStatus(status));
                Ok(false)
            }
            WorkerCommand::CheckPairingStatus => {
                let status = dev.get_pair_status()?;
                (self.emit)(WorkerEvent::PairingStatus(status));
                Ok(false)
            }
            WorkerCommand::Reconnect
            | WorkerCommand::RefreshTelemetry
            | WorkerCommand::EnableDemoMode(_)
            | WorkerCommand::UpdatePollInterval(_)
            | WorkerCommand::CheckOnlineFirmware
            | WorkerCommand::StartMouseDfu(_)
            | WorkerCommand::StartReceiverDfu(_)
            | WorkerCommand::Shutdown => Ok(false),
        })();

        match res {
            Ok(true) => self.emit_state(),
            Ok(false) => {}
            Err(err) => (self.emit)(WorkerEvent::Error(err.to_string())),
        }
    }
}

fn apply_snapshot_to_device<T: HidTransport>(
    dev: &mut R6Device<T>,
    state: &mut MouseState,
    snapshot: MouseState,
) -> Result<(), ProtocolError> {
    R6DeviceManager::apply_polling_rate(dev, state, snapshot.polling_rate)?;
    if !snapshot.dpi_stages.is_empty() {
        R6DeviceManager::apply_dpi_stages(dev, state, snapshot.dpi_stages)?;
        let max_stage = state.dpi_stages.len().saturating_sub(1) as u8;
        R6DeviceManager::apply_active_dpi_stage(
            dev,
            state,
            snapshot.active_dpi_stage.min(max_stage),
        )?;
    }
    R6DeviceManager::apply_dpi_xy_independent(dev, state, snapshot.dpi_xy_independent)?;
    R6DeviceManager::apply_lod(dev, state, snapshot.lod)?;
    R6DeviceManager::apply_debounce_time(dev, state, snapshot.debounce_ms)?;
    R6DeviceManager::apply_sleep_time(dev, state, snapshot.sleep_secs)?;
    R6DeviceManager::apply_angle_snap(dev, state, snapshot.angle_snap)?;
    R6DeviceManager::apply_motion_sync(dev, state, snapshot.motion_sync)?;
    R6DeviceManager::apply_ripple_control(dev, state, snapshot.ripple_control)?;
    R6DeviceManager::apply_sensor_move_wakeup(dev, state, snapshot.sensor_move_wakeup)?;
    R6DeviceManager::apply_tracking_mode(dev, state, snapshot.tracking_mode)?;
    if state.connection_mode == ConnectionMode::Wireless8K {
        R6DeviceManager::apply_dongle_led(dev, state, snapshot.dongle_led)?;
    }
    for (button, action) in snapshot.buttons {
        R6DeviceManager::apply_button(dev, state, button, action)?;
    }
    Ok(())
}

fn merge_loaded_state(previous: &MouseState, loaded: MouseState) -> MouseState {
    if loaded.connection_mode == ConnectionMode::Wireless8K
        && loaded.mouse_asleep
        && previous.connection_mode == ConnectionMode::Wireless8K
        && previous.mouse_fw_version.is_some()
    {
        let mut merged = previous.clone();
        merged.connection_mode = ConnectionMode::Wireless8K;
        merged.mouse_asleep = true;
        merged.battery = None;
        merged.dongle_fw_version = loaded.dongle_fw_version.or(merged.dongle_fw_version);
        merged.dongle_rf_fw_version = loaded.dongle_rf_fw_version.or(merged.dongle_rf_fw_version);
        merged.dongle_led = loaded.dongle_led;
        merged
    } else {
        loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::mock::MockHidTransport;

    #[test]
    fn demo_worker_updates_state_macros_and_profiles_cleanly() {
        let (tx, rx) = mpsc::channel();
        let demo_profiles = std::array::from_fn(|idx| {
            let mut s = demo_initial_state();
            s.active_profile = idx as u8;
            s
        });
        let mut worker: DeviceWorker<MockHidTransport, _> = DeviceWorker {
            device: None,
            active_device_path: None,
            hid_api: None,
            state: MouseState::default(),
            demo_mode: false,
            demo_profiles,
            demo_macros: demo_initial_macros(),
            poll_interval: Duration::from_secs(15),
            last_battery_poll: Instant::now(),
            last_reconnect_attempt: Instant::now(),
            last_topology_check: Instant::now(),
            pending_battery_confirm_at: None,
            last_failed_topology: None,
            emit: move |evt| {
                let _ = tx.send(evt);
            },
        };

        worker.handle_device_or_demo_command(WorkerCommand::EnableDemoMode(true));
        assert_eq!(worker.state.connection_mode, ConnectionMode::Mock);

        worker.handle_device_or_demo_command(WorkerCommand::SetPollingRate(PollingRate::Hz4000));
        assert_eq!(worker.state.polling_rate, PollingRate::Hz4000);

        worker.handle_device_or_demo_command(WorkerCommand::SetProfile(1));
        assert_eq!(worker.state.active_profile, 1);
        assert_eq!(worker.state.polling_rate, PollingRate::Hz1000);

        worker.handle_device_or_demo_command(WorkerCommand::SetProfile(0));
        assert_eq!(worker.state.polling_rate, PollingRate::Hz4000);

        let macro_steps = vec![
            MacroEvent::KeyDown(0x05),
            MacroEvent::DelayMs(40),
            MacroEvent::KeyUp(0x05),
        ];
        worker.handle_device_or_demo_command(WorkerCommand::WriteMacro {
            macro_id: 3,
            events: macro_steps.clone(),
        });
        worker.handle_device_or_demo_command(WorkerCommand::ReadMacro(3));
        assert!(rx.try_iter().any(|e| matches!(
            e,
            WorkerEvent::MacroLoaded { macro_id: 3, events: loaded } if loaded == macro_steps
        )));

        worker.handle_device_or_demo_command(WorkerCommand::ResetProfile(0));
        assert_eq!(worker.state.polling_rate, PollingRate::Hz1000);

        worker.handle_device_or_demo_command(WorkerCommand::EnableDemoMode(false));
        assert_eq!(worker.state.connection_mode, ConnectionMode::Disconnected);
    }

    #[test]
    fn mock_hardware_worker_applies_commands_and_snapshot() {
        let transport = MockHidTransport::with_handler(|req| {
            vec![Ok(MockHidTransport::ok_response_for(req, &[]).to_vec())]
        });
        let dev = R6Device::with_delay_ms(transport, 0);
        let mut emitted = Vec::new();

        let demo_profiles = std::array::from_fn(|_| demo_initial_state());
        let mut worker = DeviceWorker {
            device: Some(dev),
            active_device_path: None,
            hid_api: None,
            state: MouseState {
                connection_mode: ConnectionMode::Wireless8K,
                ..MouseState::default()
            },
            demo_mode: false,
            demo_profiles,
            demo_macros: BTreeMap::new(),
            poll_interval: Duration::from_secs(15),
            last_battery_poll: Instant::now(),
            last_reconnect_attempt: Instant::now(),
            last_topology_check: Instant::now(),
            pending_battery_confirm_at: None,
            last_failed_topology: None,
            emit: |evt| emitted.push(evt),
        };

        let imported = MouseState {
            polling_rate: PollingRate::Hz8000,
            lod: Lod::Mm0_7,
            debounce_ms: 2,
            sleep_secs: 180,
            dongle_led: false,
            ..MouseState::default()
        };

        worker
            .handle_device_or_demo_command(WorkerCommand::ApplyProfileSnapshot(Box::new(imported)));
        assert_eq!(worker.state.polling_rate, PollingRate::Hz8000);
        assert_eq!(worker.state.lod, Lod::Mm0_7);
        assert_eq!(worker.state.debounce_ms, 2);
        assert_eq!(worker.state.sleep_secs, 180);
        assert!(!worker.state.dongle_led);
        assert!(matches!(emitted.last(), Some(WorkerEvent::StateUpdated(_))));
    }

    fn busy_probe_responses() -> Vec<Result<Vec<u8>, ProtocolError>> {
        (0..4)
            .map(|_| Ok(MockHidTransport::status_response(0x00).to_vec()))
            .collect()
    }

    #[test]
    fn wireless_8k_battery_busy_timeout_marks_mouse_asleep_without_error() {
        let transport = MockHidTransport::with_handler(|req| {
            match (req[3], req[5], req[6]) {
                // Fast battery probe: return busy (0x00) for initial read + 3 quick polls.
                (2, 0, 0x83) => busy_probe_responses(),
                // Dongle FW version still responds OK -> dongle is plugged in, mouse asleep.
                (0, 0, 0x81) => {
                    let mut resp = MockHidTransport::ok_response_for(req, &[]);
                    resp[7..11].copy_from_slice(&[0, 0, 3, 0]);
                    vec![Ok(resp.to_vec())]
                }
                _ => panic!("unexpected command: {:02X?}", &req[3..7]),
            }
        });

        let dev = R6Device::with_delay_ms(transport, 0);
        let mut emitted = Vec::new();
        let demo_profiles = std::array::from_fn(|_| demo_initial_state());
        let mut worker = DeviceWorker {
            device: Some(dev),
            active_device_path: None,
            hid_api: None,
            state: MouseState {
                connection_mode: ConnectionMode::Wireless8K,
                mouse_asleep: false,
                battery: Some(BatteryStatus {
                    is_charging: false,
                    percent: 80,
                }),
                polling_rate: PollingRate::Hz4000,
                ..MouseState::default()
            },
            demo_mode: false,
            demo_profiles,
            demo_macros: BTreeMap::new(),
            poll_interval: Duration::from_secs(15),
            last_battery_poll: Instant::now(),
            last_reconnect_attempt: Instant::now(),
            last_topology_check: Instant::now(),
            pending_battery_confirm_at: None,
            last_failed_topology: None,
            emit: |evt| emitted.push(evt),
        };

        worker.poll_battery_with_device();

        assert!(worker.device.is_some());
        assert_eq!(worker.state.connection_mode, ConnectionMode::Wireless8K);
        assert!(worker.state.mouse_asleep);
        assert!(worker.state.battery.is_none());
        assert_eq!(worker.state.polling_rate, PollingRate::Hz4000);
        assert!(!emitted.iter().any(|e| matches!(e, WorkerEvent::Error(_))));
        assert!(matches!(emitted.last(), Some(WorkerEvent::StateUpdated(_))));
    }

    #[test]
    fn wireless_8k_sleeping_wake_probe_reloads_and_hid_error_disconnects() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU8, Ordering};

        // mode 0 = sleeping (busy), mode 1 = awake (OK), mode 2 = unplugged (HidError)
        let hw_mode = Arc::new(AtomicU8::new(0));
        let hw_mode_cb = Arc::clone(&hw_mode);
        let transport =
            MockHidTransport::with_handler(move |req| match hw_mode_cb.load(Ordering::SeqCst) {
                0 => busy_probe_responses(),
                1 => {
                    let mut resp = MockHidTransport::ok_response_for(req, &[]);
                    match (req[3], req[5], req[6]) {
                        (2, 0, 0x85) => resp[7] = 1,
                        (2, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 1]),
                        (0, 0, 0x81) => resp[7..11].copy_from_slice(&[0, 0, 3, 0]),
                        (2, 0, 0x83) => resp[8] = 91,
                        (2, 1, 0x80) => resp[8] = 128,
                        (2, 1, 0x82) => resp[8] = 1,
                        (2, 1, 0x81) => {
                            resp[8] = 1;
                            resp[9..13].copy_from_slice(&[0x03, 0x20, 0x03, 0x20]);
                        }
                        (2, 1, 0x88) => resp[8] = 1,
                        _ => {}
                    }
                    vec![Ok(resp.to_vec())]
                }
                _ => vec![Err(ProtocolError::Hid(hidapi::HidError::HidApiError {
                    message: "dongle unplugged".to_owned(),
                }))],
            });

        let dev = R6Device::with_delay_ms(transport, 0);
        let (tx, rx) = mpsc::channel();
        let demo_profiles = std::array::from_fn(|_| demo_initial_state());
        let mut worker = DeviceWorker {
            device: Some(dev),
            active_device_path: Some("dongle-path".to_owned()),
            hid_api: None,
            state: MouseState {
                connection_mode: ConnectionMode::Wireless8K,
                mouse_asleep: true,
                ..MouseState::default()
            },
            demo_mode: false,
            demo_profiles,
            demo_macros: BTreeMap::new(),
            poll_interval: Duration::from_secs(15),
            last_battery_poll: Instant::now(),
            last_reconnect_attempt: Instant::now()
                .checked_sub(RECONNECT_INTERVAL)
                .unwrap_or_else(Instant::now),
            last_topology_check: Instant::now(),
            pending_battery_confirm_at: None,
            last_failed_topology: None,
            emit: move |evt| {
                let _ = tx.send(evt);
            },
        };

        // 1. Still asleep -> keeps device & Wireless8K + mouse_asleep=true.
        worker.probe_sleeping_mouse(Instant::now());
        assert!(worker.device.is_some());
        assert_eq!(worker.state.connection_mode, ConnectionMode::Wireless8K);
        assert!(worker.state.mouse_asleep);
        assert!(rx.try_recv().is_err());

        // 2. Wakes up -> full hydration succeeds and clears mouse_asleep.
        hw_mode.store(1, Ordering::SeqCst);
        worker.probe_sleeping_mouse(Instant::now());
        assert!(worker.device.is_some());
        assert!(!worker.state.mouse_asleep);
        assert!(worker.pending_battery_confirm_at.is_some());
        assert_eq!(worker.state.polling_rate, PollingRate::Hz8000);
        assert_eq!(
            worker.state.battery,
            Some(BatteryStatus {
                is_charging: false,
                percent: 91
            })
        );
        let wake_events: Vec<_> = rx.try_iter().collect();
        assert!(matches!(
            wake_events.last(),
            Some(WorkerEvent::StateUpdated(_))
        ));

        // 3. Dongle unplugged during battery poll -> resets to Disconnected without Error.
        hw_mode.store(2, Ordering::SeqCst);
        worker.poll_battery_with_device();
        assert!(worker.device.is_none());
        assert!(worker.active_device_path.is_none());
        assert!(worker.pending_battery_confirm_at.is_none());
        assert_eq!(worker.state.connection_mode, ConnectionMode::Disconnected);
        let unplug_events: Vec<_> = rx.try_iter().collect();
        assert!(
            !unplug_events
                .iter()
                .any(|e| matches!(e, WorkerEvent::Error(_)))
        );
        assert!(matches!(
            unplug_events.last(),
            Some(WorkerEvent::StateUpdated(_))
        ));
    }

    #[test]
    fn merge_loaded_state_preserves_cached_mouse_settings_when_sleeping() {
        let cached = MouseState {
            connection_mode: ConnectionMode::Wireless8K,
            mouse_asleep: false,
            mouse_fw_version: Some(FirmwareVersion::from_parts(0, 0, 3, 1)),
            dongle_fw_version: Some(FirmwareVersion::from_parts(0, 0, 2, 9)),
            polling_rate: PollingRate::Hz4000,
            battery: Some(BatteryStatus {
                is_charging: false,
                percent: 70,
            }),
            ..MouseState::default()
        };
        let sleeping_load = MouseState {
            connection_mode: ConnectionMode::Wireless8K,
            mouse_asleep: true,
            dongle_fw_version: Some(FirmwareVersion::from_parts(0, 0, 3, 0)),
            dongle_rf_fw_version: Some(FirmwareVersion::from_parts(0, 0, 3, 0)),
            dongle_led: false,
            battery: None,
            ..MouseState::default()
        };

        let merged = merge_loaded_state(&cached, sleeping_load);
        assert_eq!(merged.connection_mode, ConnectionMode::Wireless8K);
        assert!(merged.mouse_asleep);
        assert!(merged.battery.is_none());
        assert_eq!(
            merged.mouse_fw_version,
            Some(FirmwareVersion::from_parts(0, 0, 3, 1))
        );
        assert_eq!(merged.polling_rate, PollingRate::Hz4000);
        assert_eq!(
            merged.dongle_fw_version,
            Some(FirmwareVersion::from_parts(0, 0, 3, 0))
        );
        assert!(!merged.dongle_led);
    }

    #[test]
    fn decide_topology_action_handles_wired_wireless_replug_and_unplug() {
        let wired_a = r"\\?\hid#vid_373e&pid_0021&mi_02#a";
        let wired_b = r"\\?\hid#vid_373e&pid_0021&mi_02#b";
        let dongle_a = r"\\?\hid#vid_373e&pid_0022&mi_02#a";
        let dongle_b = r"\\?\hid#vid_373e&pid_0022&mi_02#b";

        let empty = UsbTopologySnapshot::default();
        let wired_only = UsbTopologySnapshot {
            wired_paths: vec![wired_a.to_owned()],
            dongle_paths: Vec::new(),
        };
        let wired_moved = UsbTopologySnapshot {
            wired_paths: vec![wired_b.to_owned()],
            dongle_paths: Vec::new(),
        };
        let dongle_only = UsbTopologySnapshot {
            wired_paths: Vec::new(),
            dongle_paths: vec![dongle_a.to_owned()],
        };
        let dongle_moved = UsbTopologySnapshot {
            wired_paths: Vec::new(),
            dongle_paths: vec![dongle_b.to_owned()],
        };
        let both = UsbTopologySnapshot {
            wired_paths: vec![wired_a.to_owned()],
            dongle_paths: vec![dongle_a.to_owned()],
        };

        // Steady-state NoChange cases
        assert_eq!(
            decide_topology_action(false, ConnectionMode::Disconnected, None, &empty),
            TopologyAction::NoChange
        );
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wired, Some(wired_a), &wired_only),
            TopologyAction::NoChange
        );
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wired, Some(wired_a), &both),
            TopologyAction::NoChange
        );
        assert_eq!(
            decide_topology_action(
                true,
                ConnectionMode::Wireless8K,
                Some(dongle_a),
                &dongle_only
            ),
            TopologyAction::NoChange
        );

        // Disconnected -> Wired / Wireless8K
        assert_eq!(
            decide_topology_action(false, ConnectionMode::Disconnected, None, &wired_only),
            TopologyAction::Reconnect
        );
        assert_eq!(
            decide_topology_action(false, ConnectionMode::Disconnected, None, &dongle_only),
            TopologyAction::Reconnect
        );

        // Wireless8K -> Wired (cable plugged in while dongle remains attached or alone)
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wireless8K, Some(dongle_a), &both),
            TopologyAction::Reconnect
        );
        assert_eq!(
            decide_topology_action(
                true,
                ConnectionMode::Wireless8K,
                Some(dongle_a),
                &wired_only
            ),
            TopologyAction::Reconnect
        );

        // Wired -> Wireless8K (cable unplugged while dongle remains attached)
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wired, Some(wired_a), &dongle_only),
            TopologyAction::Reconnect
        );

        // Unplug to Disconnected
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wired, Some(wired_a), &empty),
            TopologyAction::Disconnect
        );
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wireless8K, Some(dongle_a), &empty),
            TopologyAction::Disconnect
        );
        assert_eq!(
            decide_topology_action(false, ConnectionMode::Wired, None, &empty),
            TopologyAction::Disconnect
        );

        // Port move / HID path change within the same mode
        assert_eq!(
            decide_topology_action(true, ConnectionMode::Wired, Some(wired_a), &wired_moved),
            TopologyAction::Reconnect
        );
        assert_eq!(
            decide_topology_action(
                true,
                ConnectionMode::Wireless8K,
                Some(dongle_a),
                &dongle_moved
            ),
            TopologyAction::Reconnect
        );
    }

    #[test]
    fn pending_battery_confirmation_fires_once_before_poll_interval() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let poll_count = Arc::new(AtomicUsize::new(0));
        let poll_count_cb = Arc::clone(&poll_count);
        let transport = MockHidTransport::with_handler(move |req| match (req[3], req[5], req[6]) {
            (2, 0, 0x83) => {
                poll_count_cb.fetch_add(1, Ordering::SeqCst);
                let mut resp = MockHidTransport::ok_response_for(req, &[]);
                resp[7] = 1;
                resp[8] = 94;
                vec![Ok(resp.to_vec())]
            }
            _ => panic!("unexpected command: {:02X?}", &req[3..7]),
        });

        let dev = R6Device::with_delay_ms(transport, 0);
        let (tx, rx) = mpsc::channel();
        let demo_profiles = std::array::from_fn(|_| demo_initial_state());
        let now = Instant::now();
        let mut worker = DeviceWorker {
            device: Some(dev),
            active_device_path: Some("dongle-path".to_owned()),
            hid_api: None,
            state: MouseState {
                connection_mode: ConnectionMode::Wireless8K,
                mouse_asleep: false,
                battery: Some(BatteryStatus {
                    is_charging: false,
                    percent: 50,
                }),
                ..MouseState::default()
            },
            demo_mode: false,
            demo_profiles,
            demo_macros: BTreeMap::new(),
            poll_interval: Duration::from_secs(60),
            last_battery_poll: now,
            last_reconnect_attempt: now,
            last_topology_check: now,
            pending_battery_confirm_at: Some(now),
            last_failed_topology: None,
            emit: move |evt| {
                let _ = tx.send(evt);
            },
        };

        worker.tick_battery_confirmation_or_poll(now);

        assert_eq!(poll_count.load(Ordering::SeqCst), 1);
        assert!(worker.pending_battery_confirm_at.is_none());
        let expected_battery = BatteryStatus {
            is_charging: true,
            percent: 94,
        };
        assert_eq!(worker.state.battery, Some(expected_battery));
        let first_events: Vec<_> = rx.try_iter().collect();
        assert_eq!(first_events.len(), 1);
        assert!(matches!(
            first_events.first(),
            Some(WorkerEvent::BatteryUpdated(Some(bat))) if *bat == expected_battery
        ));

        // Second immediate call before poll_interval must not re-poll.
        worker.tick_battery_confirmation_or_poll(now);
        worker.tick_battery_confirmation_or_poll(Instant::now());
        assert_eq!(poll_count.load(Ordering::SeqCst), 1);
        assert!(rx.try_recv().is_err());
    }
}
