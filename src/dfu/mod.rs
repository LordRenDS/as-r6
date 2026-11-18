//! Firmware OTA/DFU updater subsystem for the AttackShark R6 mouse and 8K receiver.
//!
//! Provides:
//! - [`hex_parser`]: Strict Intel HEX parsing (with zero-gap contiguity checks) and
//!   XOR-`0x55` 32-byte DFU write packet construction.
//! - [`manifest`]: Online `env-models.json` manifest resolution, filename version
//!   comparison, local file loading, and bundled offline firmware fallbacks.
//! - [`updater`]: Testable [`updater::HidOpener`]-backed DFU state machine for both
//!   single-MCU mouse (`0x0021` ↔ `0xB021`) and dual-MCU 8K receiver (`0x0022` ↔ `0xB022`).

pub mod hex_parser;
pub mod manifest;
pub mod updater;

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::protocol::ProtocolError;

/// Target hardware assembly for a firmware update session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DfuTarget {
    /// AttackShark R6 wired USB mouse (`0x0021` ↔ `0xB021`).
    Mouse,
    /// AttackShark R6 8K wireless receiver (`0x0022` ↔ `0xB022`, AT405 MCU0 + 820 RF MCU1).
    Receiver8K,
}

impl fmt::Display for DfuTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mouse => f.write_str("R6 Mouse"),
            Self::Receiver8K => f.write_str("R6 8K Receiver"),
        }
    }
}

/// Lifecycle phase of an active or completed DFU operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DfuPhase {
    /// No firmware update currently running.
    Idle,
    /// Downloading manifest or `.hex` firmware payload.
    Downloading,
    /// Sending bootloader entry command to normal application interface.
    EnteringBootloader,
    /// Polling USB bus for bootloader PID (`0xB021` / `0xB022`) to enumerate.
    WaitingBootloaderDevice,
    /// Polling bootloader firmware version (`'B'` marker) until ready.
    CheckingBootloader,
    /// Erasing target MCU application flash region.
    Erasing,
    /// Streaming 32-byte XOR-`0x55` firmware write packets.
    Programming,
    /// Reading back flashed chunks and verifying byte-for-byte equality.
    Verifying,
    /// Sending exit-bootloader reboot command (`0x04`).
    Rebooting,
    /// Polling USB bus for normal application PID (`0x0021` / `0x0022`) and version.
    WaitingAppDevice,
    /// Firmware update verified and device returned cleanly to application mode.
    Completed,
    /// Firmware update aborted due to an error.
    Failed,
}

impl fmt::Display for DfuPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Idle => "Idle",
            Self::Downloading => "Downloading",
            Self::EnteringBootloader => "Entering Bootloader",
            Self::WaitingBootloaderDevice => "Waiting for Bootloader Device",
            Self::CheckingBootloader => "Checking Bootloader",
            Self::Erasing => "Erasing Flash",
            Self::Programming => "Programming",
            Self::Verifying => "Verifying",
            Self::Rebooting => "Rebooting",
            Self::WaitingAppDevice => "Waiting for Application Device",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
        };
        f.write_str(label)
    }
}

/// Progress update emitted during firmware update orchestration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DfuProgress {
    /// Human-readable label of the target or MCU currently updating.
    pub mcu_label: String,
    /// Current DFU phase.
    pub phase: DfuPhase,
    /// Completion percentage within the current phase (`0.0..=100.0`).
    pub percent: f32,
    /// Detailed status message suitable for UI status lines or logs.
    pub detail: String,
}

/// Errors returned by Intel HEX parsing, firmware manifest/download, and DFU flashing.
#[derive(Debug, Error)]
pub enum DfuError {
    /// Underlying USB HID protocol error.
    #[error("HID protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    /// HTTP request or firmware download failure.
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),

    /// Failed to parse `env-models.json` firmware manifest.
    #[error("manifest JSON error: {0}")]
    ManifestJson(#[from] serde_json::Error),

    /// Local filesystem read/write failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Manifest did not contain the expected model entry or required firmware fields.
    #[error("firmware manifest error: {0}")]
    ManifestMissing(String),

    /// Provided [`manifest::FirmwareSource`] does not match the requested [`DfuTarget`].
    #[error("invalid firmware source: {0}")]
    InvalidFirmwareSource(String),

    /// Syntax, length, or structural error in an Intel HEX record.
    #[error("invalid Intel HEX record at line {line}: {reason}")]
    InvalidHexRecord {
        /// 1-based line number in the Intel HEX input.
        line: usize,
        /// Description of the format violation.
        reason: String,
    },

    /// Intel HEX record two's-complement checksum validation failed.
    #[error(
        "Intel HEX checksum mismatch at line {line}: expected 0x{expected:02X}, got 0x{actual:02X}"
    )]
    HexChecksumMismatch {
        /// 1-based line number in the Intel HEX input.
        line: usize,
        /// Expected two's-complement checksum byte.
        expected: u8,
        /// Actual checksum byte parsed from the line.
        actual: u8,
    },

    /// Unrecognized Intel HEX record type encountered.
    #[error("unsupported Intel HEX record type 0x{record_type:02X} at line {line}")]
    UnsupportedHexRecordType {
        /// 1-based line number in the Intel HEX input.
        line: usize,
        /// Unsupported record type byte.
        record_type: u8,
    },

    /// Discontinuous gap detected between consecutive Intel HEX data records.
    #[error(
        "non-contiguous Intel HEX address at line {line}: expected 0x{expected_addr:08X}, got 0x{actual_addr:08X}"
    )]
    NonContiguousHexAddress {
        /// 1-based line number in the Intel HEX input.
        line: usize,
        /// Expected next contiguous byte address.
        expected_addr: u32,
        /// Actual address encountered in the record.
        actual_addr: u32,
    },

    /// Intel HEX file contained no payload data records.
    #[error("Intel HEX image contains no data records")]
    EmptyHexImage,

    /// Timed out waiting for the bootloader USB PID to appear after `enter_bl`.
    #[error("timed out waiting for bootloader PID 0x{target_pid:04X} after {attempts} attempts")]
    BootloaderEntryTimeout {
        /// Expected USB bootloader Product ID (`0xB021` or `0xB022`).
        target_pid: u16,
        /// Number of open attempts made.
        attempts: usize,
    },

    /// Timed out waiting for bootloader firmware version response containing `'b'`/`'B'`.
    #[error("timed out waiting for bootloader version on MCU {dev_id} after {attempts} attempts")]
    BootloaderVersionTimeout {
        /// Target MCU identifier (`0` or `1`).
        dev_id: u8,
        /// Number of version poll attempts made.
        attempts: usize,
    },

    /// Bootloader chunk program or verify operation failed after maximum retries.
    #[error(
        "DFU {op} timed out on MCU {dev_id} at address 0x{addr:08X} after {attempts} attempts"
    )]
    FlashChunkTimeout {
        /// DFU phase (`"program"` or `"verify"`).
        op: &'static str,
        /// Target MCU identifier (`0` or `1`).
        dev_id: u8,
        /// Target flash address of the chunk.
        addr: u32,
        /// Number of attempts executed.
        attempts: usize,
    },

    /// Timed out waiting for normal application USB PID after exiting bootloader.
    #[error(
        "timed out waiting for application PID 0x{expected_pid:04X} after {attempts} attempts"
    )]
    AppDeviceReconnectTimeout {
        /// Expected normal application USB Product ID (`0x0021` or `0x0022`).
        expected_pid: u16,
        /// Number of open attempts made.
        attempts: usize,
    },

    /// Application MCU returned `0.0.0.0` (or failed version check) after DFU reboot.
    #[error("application firmware version unavailable on MCU {dev_id} after DFU reboot")]
    AppFirmwareVersionUnavailable {
        /// Target MCU identifier (`0` or `1`).
        dev_id: u8,
    },

    /// Flash verification byte read back did not match expected plaintext firmware image.
    #[error(
        "flash verification mismatch at offset {offset} (address 0x{address:08X}): expected 0x{expected:02X}, got 0x{actual:02X}"
    )]
    VerificationMismatch {
        /// Byte index within `ParsedFirmwareImage::raw_data`.
        offset: usize,
        /// Absolute flash address (`start_addr + offset`).
        address: u32,
        /// Expected plaintext firmware byte.
        expected: u8,
        /// Actual decoded byte read back from device flash.
        actual: u8,
    },
}
