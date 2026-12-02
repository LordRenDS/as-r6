//! AttackShark R6 USB HID protocol layer.
//!
//! Provides hardware constants, HID transport abstractions (`HidTransport`,
//! `RealHidTransport`, and `mock::MockHidTransport`), pure packet builders and
//! response parsers (`commands`), and stateful device communication with
//! retry handling (`device`).

pub mod commands;
pub mod device;

use std::ffi::CString;

use hidapi::{HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// AttackShark USB Vendor ID (`0x373E`).
pub const VID_ATTACK_SHARK: u16 = 0x373E;
/// AttackShark R6 wired USB Mouse Product ID (`0x0021`).
pub const PID_R6_WIRED: u16 = 0x0021;
/// AttackShark R6 8K Wireless Dongle Product ID (`0x0022`).
pub const PID_R6_DONGLE_8K: u16 = 0x0022;
/// AttackShark R6 Mouse Bootloader Product ID (`0xB021`).
pub const PID_R6_MOUSE_BL: u16 = 0xB021;
/// AttackShark R6 8K Dongle Bootloader Product ID (`0xB022`).
pub const PID_R6_DONGLE_BL: u16 = 0xB022;

/// Total HID Feature Report length in bytes, including leading Report ID `0x00`.
pub const REPORT_LEN: usize = 65;
/// HID Report ID prepended to every 65-byte report.
pub const REPORT_ID: u8 = 0x00;

/// Standard protocol ACK status byte at `resp[1]`.
pub const STATUS_OK: u8 = 0xA1;
/// Alternate ACK status byte observed in bootloader/DFU responses.
pub const STATUS_ALT_OK: u8 = 0x02;

/// Target ID for the 8K Dongle primary MCU (AT405 / MCU0).
pub const TARGET_DONGLE_MCU0: u8 = 0x00;
/// Target ID for the 8K Dongle RF radio MCU (820 RF / MCU1).
pub const TARGET_DONGLE_RF_MCU1: u8 = 0x01;
/// Target ID for the Mouse (wired or proxied via 8K dongle).
pub const TARGET_MOUSE: u8 = 0x02;

/// Command category: system, battery, profile, sleep, debounce, pairing.
pub const CAT_SYSTEM: u8 = 0x00;
/// Command category: polling rate, DPI stages, LOD, sensor flags.
pub const CAT_PERFORMANCE: u8 = 0x01;
/// Command category: DPI stage colors and dongle LED.
pub const CAT_LIGHTING: u8 = 0x02;
/// Command category: button remapping.
pub const CAT_BUTTONS: u8 = 0x03;
/// Command category: macro allocation, upload, download, and deletion.
pub const CAT_MACROS: u8 = 0x04;
/// Command category: firmware DFU bootloader operations.
pub const CAT_BOOTLOADER: u8 = 0xB0;

/// Maximum inner busy-wait polls when response status byte is `< STATUS_OK`.
pub const MAX_BUSY_POLLS: usize = 30;
/// Maximum outer resend attempts when device remains busy or returns `> STATUS_OK`.
pub const MAX_OUTER_RETRIES: usize = 5;

/// Default inter-command delay in milliseconds (`DriverCore` uses 30 ms).
pub const DEFAULT_DELAY_MS: u64 = 30;

/// Errors returned by the AttackShark R6 HID protocol layer.
#[derive(Debug, Error)]
pub enum ProtocolError {
    /// Underlying `hidapi` I/O or enumeration failure.
    #[error("HID communication error: {0}")]
    Hid(#[from] hidapi::HidError),

    /// No matching AttackShark R6 HID device/interface was found.
    #[error("AttackShark R6 device not found")]
    DeviceNotFound,

    /// Device path could not be converted into a C-compatible string.
    #[error("invalid HID device path: {0}")]
    InvalidPath(String),

    /// Device remained busy (`status < 0xA1`) across all polls and outer retries.
    #[error("device stayed busy after {polls} polls (last status: 0x{last_status:02X})")]
    DeviceBusyTimeout {
        /// Number of inner busy polls performed on the final attempt.
        polls: usize,
        /// Last status byte observed at `resp[1]`.
        last_status: u8,
    },

    /// Device rejected or failed the command (`status > 0xA1`) across all retries.
    #[error("command failed after {attempts} attempts (status: 0x{status:02X})")]
    CommandFailed {
        /// Number of outer command send attempts performed.
        attempts: usize,
        /// Last error status byte observed at `resp[1]`.
        status: u8,
    },

    /// Device returned malformed, truncated, or out-of-range response payload.
    #[error("invalid response for {context}: {detail}")]
    InvalidResponse {
        /// Command or parser context where validation failed.
        context: &'static str,
        /// Human-readable description of the mismatch.
        detail: String,
    },

    /// Caller supplied an out-of-range parameter or unsupported payload size.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Operation requires an active device connection.
    #[error("device is not connected")]
    NotConnected,
}

/// Summary metadata for an enumerated AttackShark R6 HID interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidDeviceSummary {
    /// USB Vendor ID (expected `VID_ATTACK_SHARK` = `0x373E`).
    pub vid: u16,
    /// USB Product ID (`0x0021`, `0x0022`, `0xB021`, or `0xB022`).
    pub pid: u16,
    /// Platform HID device path used to open the specific interface.
    pub path: String,
    /// USB interface number reported by the OS (`2` for `MI_02`, or `-1`).
    pub interface_number: i32,
    /// Optional USB product description string.
    pub product_string: Option<String>,
    /// Whether this PID represents a DFU bootloader device (`0xB021`/`0xB022`).
    pub is_bootloader: bool,
}

/// Observed AttackShark R6 normal-mode USB device presence (`0x0021` / `0x0022`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsbTopologySnapshot {
    /// Active HID paths enumerated for the wired mouse (`PID 0x0021`, `MI_02`).
    pub wired_paths: Vec<String>,
    /// Active HID paths enumerated for the 8K receiver (`PID 0x0022`, `MI_02`).
    pub dongle_paths: Vec<String>,
}

impl UsbTopologySnapshot {
    /// Collects normal-mode AttackShark R6 device paths from enumerated HID summaries,
    /// ignoring bootloader PIDs.
    #[must_use]
    pub fn from_summaries(summaries: &[HidDeviceSummary]) -> Self {
        let mut snapshot = Self::default();
        for s in summaries {
            match s.pid {
                PID_R6_WIRED => snapshot.wired_paths.push(s.path.clone()),
                PID_R6_DONGLE_8K => snapshot.dongle_paths.push(s.path.clone()),
                _ => {}
            }
        }
        snapshot
    }

    /// Returns the preferred normal-mode connection based on attached USB interfaces
    /// (`Wired` > `Wireless8K` > `Disconnected`).
    #[must_use]
    pub fn preferred_mode(&self) -> commands::ConnectionMode {
        if !self.wired_paths.is_empty() {
            commands::ConnectionMode::Wired
        } else if !self.dongle_paths.is_empty() {
            commands::ConnectionMode::Wireless8K
        } else {
            commands::ConnectionMode::Disconnected
        }
    }

    /// Returns `true` if `path` is present in the snapshot for `mode`.
    #[must_use]
    pub fn contains_path(&self, mode: commands::ConnectionMode, path: &str) -> bool {
        match mode {
            commands::ConnectionMode::Wired => self.wired_paths.iter().any(|p| p == path),
            commands::ConnectionMode::Wireless8K => self.dongle_paths.iter().any(|p| p == path),
            commands::ConnectionMode::Disconnected | commands::ConnectionMode::Mock => false,
        }
    }
}

/// Returns `true` if `pid` is one of the known AttackShark R6 PIDs.
#[must_use]
pub const fn is_known_r6_pid(pid: u16) -> bool {
    matches!(
        pid,
        PID_R6_WIRED | PID_R6_DONGLE_8K | PID_R6_MOUSE_BL | PID_R6_DONGLE_BL
    )
}

/// Returns `true` if `pid` is a DFU bootloader PID (`0xB021` or `0xB022`).
#[must_use]
pub const fn is_bootloader_pid(pid: u16) -> bool {
    matches!(pid, PID_R6_MOUSE_BL | PID_R6_DONGLE_BL)
}

/// Normalizes a 64-byte or 65-byte HID Feature Report read into a 65-byte buffer
/// whose leading byte `out[0]` is `REPORT_ID` (`0x00`) and whose status byte is
/// always aligned at `out[1]`.
///
/// Drivers or WebHID bridges that omit Report ID `0` deliver either 64 bytes
/// or a 65-byte buffer with `0xA1`/`0x02` at `raw[0]`; in both cases the data
/// is shifted right by 1 byte and `out[0]` is set to `0x00`.
#[must_use]
pub fn normalize_feature_report(raw: &[u8]) -> [u8; REPORT_LEN] {
    let mut out = [0u8; REPORT_LEN];
    if raw.len() == REPORT_LEN - 1 {
        out[0] = REPORT_ID;
        out[1..].copy_from_slice(raw);
        return out;
    }

    let copy_len = raw.len().min(REPORT_LEN);
    out[..copy_len].copy_from_slice(&raw[..copy_len]);
    if out[0] == STATUS_OK || out[0] == STATUS_ALT_OK {
        out.copy_within(0..REPORT_LEN - 1, 1);
        out[0] = REPORT_ID;
    }
    out
}

/// Transport abstraction for sending and receiving 65-byte HID Feature Reports.
pub trait HidTransport {
    /// Sends a 65-byte HID Feature Report (Report ID `0x00` at index 0).
    fn send_feature_report(&mut self, data: &[u8; REPORT_LEN]) -> Result<(), ProtocolError>;

    /// Reads a 65-byte HID Feature Report, normalized so `buf[1]` is the status byte.
    fn get_feature_report(&mut self) -> Result<[u8; REPORT_LEN], ProtocolError>;
}

impl HidTransport for Box<dyn HidTransport> {
    fn send_feature_report(&mut self, data: &[u8; REPORT_LEN]) -> Result<(), ProtocolError> {
        (**self).send_feature_report(data)
    }

    fn get_feature_report(&mut self) -> Result<[u8; REPORT_LEN], ProtocolError> {
        (**self).get_feature_report()
    }
}

fn collect_r6_summaries(api: &HidApi) -> Vec<HidDeviceSummary> {
    let mut candidates: Vec<(bool, HidDeviceSummary)> = api
        .device_list()
        .filter(|info| {
            if info.vendor_id() != VID_ATTACK_SHARK || !is_known_r6_pid(info.product_id()) {
                return false;
            }
            if is_bootloader_pid(info.product_id()) {
                return true;
            }
            let path_lower = info.path().to_string_lossy().to_ascii_lowercase();
            path_lower.contains("mi_02") || info.interface_number() == 2
        })
        .map(|info| {
            let is_vendor_page = info.usage_page() >= 0xFF00;
            let summary = HidDeviceSummary {
                vid: info.vendor_id(),
                pid: info.product_id(),
                path: info.path().to_string_lossy().into_owned(),
                interface_number: info.interface_number(),
                product_string: info.product_string().map(str::to_owned),
                is_bootloader: is_bootloader_pid(info.product_id()),
            };
            (is_vendor_page, summary)
        })
        .collect();

    // Prefer vendor-defined HID collections (e.g. 0xFF00) before standard mouse/keyboard TLCs.
    candidates.sort_by_key(|(is_vendor, _)| std::cmp::Reverse(*is_vendor));
    candidates.into_iter().map(|(_, s)| s).collect()
}

/// Real USB HID transport backed by `hidapi::HidDevice`.
pub struct RealHidTransport {
    device: HidDevice,
    summary: HidDeviceSummary,
}

impl RealHidTransport {
    /// Enumerates all AttackShark R6 HID interfaces matching the protocol rules.
    ///
    /// Normal PIDs (`0x0021`, `0x0022`) are filtered to `MI_02` (path contains
    /// `"mi_02"` case-insensitively or `interface_number == 2`). Bootloader PIDs
    /// (`0xB021`, `0xB022`) include matching interfaces sorted with vendor usage
    /// pages (`>= 0xFF00`) first so 65-byte feature-report collections are
    /// prioritized.
    pub fn enumerate_devices() -> Result<Vec<HidDeviceSummary>, ProtocolError> {
        let api = HidApi::new()?;
        Ok(collect_r6_summaries(&api))
    }

    /// Refreshes an existing `HidApi` context and enumerates all matching
    /// AttackShark R6 HID interfaces.
    pub fn enumerate_devices_with_api(
        api: &mut HidApi,
    ) -> Result<Vec<HidDeviceSummary>, ProtocolError> {
        api.reset_devices()?;
        api.add_devices(VID_ATTACK_SHARK, 0)?;
        Ok(collect_r6_summaries(api))
    }

    /// Refreshes `api` and builds a `UsbTopologySnapshot` of attached normal-mode
    /// AttackShark R6 devices (`0x0021` / `0x0022`).
    pub fn scan_usb_topology(api: &mut HidApi) -> Result<UsbTopologySnapshot, ProtocolError> {
        let summaries = Self::enumerate_devices_with_api(api)?;
        Ok(UsbTopologySnapshot::from_summaries(&summaries))
    }

    /// Opens a specific HID interface identified by `summary`.
    pub fn open_summary(summary: &HidDeviceSummary) -> Result<Self, ProtocolError> {
        let api = HidApi::new()?;
        let c_path = CString::new(summary.path.as_str())
            .map_err(|_| ProtocolError::InvalidPath(summary.path.clone()))?;
        let device = api.open_path(c_path.as_c_str())?;
        Ok(Self {
            device,
            summary: summary.clone(),
        })
    }

    /// Finds and opens the first matching AttackShark R6 interface for `pid`.
    ///
    /// For normal PIDs (`0x0021`, `0x0022`), picks the `MI_02` interface
    /// (preferring a 65-byte Feature Report collection when multiple TLCs exist).
    /// For bootloader PIDs (`0xB021`, `0xB022`), selects the first interface
    /// advertising a 65-byte Feature Report (falling back to the first matching
    /// vendor collection if the descriptor cannot be read).
    pub fn open_pid(pid: u16) -> Result<Self, ProtocolError> {
        let candidates: Vec<HidDeviceSummary> = Self::enumerate_devices()?
            .into_iter()
            .filter(|s| s.pid == pid)
            .collect();

        if candidates.is_empty() {
            return Err(ProtocolError::DeviceNotFound);
        }

        let mut fallback: Option<Self> = None;
        for summary in &candidates {
            if let Ok(transport) = Self::open_summary(summary) {
                let mut desc = [0u8; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
                if let Ok(len) = transport.device.get_report_descriptor(&mut desc) {
                    if descriptor_has_feature_report_len(&desc[..len], REPORT_LEN - 1) {
                        return Ok(transport);
                    }
                }
                if fallback.is_none() {
                    fallback = Some(transport);
                }
            }
        }

        fallback.ok_or(ProtocolError::DeviceNotFound)
    }

    /// Returns the summary metadata of the opened HID interface.
    #[must_use]
    pub fn summary(&self) -> &HidDeviceSummary {
        &self.summary
    }
}

impl HidTransport for RealHidTransport {
    fn send_feature_report(&mut self, data: &[u8; REPORT_LEN]) -> Result<(), ProtocolError> {
        self.device.send_feature_report(data)?;
        Ok(())
    }

    fn get_feature_report(&mut self) -> Result<[u8; REPORT_LEN], ProtocolError> {
        let mut buf = [0u8; REPORT_LEN];
        buf[0] = REPORT_ID;
        let read_len = self.device.get_feature_report(&mut buf)?;
        Ok(normalize_feature_report(&buf[..read_len]))
    }
}

/// Checks a raw HID Report Descriptor for a Feature Report of `expected_payload_bytes`
/// (typically 64 data bytes, making a 65-byte report with Report ID `0x00`).
pub(crate) fn descriptor_has_feature_report_len(
    desc: &[u8],
    expected_payload_bytes: usize,
) -> bool {
    let mut i = 0usize;
    let mut report_size: u32 = 0;
    let mut report_count: u32 = 0;
    let mut feature_bits: u32 = 0;

    while i < desc.len() {
        let prefix = desc[i];
        i += 1;

        // Long item (0xFE): 1 byte data size, 1 byte tag, N data bytes.
        if prefix == 0xFE {
            if i + 2 > desc.len() {
                break;
            }
            let len = desc[i] as usize;
            i = i.saturating_add(2 + len);
            continue;
        }

        let size_code = prefix & 0x03;
        let data_len = match size_code {
            3 => 4,
            n => n as usize,
        };
        if i + data_len > desc.len() {
            break;
        }
        let mut val: u32 = 0;
        for (shift_idx, &b) in desc[i..i + data_len].iter().enumerate() {
            val |= u32::from(b) << (shift_idx * 8);
        }
        i += data_len;

        let item_type = (prefix >> 2) & 0x03;
        let tag = (prefix >> 4) & 0x0F;

        match (item_type, tag) {
            // Global: Report Size (0x75), Report Count (0x95), Report ID (0x85)
            (1, 0x7) => report_size = val,
            (1, 0x9) => report_count = val,
            (1, 0x8) => {
                // Report ID changes logical report boundary; reset accumulated feature bits.
                if (feature_bits as usize).div_ceil(8) == expected_payload_bytes {
                    return true;
                }
                feature_bits = 0;
            }
            // Main: Feature (0xB1 -> type=0, tag=0xB)
            (0, 0xB) => {
                feature_bits =
                    feature_bits.saturating_add(report_size.saturating_mul(report_count));
                if (feature_bits as usize).div_ceil(8) == expected_payload_bytes {
                    return true;
                }
            }
            _ => {}
        }
    }

    (feature_bits as usize).div_ceil(8) == expected_payload_bytes
}

/// Deterministic mock HID transport for unit tests, protocol simulation, and demo mode.
pub mod mock {
    use std::collections::VecDeque;

    use super::{normalize_feature_report, HidTransport, ProtocolError, REPORT_LEN, STATUS_OK};

    type RequestHandler =
        Box<dyn FnMut(&[u8; REPORT_LEN]) -> Vec<Result<Vec<u8>, ProtocolError>> + Send>;

    /// Mock `HidTransport` recording all sent reports and returning scripted or
    /// handler-generated responses.
    pub struct MockHidTransport {
        sent_reports: Vec<[u8; REPORT_LEN]>,
        queued_responses: VecDeque<Result<Vec<u8>, ProtocolError>>,
        handler: Option<RequestHandler>,
    }

    impl Default for MockHidTransport {
        fn default() -> Self {
            Self::new()
        }
    }

    impl MockHidTransport {
        /// Creates an empty `MockHidTransport` with no queued responses or handler.
        #[must_use]
        pub fn new() -> Self {
            Self {
                sent_reports: Vec::new(),
                queued_responses: VecDeque::new(),
                handler: None,
            }
        }

        /// Creates a `MockHidTransport` backed by a dynamic request handler closure.
        ///
        /// The closure receives each sent 65-byte request and returns one or more
        /// responses to enqueue for subsequent `get_feature_report` calls.
        #[must_use]
        pub fn with_handler<F>(handler: F) -> Self
        where
            F: FnMut(&[u8; REPORT_LEN]) -> Vec<Result<Vec<u8>, ProtocolError>> + Send + 'static,
        {
            Self {
                sent_reports: Vec::new(),
                queued_responses: VecDeque::new(),
                handler: Some(Box::new(handler)),
            }
        }

        /// Enqueues a normalized 65-byte response.
        pub fn push_response(&mut self, resp: [u8; REPORT_LEN]) {
            self.queued_responses.push_back(Ok(resp.to_vec()));
        }

        /// Enqueues an arbitrary byte slice (e.g. 64-byte response without Report ID)
        /// that will be passed through `normalize_feature_report` on read.
        pub fn push_raw_response(&mut self, raw: Vec<u8>) {
            self.queued_responses.push_back(Ok(raw));
        }

        /// Enqueues a transport error for the next `get_feature_report` call.
        pub fn push_error(&mut self, err: ProtocolError) {
            self.queued_responses.push_back(Err(err));
        }

        /// Builds a standard 65-byte ACK response (`buf[1] = 0xA1`) echoing the
        /// request header (`buf[3..7]`) and writing `payload` at `buf[7..]`.
        #[must_use]
        pub fn ok_response_for(req: &[u8; REPORT_LEN], payload: &[u8]) -> [u8; REPORT_LEN] {
            let mut resp = [0u8; REPORT_LEN];
            resp[1] = STATUS_OK;
            resp[3..7].copy_from_slice(&req[3..7]);
            let copy_len = payload.len().min(REPORT_LEN - 7);
            resp[7..7 + copy_len].copy_from_slice(&payload[..copy_len]);
            resp
        }

        /// Builds a 65-byte response with an arbitrary status byte at `buf[1]`.
        #[must_use]
        pub fn status_response(status: u8) -> [u8; REPORT_LEN] {
            let mut resp = [0u8; REPORT_LEN];
            resp[1] = status;
            resp
        }

        /// Returns all 65-byte reports sent through this transport in order.
        #[must_use]
        pub fn sent_reports(&self) -> &[[u8; REPORT_LEN]] {
            &self.sent_reports
        }

        /// Clears the recorded sent report history.
        pub fn clear_sent(&mut self) {
            self.sent_reports.clear();
        }
    }

    impl HidTransport for MockHidTransport {
        fn send_feature_report(&mut self, data: &[u8; REPORT_LEN]) -> Result<(), ProtocolError> {
            self.sent_reports.push(*data);
            if let Some(handler) = &mut self.handler {
                let produced = handler(data);
                self.queued_responses.extend(produced);
            }
            Ok(())
        }

        fn get_feature_report(&mut self) -> Result<[u8; REPORT_LEN], ProtocolError> {
            match self.queued_responses.pop_front() {
                Some(Ok(raw)) => Ok(normalize_feature_report(&raw)),
                Some(Err(err)) => Err(err),
                None => Err(ProtocolError::InvalidResponse {
                    context: "mock_get_feature_report",
                    detail: "no scripted mock responses remaining".to_owned(),
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_shifts_64_byte_report_without_report_id() {
        let mut raw = [0u8; 64];
        raw[0] = STATUS_OK;
        raw[6] = 1;
        raw[7] = 85;

        let normalized = normalize_feature_report(&raw);
        assert_eq!(normalized[0], REPORT_ID);
        assert_eq!(normalized[1], STATUS_OK);
        assert_eq!(normalized[7], 1);
        assert_eq!(normalized[8], 85);

        let mut busy_raw = [0u8; 64];
        busy_raw[0] = 0x05;
        let normalized_busy = normalize_feature_report(&busy_raw);
        assert_eq!(normalized_busy[0], REPORT_ID);
        assert_eq!(normalized_busy[1], 0x05);
    }

    #[test]
    fn normalize_shifts_65_byte_report_when_status_at_index_zero() {
        let mut raw = [0u8; REPORT_LEN];
        raw[0] = STATUS_OK;
        raw[6] = 0x42;

        let normalized = normalize_feature_report(&raw);
        assert_eq!(normalized[0], REPORT_ID);
        assert_eq!(normalized[1], STATUS_OK);
        assert_eq!(normalized[7], 0x42);

        let mut alt_raw = [0u8; REPORT_LEN];
        alt_raw[0] = STATUS_ALT_OK;
        alt_raw[2] = 0x99;
        let normalized_alt = normalize_feature_report(&alt_raw);
        assert_eq!(normalized_alt[0], REPORT_ID);
        assert_eq!(normalized_alt[1], STATUS_ALT_OK);
        assert_eq!(normalized_alt[3], 0x99);
    }

    #[test]
    fn normalize_preserves_properly_aligned_65_byte_report() {
        let mut raw = [0u8; REPORT_LEN];
        raw[0] = REPORT_ID;
        raw[1] = STATUS_OK;
        raw[7] = 0xAA;

        let normalized = normalize_feature_report(&raw);
        assert_eq!(normalized, raw);
    }

    #[test]
    fn descriptor_feature_report_detector_recognizes_64_byte_feature() {
        // Usage Page (Vendor 0xFF00), Usage (1), Collection (App),
        // Report Size (8), Report Count (64), Feature (Data,Var,Abs), End Collection
        let desc = [
            0x06, 0x00, 0xFF, // Usage Page (0xFF00)
            0x09, 0x01, // Usage (1)
            0xA1, 0x01, // Collection (Application)
            0x75, 0x08, // Report Size (8)
            0x95, 0x40, // Report Count (64)
            0xB1, 0x02, // Feature (Data, Var, Abs)
            0xC0, // End Collection
        ];
        assert!(descriptor_has_feature_report_len(&desc, 64));
        assert!(!descriptor_has_feature_report_len(&desc, 32));
    }

    #[test]
    fn usb_topology_snapshot_prefers_wired_over_dongle_and_tracks_paths() {
        let make_summary = |pid: u16, path: &str| HidDeviceSummary {
            vid: VID_ATTACK_SHARK,
            pid,
            path: path.to_owned(),
            interface_number: 2,
            product_string: None,
            is_bootloader: is_bootloader_pid(pid),
        };

        let bl_only = [
            make_summary(PID_R6_MOUSE_BL, r"\\?\hid#vid_373e&pid_b021"),
            make_summary(PID_R6_DONGLE_BL, r"\\?\hid#vid_373e&pid_b022"),
        ];
        let snap_none = UsbTopologySnapshot::from_summaries(&bl_only);
        assert!(snap_none.wired_paths.is_empty());
        assert!(snap_none.dongle_paths.is_empty());
        assert_eq!(
            snap_none.preferred_mode(),
            commands::ConnectionMode::Disconnected
        );
        assert!(!snap_none.contains_path(
            commands::ConnectionMode::Wired,
            r"\\?\hid#vid_373e&pid_b021"
        ));
        assert!(!snap_none.contains_path(
            commands::ConnectionMode::Wireless8K,
            r"\\?\hid#vid_373e&pid_b022"
        ));
        assert!(!snap_none.contains_path(
            commands::ConnectionMode::Disconnected,
            r"\\?\hid#vid_373e&pid_b021"
        ));
        assert!(
            !snap_none.contains_path(commands::ConnectionMode::Mock, r"\\?\hid#vid_373e&pid_b021")
        );

        let dongle_only = [
            make_summary(PID_R6_MOUSE_BL, r"\\?\hid#vid_373e&pid_b021"),
            make_summary(PID_R6_DONGLE_8K, r"\\?\hid#vid_373e&pid_0022&mi_02"),
        ];
        let snap_dongle = UsbTopologySnapshot::from_summaries(&dongle_only);
        assert!(snap_dongle.wired_paths.is_empty());
        assert_eq!(
            snap_dongle.dongle_paths,
            vec![r"\\?\hid#vid_373e&pid_0022&mi_02".to_owned()]
        );
        assert_eq!(
            snap_dongle.preferred_mode(),
            commands::ConnectionMode::Wireless8K
        );
        assert!(snap_dongle.contains_path(
            commands::ConnectionMode::Wireless8K,
            r"\\?\hid#vid_373e&pid_0022&mi_02"
        ));
        assert!(!snap_dongle.contains_path(
            commands::ConnectionMode::Wired,
            r"\\?\hid#vid_373e&pid_0022&mi_02"
        ));

        let both = [
            make_summary(PID_R6_DONGLE_8K, r"\\?\hid#vid_373e&pid_0022&mi_02"),
            make_summary(PID_R6_WIRED, r"\\?\hid#vid_373e&pid_0021&mi_02"),
            make_summary(PID_R6_DONGLE_BL, r"\\?\hid#vid_373e&pid_b022"),
        ];
        let snap_both = UsbTopologySnapshot::from_summaries(&both);
        assert_eq!(
            snap_both.wired_paths,
            vec![r"\\?\hid#vid_373e&pid_0021&mi_02".to_owned()]
        );
        assert_eq!(
            snap_both.dongle_paths,
            vec![r"\\?\hid#vid_373e&pid_0022&mi_02".to_owned()]
        );
        assert_eq!(snap_both.preferred_mode(), commands::ConnectionMode::Wired);
        assert!(snap_both.contains_path(
            commands::ConnectionMode::Wired,
            r"\\?\hid#vid_373e&pid_0021&mi_02"
        ));
        assert!(!snap_both.contains_path(
            commands::ConnectionMode::Wired,
            r"\\?\hid#vid_373e&pid_0022&mi_02"
        ));
        assert!(snap_both.contains_path(
            commands::ConnectionMode::Wireless8K,
            r"\\?\hid#vid_373e&pid_0022&mi_02"
        ));
        assert!(!snap_both.contains_path(
            commands::ConnectionMode::Disconnected,
            r"\\?\hid#vid_373e&pid_0021&mi_02"
        ));
        assert!(!snap_both.contains_path(
            commands::ConnectionMode::Mock,
            r"\\?\hid#vid_373e&pid_0021&mi_02"
        ));
    }
}
