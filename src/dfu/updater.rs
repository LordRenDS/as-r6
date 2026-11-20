//! AttackShark R6 DFU state machine, low-level bootloader packets, and orchestration.
//!
//! Supports deterministic offline testing via [`HidOpener`] and executes the
//! full bootloader cycle:
//! - Mouse (`0x0021` -> `0xB021` -> flash `dev_id = 0` -> `0x0021`)
//! - Dual-MCU 8K Receiver (`0x0022` -> `0xB022` -> flash AT405 `dev_id = 0` -> `0x0022`
//!   -> enter RF BL `dev_id = 1` -> flash 820 RF `dev_id = 1` -> `0x0022`)

use std::time::Duration;

use crate::protocol::commands::{self, build_packet, FirmwareVersion};
use crate::protocol::device::exchange_hid_with_retry;
use crate::protocol::{
    HidTransport, ProtocolError, RealHidTransport, CAT_BOOTLOADER, PID_R6_DONGLE_8K,
    PID_R6_DONGLE_BL, PID_R6_MOUSE_BL, PID_R6_WIRED, REPORT_LEN, STATUS_ALT_OK, STATUS_OK,
    TARGET_DONGLE_MCU0, TARGET_DONGLE_RF_MCU1, TARGET_MOUSE,
};

use super::hex_parser::{ParsedFirmwareImage, DFU_CHUNK_SIZE, DFU_XOR_KEY};
use super::{DfuError, DfuPhase, DfuProgress};

/// Bootloader 4 KiB internal write cache window before extra flush wait.
const DFU_CACHE_WINDOW_BYTES: usize = 4096;

/// Maximum per-chunk retries while polling `resp[5] == 0xB0` during program/verify.
const MAX_DFU_CHUNK_POLLS: usize = 500;

/// Abstraction over USB PID discovery/opening and sleeping for testable DFU orchestration.
pub trait HidOpener {
    /// Opens the primary AttackShark R6 HID interface matching `pid`.
    fn open_pid(&mut self, pid: u16) -> Result<Box<dyn HidTransport>, ProtocolError>;

    /// Sleeps for `ms` milliseconds (`0` should return immediately).
    fn sleep(&self, ms: u64);
}

/// Production [`HidOpener`] backed by [`RealHidTransport::open_pid`] and [`std::thread::sleep`].
#[derive(Debug, Default, Clone, Copy)]
pub struct RealHidOpener;

impl HidOpener for RealHidOpener {
    fn open_pid(&mut self, pid: u16) -> Result<Box<dyn HidTransport>, ProtocolError> {
        Ok(Box::new(RealHidTransport::open_pid(pid)?))
    }

    fn sleep(&self, ms: u64) {
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }
}

/// Timing and retry budget parameters for DFU bootloader flashing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DfuTiming {
    /// Delay in milliseconds between standard 32-byte write chunks.
    pub program_delay_ms: u64,
    /// Delay in milliseconds every 4 KiB flash cache flush boundary.
    pub program_delay_4k_ms: u64,
    /// Delay in milliseconds between 32-byte flash verification reads.
    pub verify_delay_ms: u64,
    /// Delay in milliseconds between USB re-enumeration / bootloader version polls.
    pub bootloader_poll_ms: u64,
    /// Maximum polling attempts waiting for bootloader PID, version `'B'`, or app reconnect.
    pub max_poll_attempts: usize,
    /// Delay in milliseconds for general DFU control exchanges (`get_bl_ver`, `erase` retries).
    pub common_delay_ms: u64,
    /// Initial wait in milliseconds after sending flash erase (`0x01`).
    pub erase_delay_ms: u64,
}

impl DfuTiming {
    /// Timing profile for Mouse (`dev_id = 0`) and 8K Dongle AT405 MCU0 (`dev_id = 0`).
    #[must_use]
    pub const fn mcu0_fast() -> Self {
        Self {
            program_delay_ms: 1,
            program_delay_4k_ms: 1,
            verify_delay_ms: 1,
            bootloader_poll_ms: 500,
            max_poll_attempts: 50,
            common_delay_ms: 20,
            erase_delay_ms: 100,
        }
    }

    /// Timing profile for 8K Dongle 820 RF MCU1 (`dev_id = 1`, proxied over radio/bridge).
    #[must_use]
    pub const fn mcu1_rf() -> Self {
        Self {
            program_delay_ms: 4,
            program_delay_4k_ms: 5,
            verify_delay_ms: 5,
            bootloader_poll_ms: 500,
            max_poll_attempts: 50,
            common_delay_ms: 20,
            erase_delay_ms: 100,
        }
    }

    /// Zero-sleep timing profile for fast deterministic unit tests.
    #[must_use]
    pub const fn instant() -> Self {
        Self {
            program_delay_ms: 0,
            program_delay_4k_ms: 0,
            verify_delay_ms: 0,
            bootloader_poll_ms: 0,
            max_poll_attempts: 50,
            common_delay_ms: 0,
            erase_delay_ms: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Low-level DFU packet builders and parsers
// ---------------------------------------------------------------------------

/// Builds an `enterBL(dev_id)` packet (`buf[3]=dev_id, buf[4]=1, buf[7]=0xB0`).
#[must_use]
pub fn build_enter_bl(dev_id: u8) -> [u8; REPORT_LEN] {
    build_packet(dev_id, 1, 0x00, 0x00, &[CAT_BOOTLOADER])
}

/// Builds a `getBLFWVer(dev_id)` packet (`buf[3]=dev_id, buf[4]=6, buf[5]=0xB0, buf[6]=0x80`).
#[must_use]
pub fn build_get_bl_ver(dev_id: u8) -> [u8; REPORT_LEN] {
    build_packet(dev_id, 6, CAT_BOOTLOADER, 0x80, &[])
}

/// Parses a bootloader version string from `resp[9..13]` formatted as hex `"{:x}.{:02x}.{:02x}.{:02x}"`.
#[must_use]
pub fn parse_bl_ver(resp: &[u8; REPORT_LEN]) -> String {
    format!(
        "{:x}.{:02x}.{:02x}.{:02x}",
        resp[9], resp[10], resp[11], resp[12]
    )
}

/// Returns `true` when `bl_ver` indicates active bootloader mode (contains `'b'` or `'B'`).
#[must_use]
pub fn is_bootloader_version(bl_ver: &str) -> bool {
    bl_ver.contains(['b', 'B'])
}

/// Builds a flash `erase(dev_id)` packet (`buf[3]=dev_id, buf[4]=8, buf[5]=0xB0, buf[6]=0x01`).
#[must_use]
pub fn build_erase(dev_id: u8) -> [u8; REPORT_LEN] {
    build_packet(dev_id, 8, CAT_BOOTLOADER, 0x01, &[])
}

/// Builds a flash readback `verify` chunk packet (`buf[3]=dev_id, buf[4]=32, buf[5]=0xB0, buf[6]=0x83, buf[7]=32, buf[8..12]=addr_be`).
#[must_use]
pub fn build_verify_chunk(dev_id: u8, addr_be: [u8; 4]) -> [u8; REPORT_LEN] {
    build_packet(
        dev_id,
        DFU_CHUNK_SIZE as u8,
        CAT_BOOTLOADER,
        0x83,
        &[
            DFU_CHUNK_SIZE as u8,
            addr_be[0],
            addr_be[1],
            addr_be[2],
            addr_be[3],
        ],
    )
}

/// Builds an `exitBL(dev_id)` reboot packet (`buf[3]=dev_id, buf[4]=1, buf[5]=0xB0, buf[6]=0x04, buf[7]=0xB0`).
#[must_use]
pub fn build_exit_bl(dev_id: u8) -> [u8; REPORT_LEN] {
    build_packet(dev_id, 1, CAT_BOOTLOADER, 0x04, &[CAT_BOOTLOADER])
}

/// Sends a DFU command using the shared HID retry engine accepting both `STATUS_OK` (`0xA1`)
/// and `STATUS_ALT_OK` (`0x02`).
pub fn dfu_exchange(
    transport: &mut dyn HidTransport,
    req: &[u8; REPORT_LEN],
    initial_delay_ms: u64,
    retry_delay_ms: u64,
    sleep_fn: &dyn Fn(u64),
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    exchange_hid_with_retry(
        transport,
        req,
        initial_delay_ms,
        retry_delay_ms,
        true,
        sleep_fn,
    )
}

/// Queries the bootloader firmware version string for `dev_id`.
pub fn get_bl_fw_ver(
    transport: &mut dyn HidTransport,
    dev_id: u8,
    delay_ms: u64,
    sleep_fn: &dyn Fn(u64),
) -> Result<String, DfuError> {
    let resp = dfu_exchange(
        transport,
        &build_get_bl_ver(dev_id),
        delay_ms,
        delay_ms,
        sleep_fn,
    )?;
    Ok(parse_bl_ver(&resp))
}

/// Erases the target MCU's application flash region via `CAT_BOOTLOADER` (`0xB0`) opcode `0x01`.
pub fn erase_flash(
    transport: &mut dyn HidTransport,
    dev_id: u8,
    timing: &DfuTiming,
    sleep_fn: &dyn Fn(u64),
) -> Result<(), DfuError> {
    dfu_exchange(
        transport,
        &build_erase(dev_id),
        timing.erase_delay_ms,
        timing.common_delay_ms,
        sleep_fn,
    )?;
    Ok(())
}

/// Streams erase -> 32-byte XOR-`0x55` programming -> byte-for-byte readback verification ->
/// `exitBL(dev_id)` for a single MCU.
pub fn flash_mcu<F>(
    transport: &mut dyn HidTransport,
    dev_id: u8,
    image: &ParsedFirmwareImage,
    timing: &DfuTiming,
    mcu_label: &str,
    progress_cb: &mut F,
    sleep_fn: &dyn Fn(u64),
) -> Result<(), DfuError>
where
    F: FnMut(DfuProgress),
{
    let write_packets = image.build_write_packets(dev_id);
    if write_packets.is_empty() {
        return Err(DfuError::EmptyHexImage);
    }

    emit_progress(
        progress_cb,
        mcu_label,
        DfuPhase::Erasing,
        0.0,
        format!("Erasing flash on MCU {dev_id}"),
    );
    erase_flash(transport, dev_id, timing, sleep_fn)?;

    let total_chunks = write_packets.len();
    let mut cache_remaining = DFU_CACHE_WINDOW_BYTES;

    for (chunk_idx, pkt) in write_packets.iter().enumerate() {
        let step_delay = if cache_remaining > DFU_CHUNK_SIZE {
            cache_remaining -= DFU_CHUNK_SIZE;
            timing.program_delay_ms
        } else {
            cache_remaining = DFU_CACHE_WINDOW_BYTES;
            timing.program_delay_4k_ms
        };

        let addr = u32::from_be_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]);
        send_dfu_chunk_with_poll(
            transport, pkt, step_delay, dev_id, addr, "program", sleep_fn,
        )?;

        let pct = ((chunk_idx + 1) as f32 / total_chunks as f32) * 100.0;
        emit_progress(
            progress_cb,
            mcu_label,
            DfuPhase::Programming,
            pct,
            format!("Programming chunk {}/{total_chunks}", chunk_idx + 1),
        );
    }

    for (chunk_idx, write_pkt) in write_packets.iter().enumerate() {
        let addr_be = [write_pkt[8], write_pkt[9], write_pkt[10], write_pkt[11]];
        let addr = u32::from_be_bytes(addr_be);
        let chunk_len = usize::from(write_pkt[7]);
        let verify_pkt = build_verify_chunk(dev_id, addr_be);

        let resp = send_dfu_chunk_with_poll(
            transport,
            &verify_pkt,
            timing.verify_delay_ms,
            dev_id,
            addr,
            "verify",
            sleep_fn,
        )?;

        let base_offset = chunk_idx * DFU_CHUNK_SIZE;
        for byte_idx in 0..chunk_len {
            let actual = resp[12 + byte_idx] ^ DFU_XOR_KEY;
            let expected = image.raw_data[base_offset + byte_idx];
            if actual != expected {
                return Err(DfuError::VerificationMismatch {
                    offset: base_offset + byte_idx,
                    address: image
                        .start_addr
                        .wrapping_add((base_offset + byte_idx) as u32),
                    expected,
                    actual,
                });
            }
        }

        let pct = ((chunk_idx + 1) as f32 / total_chunks as f32) * 100.0;
        emit_progress(
            progress_cb,
            mcu_label,
            DfuPhase::Verifying,
            pct,
            format!("Verified chunk {}/{total_chunks}", chunk_idx + 1),
        );
    }

    emit_progress(
        progress_cb,
        mcu_label,
        DfuPhase::Rebooting,
        100.0,
        format!("Exiting bootloader on MCU {dev_id}"),
    );
    send_reboot_feature_report(transport, &build_exit_bl(dev_id))?;

    Ok(())
}

// ---------------------------------------------------------------------------
// High-level Mouse & 8K Receiver DFU Orchestrators
// ---------------------------------------------------------------------------

/// Runs the complete DFU update sequence for the wired AttackShark R6 Mouse (`0x0021` ↔ `0xB021`).
///
/// Steps:
/// 1. Open `0x0021`, send `enterBL(0)`.
/// 2. Poll `0xB021` until the bootloader HID interface enumerates.
/// 3. Poll `getBLFWVer(0)` until version string contains `'b'`/`'B'`.
/// 4. Erase, stream 32-byte XOR-`0x55` writes, verify readback, and send `exitBL(0)`.
/// 5. Poll `0x0021` and verify a non-`0.0.0.0` application firmware version.
pub fn update_mouse<O, F>(
    opener: &mut O,
    image: &ParsedFirmwareImage,
    timing: DfuTiming,
    mut progress_cb: F,
) -> Result<FirmwareVersion, DfuError>
where
    O: HidOpener,
    F: FnMut(DfuProgress),
{
    const LABEL: &str = "Mouse";

    let result = (|| -> Result<FirmwareVersion, DfuError> {
        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::EnteringBootloader,
            0.0,
            "Opening wired mouse (0x0021) and sending enter_bl(0)".to_owned(),
        );
        {
            let mut app_transport = opener.open_pid(PID_R6_WIRED)?;
            send_reboot_feature_report(&mut *app_transport, &build_enter_bl(0))?;
        }
        opener.sleep(timing.bootloader_poll_ms);

        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::WaitingBootloaderDevice,
            0.0,
            "Waiting for mouse bootloader (0xB021)".to_owned(),
        );
        let mut bl_transport = poll_open_bootloader_pid(opener, &[PID_R6_MOUSE_BL], &timing)?;

        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::CheckingBootloader,
            0.0,
            "Checking mouse bootloader firmware version".to_owned(),
        );
        let bl_ver = poll_bootloader_ready(&mut *bl_transport, 0, &timing, &|ms| opener.sleep(ms))?;
        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::CheckingBootloader,
            100.0,
            format!("Mouse bootloader ready ({bl_ver})"),
        );

        flash_mcu(
            &mut *bl_transport,
            0,
            image,
            &timing,
            LABEL,
            &mut progress_cb,
            &|ms| opener.sleep(ms),
        )?;
        drop(bl_transport);

        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::WaitingAppDevice,
            0.0,
            "Waiting for mouse application device (0x0021)".to_owned(),
        );
        let mut app_transport = poll_open_app_pid(opener, PID_R6_WIRED, &timing)?;
        let fw_ver = poll_app_firmware_version(
            &mut *app_transport,
            0,
            Some(TARGET_MOUSE),
            &timing,
            &|ms| opener.sleep(ms),
        )?;

        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::Completed,
            100.0,
            format!("Mouse firmware updated to {}", fw_ver.format_padded()),
        );
        Ok(fw_ver)
    })();

    if let Err(ref err) = result {
        emit_progress(
            &mut progress_cb,
            LABEL,
            DfuPhase::Failed,
            0.0,
            err.to_string(),
        );
    }
    result
}

/// Runs the complete dual-MCU DFU update sequence for the 8K Receiver (`0x0022` ↔ `0xB022`).
///
/// Steps:
/// 1. Open `0x0022`, send `enterBL(0)`.
/// 2. Poll `0xB022` and verify `getBLFWVer(0)` contains `'b'`/`'B'`.
/// 3. Erase, program, verify, and `exitBL(0)` for AT405 MCU0 using `mcu0_timing`.
/// 4. Poll `0x0022` and confirm non-`0.0.0.0` application firmware version for MCU0 (`dev_id = 0`).
/// 5. Send `enterBL(1)` on `0x0022`, reopen `0x0022` (with `0xB022` fallback), verify
///    `getBLFWVer(1)` contains `'b'`/`'B'`, flash 820 RF MCU1 using `mcu1_timing`, and `exitBL(1)`.
/// 6. Reopen `0x0022` and confirm non-`0.0.0.0` application firmware version for MCU1 (`dev_id = 1`).
pub fn update_receiver_8k<O, F>(
    opener: &mut O,
    mcu0_at405_image: &ParsedFirmwareImage,
    mcu1_820_image: &ParsedFirmwareImage,
    mcu0_timing: DfuTiming,
    mcu1_timing: DfuTiming,
    mut progress_cb: F,
) -> Result<(FirmwareVersion, FirmwareVersion), DfuError>
where
    O: HidOpener,
    F: FnMut(DfuProgress),
{
    const LABEL_MCU0: &str = "8K Receiver MCU0 (AT405)";
    const LABEL_MCU1: &str = "8K Receiver MCU1 (820 RF)";

    let mut active_label = LABEL_MCU0;
    let result = (|| -> Result<(FirmwareVersion, FirmwareVersion), DfuError> {
        // --- Phase A: AT405 MCU0 ---
        emit_progress(
            &mut progress_cb,
            LABEL_MCU0,
            DfuPhase::EnteringBootloader,
            0.0,
            "Opening 8K receiver (0x0022) and sending enter_bl(0)".to_owned(),
        );
        {
            let mut app_transport = opener.open_pid(PID_R6_DONGLE_8K)?;
            send_reboot_feature_report(&mut *app_transport, &build_enter_bl(TARGET_DONGLE_MCU0))?;
        }
        opener.sleep(mcu0_timing.bootloader_poll_ms);

        emit_progress(
            &mut progress_cb,
            LABEL_MCU0,
            DfuPhase::WaitingBootloaderDevice,
            0.0,
            "Waiting for 8K receiver bootloader (0xB022)".to_owned(),
        );
        let mut bl0_transport =
            poll_open_bootloader_pid(opener, &[PID_R6_DONGLE_BL], &mcu0_timing)?;

        emit_progress(
            &mut progress_cb,
            LABEL_MCU0,
            DfuPhase::CheckingBootloader,
            0.0,
            "Checking AT405 bootloader firmware version".to_owned(),
        );
        let bl0_ver = poll_bootloader_ready(
            &mut *bl0_transport,
            TARGET_DONGLE_MCU0,
            &mcu0_timing,
            &|ms| opener.sleep(ms),
        )?;
        emit_progress(
            &mut progress_cb,
            LABEL_MCU0,
            DfuPhase::CheckingBootloader,
            100.0,
            format!("AT405 bootloader ready ({bl0_ver})"),
        );

        flash_mcu(
            &mut *bl0_transport,
            TARGET_DONGLE_MCU0,
            mcu0_at405_image,
            &mcu0_timing,
            LABEL_MCU0,
            &mut progress_cb,
            &|ms| opener.sleep(ms),
        )?;
        drop(bl0_transport);

        emit_progress(
            &mut progress_cb,
            LABEL_MCU0,
            DfuPhase::WaitingAppDevice,
            0.0,
            "Waiting for 8K receiver application device (0x0022)".to_owned(),
        );
        let mut app0_transport = poll_open_app_pid(opener, PID_R6_DONGLE_8K, &mcu0_timing)?;
        let mcu0_ver = poll_app_firmware_version(
            &mut *app0_transport,
            TARGET_DONGLE_MCU0,
            None,
            &mcu0_timing,
            &|ms| opener.sleep(ms),
        )?;

        // --- Phase B: 820 RF MCU1 ---
        active_label = LABEL_MCU1;
        emit_progress(
            &mut progress_cb,
            LABEL_MCU1,
            DfuPhase::EnteringBootloader,
            0.0,
            "Sending enter_bl(1) for 820 RF MCU1".to_owned(),
        );
        send_reboot_feature_report(&mut *app0_transport, &build_enter_bl(TARGET_DONGLE_RF_MCU1))?;
        drop(app0_transport);
        opener.sleep(mcu1_timing.bootloader_poll_ms);

        emit_progress(
            &mut progress_cb,
            LABEL_MCU1,
            DfuPhase::WaitingBootloaderDevice,
            0.0,
            "Reopening 8K receiver for MCU1 bootloader".to_owned(),
        );
        let mut bl1_transport =
            poll_open_bootloader_pid(opener, &[PID_R6_DONGLE_8K, PID_R6_DONGLE_BL], &mcu1_timing)?;

        emit_progress(
            &mut progress_cb,
            LABEL_MCU1,
            DfuPhase::CheckingBootloader,
            0.0,
            "Checking 820 RF bootloader firmware version".to_owned(),
        );
        let bl1_ver = poll_bootloader_ready(
            &mut *bl1_transport,
            TARGET_DONGLE_RF_MCU1,
            &mcu1_timing,
            &|ms| opener.sleep(ms),
        )?;
        emit_progress(
            &mut progress_cb,
            LABEL_MCU1,
            DfuPhase::CheckingBootloader,
            100.0,
            format!("820 RF bootloader ready ({bl1_ver})"),
        );

        flash_mcu(
            &mut *bl1_transport,
            TARGET_DONGLE_RF_MCU1,
            mcu1_820_image,
            &mcu1_timing,
            LABEL_MCU1,
            &mut progress_cb,
            &|ms| opener.sleep(ms),
        )?;
        drop(bl1_transport);

        emit_progress(
            &mut progress_cb,
            LABEL_MCU1,
            DfuPhase::WaitingAppDevice,
            0.0,
            "Reopening 8K receiver application device (0x0022)".to_owned(),
        );
        let mut app1_transport = poll_open_app_pid(opener, PID_R6_DONGLE_8K, &mcu1_timing)?;
        let mcu1_ver = poll_app_firmware_version(
            &mut *app1_transport,
            TARGET_DONGLE_RF_MCU1,
            None,
            &mcu1_timing,
            &|ms| opener.sleep(ms),
        )?;

        emit_progress(
            &mut progress_cb,
            LABEL_MCU1,
            DfuPhase::Completed,
            100.0,
            format!(
                "8K Receiver updated (MCU0: {}, MCU1: {})",
                mcu0_ver.format_padded(),
                mcu1_ver.format_padded()
            ),
        );
        Ok((mcu0_ver, mcu1_ver))
    })();

    if let Err(ref err) = result {
        emit_progress(
            &mut progress_cb,
            active_label,
            DfuPhase::Failed,
            0.0,
            err.to_string(),
        );
    }
    result
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Sends a bootloader transition packet (`enter_bl` or `exit_bl`).
///
/// Windows `HidD_SetFeature` frequently reports `ERROR_GEN_FAILURE` (`0x1F`)
/// when the target MCU immediately resets USB mid-transfer; treat `Hid` errors
/// as an expected reboot disconnect while propagating non-`Hid` errors.
fn send_reboot_feature_report(
    transport: &mut dyn HidTransport,
    pkt: &[u8; REPORT_LEN],
) -> Result<(), DfuError> {
    match transport.send_feature_report(pkt) {
        Ok(()) | Err(ProtocolError::Hid(_)) => Ok(()),
        Err(err) => Err(DfuError::Protocol(err)),
    }
}

fn emit_progress<F>(
    progress_cb: &mut F,
    mcu_label: &str,
    phase: DfuPhase,
    percent: f32,
    detail: String,
) where
    F: FnMut(DfuProgress),
{
    progress_cb(DfuProgress {
        mcu_label: mcu_label.to_owned(),
        phase,
        percent: percent.clamp(0.0, 100.0),
        detail,
    });
}

fn send_dfu_chunk_with_poll(
    transport: &mut dyn HidTransport,
    req: &[u8; REPORT_LEN],
    delay_ms: u64,
    dev_id: u8,
    addr: u32,
    op: &'static str,
    sleep_fn: &dyn Fn(u64),
) -> Result<[u8; REPORT_LEN], DfuError> {
    for attempt in 0..MAX_DFU_CHUNK_POLLS {
        if attempt > 0 {
            sleep_fn(delay_ms);
        }
        match dfu_exchange(transport, req, delay_ms, delay_ms, sleep_fn) {
            Ok(resp) => {
                let status_ok = resp[1] == STATUS_OK || resp[1] == STATUS_ALT_OK;
                if status_ok && resp[5] == CAT_BOOTLOADER {
                    return Ok(resp);
                }
            }
            Err(ProtocolError::DeviceBusyTimeout { .. } | ProtocolError::CommandFailed { .. }) => {
                // Bootloader is still writing/verifying flash; continue up to MAX_DFU_CHUNK_POLLS.
            }
            Err(err) => return Err(DfuError::Protocol(err)),
        }
    }

    Err(DfuError::FlashChunkTimeout {
        op,
        dev_id,
        addr,
        attempts: MAX_DFU_CHUNK_POLLS,
    })
}

fn poll_open_pids<O: HidOpener>(
    opener: &mut O,
    pids: &[u16],
    timing: &DfuTiming,
) -> Result<Box<dyn HidTransport>, DfuError> {
    let attempts = timing.max_poll_attempts.max(1);
    for attempt in 0..attempts {
        if attempt > 0 {
            opener.sleep(timing.bootloader_poll_ms);
        }
        for &pid in pids {
            match opener.open_pid(pid) {
                Ok(transport) => return Ok(transport),
                Err(ProtocolError::DeviceNotFound | ProtocolError::Hid(_)) => continue,
                Err(err) => return Err(DfuError::Protocol(err)),
            }
        }
    }
    Err(DfuError::Protocol(ProtocolError::DeviceNotFound))
}

fn poll_open_bootloader_pid<O: HidOpener>(
    opener: &mut O,
    pids: &[u16],
    timing: &DfuTiming,
) -> Result<Box<dyn HidTransport>, DfuError> {
    let target_pid = *pids.last().unwrap_or(&PID_R6_MOUSE_BL);
    match poll_open_pids(opener, pids, timing) {
        Ok(transport) => Ok(transport),
        Err(DfuError::Protocol(ProtocolError::DeviceNotFound)) => {
            Err(DfuError::BootloaderEntryTimeout {
                target_pid,
                attempts: timing.max_poll_attempts.max(1),
            })
        }
        Err(err) => Err(err),
    }
}

fn poll_open_app_pid<O: HidOpener>(
    opener: &mut O,
    expected_pid: u16,
    timing: &DfuTiming,
) -> Result<Box<dyn HidTransport>, DfuError> {
    match poll_open_pids(opener, &[expected_pid], timing) {
        Ok(transport) => Ok(transport),
        Err(DfuError::Protocol(ProtocolError::DeviceNotFound)) => {
            Err(DfuError::AppDeviceReconnectTimeout {
                expected_pid,
                attempts: timing.max_poll_attempts.max(1),
            })
        }
        Err(err) => Err(err),
    }
}

fn poll_bootloader_ready(
    transport: &mut dyn HidTransport,
    dev_id: u8,
    timing: &DfuTiming,
    sleep_fn: &dyn Fn(u64),
) -> Result<String, DfuError> {
    let attempts = timing.max_poll_attempts.max(1);
    for attempt in 0..attempts {
        if attempt > 0 {
            sleep_fn(timing.bootloader_poll_ms);
        }
        match get_bl_fw_ver(transport, dev_id, timing.common_delay_ms, sleep_fn) {
            Ok(ver) if is_bootloader_version(&ver) => return Ok(ver),
            Ok(_) => continue,
            Err(DfuError::Protocol(
                ProtocolError::DeviceBusyTimeout { .. } | ProtocolError::CommandFailed { .. },
            )) => continue,
            Err(err) => return Err(err),
        }
    }

    Err(DfuError::BootloaderVersionTimeout { dev_id, attempts })
}

fn poll_app_firmware_version(
    transport: &mut dyn HidTransport,
    primary_dev_id: u8,
    fallback_dev_id: Option<u8>,
    timing: &DfuTiming,
    sleep_fn: &dyn Fn(u64),
) -> Result<FirmwareVersion, DfuError> {
    let attempts = timing.max_poll_attempts.max(1);
    for attempt in 0..attempts {
        if attempt > 0 {
            sleep_fn(timing.bootloader_poll_ms);
        }

        if let Some(ver) =
            try_read_nonzero_app_fw(transport, primary_dev_id, timing.common_delay_ms, sleep_fn)?
        {
            return Ok(ver);
        }

        if let Some(fallback_id) = fallback_dev_id {
            if let Some(ver) =
                try_read_nonzero_app_fw(transport, fallback_id, timing.common_delay_ms, sleep_fn)?
            {
                return Ok(ver);
            }
        }
    }

    Err(DfuError::AppFirmwareVersionUnavailable {
        dev_id: primary_dev_id,
    })
}

fn try_read_nonzero_app_fw(
    transport: &mut dyn HidTransport,
    dev_id: u8,
    delay_ms: u64,
    sleep_fn: &dyn Fn(u64),
) -> Result<Option<FirmwareVersion>, DfuError> {
    let req = commands::build_get_firmware_version(dev_id);
    match exchange_hid_with_retry(transport, &req, delay_ms, delay_ms, false, sleep_fn) {
        Ok(resp) => {
            let ver = commands::parse_firmware_version(&resp);
            if ver.is_zero() {
                Ok(None)
            } else {
                Ok(Some(ver))
            }
        }
        Err(ProtocolError::DeviceBusyTimeout { .. } | ProtocolError::CommandFailed { .. }) => {
            Ok(None)
        }
        Err(err) => Err(DfuError::Protocol(err)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::dfu::manifest::{
        load_bundled_dongle_820_firmware, load_bundled_dongle_at405_firmware,
        load_bundled_mouse_firmware,
    };
    use crate::protocol::REPORT_ID;

    #[derive(Debug)]
    struct MockDfuHardware {
        current_pid: Option<u16>,
        open_delay_polls: usize,
        bl_ready_polls: usize,
        chunk_wrong_cat_polls: usize,
        ignore_enter_bl: bool,
        ignore_exit_bl: bool,
        fail_reboot_reports_with_hid_error: bool,
        use_alt_status_02: bool,
        mouse_app_uses_target_02: bool,
        reopen_dongle_as_bl_on_mcu1: bool,
        corrupt_verify_addr: Option<u32>,
        mcu0_erased: bool,
        mcu1_erased: bool,
        mcu0_flash: BTreeMap<u32, u8>,
        mcu1_flash: BTreeMap<u32, u8>,
        mcu0_app_version: FirmwareVersion,
        mcu1_app_version: FirmwareVersion,
        opened_pids: Vec<u16>,
        slept_ms: Vec<u64>,
    }

    impl MockDfuHardware {
        fn new_mouse() -> Self {
            Self {
                current_pid: Some(PID_R6_WIRED),
                open_delay_polls: 0,
                bl_ready_polls: 0,
                chunk_wrong_cat_polls: 0,
                ignore_enter_bl: false,
                ignore_exit_bl: false,
                fail_reboot_reports_with_hid_error: false,
                use_alt_status_02: false,
                mouse_app_uses_target_02: false,
                reopen_dongle_as_bl_on_mcu1: false,
                corrupt_verify_addr: None,
                mcu0_erased: false,
                mcu1_erased: false,
                mcu0_flash: BTreeMap::new(),
                mcu1_flash: BTreeMap::new(),
                mcu0_app_version: FirmwareVersion::from_parts(0, 0, 3, 1),
                mcu1_app_version: FirmwareVersion::from_parts(0, 0, 0, 0),
                opened_pids: Vec::new(),
                slept_ms: Vec::new(),
            }
        }

        fn new_receiver_8k() -> Self {
            Self {
                current_pid: Some(PID_R6_DONGLE_8K),
                open_delay_polls: 0,
                bl_ready_polls: 0,
                chunk_wrong_cat_polls: 0,
                ignore_enter_bl: false,
                ignore_exit_bl: false,
                fail_reboot_reports_with_hid_error: false,
                use_alt_status_02: false,
                mouse_app_uses_target_02: false,
                reopen_dongle_as_bl_on_mcu1: false,
                corrupt_verify_addr: None,
                mcu0_erased: false,
                mcu1_erased: false,
                mcu0_flash: BTreeMap::new(),
                mcu1_flash: BTreeMap::new(),
                mcu0_app_version: FirmwareVersion::from_parts(0, 0, 3, 0),
                mcu1_app_version: FirmwareVersion::from_parts(0, 0, 3, 0),
                opened_pids: Vec::new(),
                slept_ms: Vec::new(),
            }
        }
    }

    struct MockDfuTransport {
        hw: Arc<Mutex<MockDfuHardware>>,
        bound_pid: u16,
        queued_resp: Option<[u8; REPORT_LEN]>,
    }

    impl HidTransport for MockDfuTransport {
        fn send_feature_report(&mut self, data: &[u8; REPORT_LEN]) -> Result<(), ProtocolError> {
            let mut hw = self.hw.lock().unwrap();
            let dev_id = data[3];
            let cat = data[5];
            let op = data[6];

            // enter_bl: buf[3]=dev_id, buf[4]=1, buf[5]=0, buf[6]=0, buf[7]=0xB0
            if data[4] == 1 && cat == 0 && op == 0 && data[7] == CAT_BOOTLOADER {
                self.queued_resp = None;
                if hw.ignore_enter_bl {
                    return Ok(());
                }
                match (self.bound_pid, dev_id) {
                    (PID_R6_WIRED, 0) => {
                        hw.current_pid = Some(PID_R6_MOUSE_BL);
                    }
                    (PID_R6_DONGLE_8K, 0) => {
                        hw.current_pid = Some(PID_R6_DONGLE_BL);
                    }
                    (PID_R6_DONGLE_8K, 1) => {
                        hw.current_pid = Some(if hw.reopen_dongle_as_bl_on_mcu1 {
                            PID_R6_DONGLE_BL
                        } else {
                            PID_R6_DONGLE_8K
                        });
                    }
                    _ => {}
                }
                if hw.fail_reboot_reports_with_hid_error {
                    return Err(ProtocolError::Hid(hidapi::HidError::HidApiError {
                        message: "HidD_SetFeature: (0x0000001F)".to_owned(),
                    }));
                }
                return Ok(());
            }

            // exit_bl: buf[3]=dev_id, buf[4]=1, buf[5]=0xB0, buf[6]=0x04, buf[7]=0xB0
            if cat == CAT_BOOTLOADER && op == 0x04 && data[7] == CAT_BOOTLOADER {
                self.queued_resp = None;
                if hw.ignore_exit_bl {
                    return Ok(());
                }
                match self.bound_pid {
                    PID_R6_MOUSE_BL => hw.current_pid = Some(PID_R6_WIRED),
                    PID_R6_DONGLE_BL | PID_R6_DONGLE_8K => hw.current_pid = Some(PID_R6_DONGLE_8K),
                    _ => {}
                }
                if hw.fail_reboot_reports_with_hid_error {
                    return Err(ProtocolError::Hid(hidapi::HidError::HidApiError {
                        message: "HidD_SetFeature: (0x0000001F)".to_owned(),
                    }));
                }
                return Ok(());
            }

            let ok_status = if hw.use_alt_status_02 && cat == CAT_BOOTLOADER {
                STATUS_ALT_OK
            } else {
                STATUS_OK
            };

            let mut resp = [0u8; REPORT_LEN];
            resp[0] = REPORT_ID;
            resp[1] = ok_status;
            resp[3..7].copy_from_slice(&data[3..7]);

            match (cat, op) {
                // Normal mode GetFirmwareVersion (0x00, 0x81)
                (0x00, 0x81) => {
                    let ver = if self.bound_pid == PID_R6_WIRED {
                        if hw.mouse_app_uses_target_02 && dev_id == 0 {
                            [0, 0, 0, 0]
                        } else {
                            hw.mcu0_app_version.bytes
                        }
                    } else if dev_id == 0 {
                        hw.mcu0_app_version.bytes
                    } else {
                        hw.mcu1_app_version.bytes
                    };
                    resp[7..11].copy_from_slice(&ver);
                }
                // DFU GetBLFWVer (0xB0, 0x80)
                (CAT_BOOTLOADER, 0x80) => {
                    if hw.bl_ready_polls > 0 {
                        hw.bl_ready_polls -= 1;
                        resp[9..13].copy_from_slice(&[0x00, 0x00, 0x00, 0x00]);
                    } else {
                        resp[9..13].copy_from_slice(&[0x0B, 0x01, 0x00, 0x02]);
                    }
                }
                // DFU Erase (0xB0, 0x01)
                (CAT_BOOTLOADER, 0x01) => {
                    if dev_id == 0 {
                        hw.mcu0_erased = true;
                        hw.mcu0_flash.clear();
                    } else {
                        hw.mcu1_erased = true;
                        hw.mcu1_flash.clear();
                    }
                }
                // DFU Write chunk (0xB0, 0x02)
                (CAT_BOOTLOADER, 0x02) => {
                    if hw.chunk_wrong_cat_polls > 0 {
                        hw.chunk_wrong_cat_polls -= 1;
                        resp[5] = 0x00; // Not yet echoed as CAT_BOOTLOADER (0xB0)
                    } else {
                        let chunk_len = usize::from(data[7]);
                        let addr = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
                        let flash = if dev_id == 0 {
                            &mut hw.mcu0_flash
                        } else {
                            &mut hw.mcu1_flash
                        };
                        for i in 0..chunk_len {
                            flash.insert(addr + i as u32, data[12 + i] ^ DFU_XOR_KEY);
                        }
                    }
                }
                // DFU Verify chunk (0xB0, 0x83)
                (CAT_BOOTLOADER, 0x83) => {
                    let read_len = usize::from(data[7]).min(DFU_CHUNK_SIZE);
                    let addr = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
                    let corrupt_addr = hw.corrupt_verify_addr;
                    let flash = if dev_id == 0 {
                        &hw.mcu0_flash
                    } else {
                        &hw.mcu1_flash
                    };
                    for i in 0..read_len {
                        let byte_addr = addr + i as u32;
                        let mut plain = flash.get(&byte_addr).copied().unwrap_or(0xFF);
                        if corrupt_addr == Some(byte_addr) {
                            plain ^= 0x01;
                        }
                        resp[12 + i] = plain ^ DFU_XOR_KEY;
                    }
                }
                _ => {}
            }

            self.queued_resp = Some(resp);
            Ok(())
        }

        fn get_feature_report(&mut self) -> Result<[u8; REPORT_LEN], ProtocolError> {
            self.queued_resp
                .take()
                .ok_or(ProtocolError::InvalidResponse {
                    context: "mock_dfu_get_feature_report",
                    detail: "no response queued".to_owned(),
                })
        }
    }

    struct MockHidOpener {
        hw: Arc<Mutex<MockDfuHardware>>,
    }

    impl MockHidOpener {
        fn new(hw: MockDfuHardware) -> Self {
            Self {
                hw: Arc::new(Mutex::new(hw)),
            }
        }
    }

    impl HidOpener for MockHidOpener {
        fn open_pid(&mut self, pid: u16) -> Result<Box<dyn HidTransport>, ProtocolError> {
            let mut hw = self.hw.lock().unwrap();
            if hw.open_delay_polls > 0 {
                hw.open_delay_polls -= 1;
                return Err(ProtocolError::DeviceNotFound);
            }
            if hw.current_pid == Some(pid) {
                hw.opened_pids.push(pid);
                Ok(Box::new(MockDfuTransport {
                    hw: Arc::clone(&self.hw),
                    bound_pid: pid,
                    queued_resp: None,
                }))
            } else {
                Err(ProtocolError::DeviceNotFound)
            }
        }

        fn sleep(&self, ms: u64) {
            self.hw.lock().unwrap().slept_ms.push(ms);
        }
    }

    #[test]
    fn dfu_packet_builders_and_bl_version_parser_match_protocol() {
        let enter = build_enter_bl(0);
        assert_eq!(
            (enter[3], enter[4], enter[5], enter[6], enter[7]),
            (0, 1, 0, 0, 0xB0)
        );

        let get_ver = build_get_bl_ver(1);
        assert_eq!(
            (get_ver[3], get_ver[4], get_ver[5], get_ver[6]),
            (1, 6, 0xB0, 0x80)
        );

        let erase = build_erase(0);
        assert_eq!((erase[3], erase[4], erase[5], erase[6]), (0, 8, 0xB0, 0x01));

        let verify = build_verify_chunk(1, [0x08, 0x00, 0x60, 0x00]);
        assert_eq!(
            &verify[3..12],
            &[1, 32, 0xB0, 0x83, 32, 0x08, 0x00, 0x60, 0x00]
        );

        let exit = build_exit_bl(1);
        assert_eq!(
            (exit[3], exit[4], exit[5], exit[6], exit[7]),
            (1, 1, 0xB0, 0x04, 0xB0)
        );

        let mut resp = [0u8; REPORT_LEN];
        resp[9..13].copy_from_slice(&[0x0B, 0x01, 0x00, 0x0A]);
        let parsed = parse_bl_ver(&resp);
        assert_eq!(parsed, "b.01.00.0a");
        assert!(is_bootloader_version(&parsed));
        assert!(!is_bootloader_version("0.00.00.00"));
    }

    #[test]
    fn end_to_end_mouse_dfu_with_bundled_firmware_and_status_alt_ok() {
        let mouse_img = load_bundled_mouse_firmware().unwrap();
        let mut hw = MockDfuHardware::new_mouse();
        hw.use_alt_status_02 = true;
        hw.bl_ready_polls = 2;
        hw.mouse_app_uses_target_02 = true;
        let mut opener = MockHidOpener::new(hw);

        let mut phases = Vec::new();
        let mut completed_detail = None;
        let fw = update_mouse(&mut opener, &mouse_img, DfuTiming::instant(), |p| {
            if phases.last() != Some(&p.phase) {
                phases.push(p.phase);
            }
            if p.phase == DfuPhase::Completed {
                completed_detail = Some(p.detail);
            }
        })
        .unwrap();

        assert_eq!(fw, FirmwareVersion::from_parts(0, 0, 3, 1));
        assert!(
            completed_detail
                .as_deref()
                .is_some_and(|d| d.contains("00.00.03.01")),
            "unexpected completed detail: {completed_detail:?}"
        );
        assert_eq!(
            phases,
            vec![
                DfuPhase::EnteringBootloader,
                DfuPhase::WaitingBootloaderDevice,
                DfuPhase::CheckingBootloader,
                DfuPhase::Erasing,
                DfuPhase::Programming,
                DfuPhase::Verifying,
                DfuPhase::Rebooting,
                DfuPhase::WaitingAppDevice,
                DfuPhase::Completed,
            ]
        );

        let guard = opener.hw.lock().unwrap();
        assert!(guard.mcu0_erased);
        assert_eq!(guard.mcu0_flash.len(), mouse_img.raw_data.len());
        assert_eq!(
            guard.opened_pids,
            vec![PID_R6_WIRED, PID_R6_MOUSE_BL, PID_R6_WIRED]
        );
        for (i, expected) in mouse_img.raw_data.iter().enumerate() {
            let addr = mouse_img.start_addr + i as u32;
            assert_eq!(guard.mcu0_flash.get(&addr), Some(expected));
        }
    }

    #[test]
    fn end_to_end_receiver_8k_dual_mcu_dfu_with_bundled_firmwares() {
        let mcu0_img = load_bundled_dongle_at405_firmware().unwrap();
        let mcu1_img = load_bundled_dongle_820_firmware().unwrap();

        let mut hw = MockDfuHardware::new_receiver_8k();
        hw.reopen_dongle_as_bl_on_mcu1 = true;
        let mut opener = MockHidOpener::new(hw);

        let mut completed_detail = None;
        let (v0, v1) = update_receiver_8k(
            &mut opener,
            &mcu0_img,
            &mcu1_img,
            DfuTiming::instant(),
            DfuTiming::instant(),
            |p| {
                if p.phase == DfuPhase::Completed {
                    completed_detail = Some(p.detail);
                }
            },
        )
        .unwrap();

        assert!(
            completed_detail
                .as_deref()
                .is_some_and(|d| d.contains("MCU0: 00.00.03.00, MCU1: 00.00.03.00")),
            "unexpected completed detail: {completed_detail:?}"
        );
        assert_eq!(v0, FirmwareVersion::from_parts(0, 0, 3, 0));
        assert_eq!(v1, FirmwareVersion::from_parts(0, 0, 3, 0));

        let guard = opener.hw.lock().unwrap();
        assert!(guard.mcu0_erased);
        assert!(guard.mcu1_erased);
        assert_eq!(guard.mcu0_flash.len(), mcu0_img.raw_data.len());
        assert_eq!(guard.mcu1_flash.len(), mcu1_img.raw_data.len());
        assert_eq!(
            guard.opened_pids,
            vec![
                PID_R6_DONGLE_8K,
                PID_R6_DONGLE_BL,
                PID_R6_DONGLE_8K,
                PID_R6_DONGLE_BL,
                PID_R6_DONGLE_8K,
            ]
        );
    }

    #[test]
    fn verify_mismatch_returns_exact_offset_expected_and_actual_and_emits_failed() {
        let image = ParsedFirmwareImage {
            start_addr: 0x0800_6000,
            raw_data: (0..70u8).collect(),
        };

        let mut hw = MockDfuHardware::new_mouse();
        hw.corrupt_verify_addr = Some(0x0800_6000 + 35);
        let mut opener = MockHidOpener::new(hw);

        let mut last_phase = DfuPhase::Idle;
        let err = update_mouse(&mut opener, &image, DfuTiming::instant(), |p| {
            last_phase = p.phase;
        })
        .unwrap_err();

        assert_eq!(last_phase, DfuPhase::Failed);
        assert!(matches!(
            err,
            DfuError::VerificationMismatch {
                offset: 35,
                address: 0x0800_6023,
                expected: 35,
                actual: 34
            }
        ));
    }

    #[test]
    fn bootloader_entry_version_and_reconnect_timeouts_surface_clean_errors() {
        let tiny = ParsedFirmwareImage {
            start_addr: 0x0002_7000,
            raw_data: vec![0xAA; 16],
        };
        let timing = DfuTiming {
            max_poll_attempts: 3,
            ..DfuTiming::instant()
        };

        // Case 1: Bootloader PID 0xB021 never enumerates.
        let mut hw_entry = MockDfuHardware::new_mouse();
        hw_entry.ignore_enter_bl = true;
        let mut opener_entry = MockHidOpener::new(hw_entry);
        let err = update_mouse(&mut opener_entry, &tiny, timing, |_| {}).unwrap_err();
        assert!(matches!(
            err,
            DfuError::BootloaderEntryTimeout {
                target_pid: PID_R6_MOUSE_BL,
                attempts: 3
            }
        ));

        // Case 2: Bootloader version never includes 'b'/'B'.
        let mut hw_ver = MockDfuHardware::new_mouse();
        hw_ver.bl_ready_polls = 10;
        let mut opener_ver = MockHidOpener::new(hw_ver);
        let err = update_mouse(&mut opener_ver, &tiny, timing, |_| {}).unwrap_err();
        assert!(matches!(
            err,
            DfuError::BootloaderVersionTimeout {
                dev_id: 0,
                attempts: 3
            }
        ));

        // Case 3: App PID 0x0021 never reconnects after exit_bl.
        let mut hw_reconn = MockDfuHardware::new_mouse();
        hw_reconn.ignore_exit_bl = true;
        let mut opener_reconn = MockHidOpener::new(hw_reconn);
        let err = update_mouse(&mut opener_reconn, &tiny, timing, |_| {}).unwrap_err();
        assert!(matches!(
            err,
            DfuError::AppDeviceReconnectTimeout {
                expected_pid: PID_R6_WIRED,
                attempts: 3
            }
        ));
    }

    #[test]
    fn cache_4k_flush_boundary_uses_4k_delay_and_chunk_poll_retries_wrong_category() {
        // 130 chunks * 32 bytes = 4160 bytes -> crosses 128-chunk (4096 byte) cache boundary once.
        let image = ParsedFirmwareImage {
            start_addr: 0x0800_6000,
            raw_data: (0..4160usize).map(|i| (i & 0xFF) as u8).collect(),
        };
        let mut hw = MockDfuHardware::new_receiver_8k();
        hw.chunk_wrong_cat_polls = 2;
        let mut opener = MockHidOpener::new(hw);
        let timing = DfuTiming {
            program_delay_ms: 1,
            program_delay_4k_ms: 7,
            verify_delay_ms: 2,
            bootloader_poll_ms: 3,
            max_poll_attempts: 5,
            common_delay_ms: 4,
            erase_delay_ms: 5,
        };

        let (v0, v1) =
            update_receiver_8k(&mut opener, &image, &image, timing, timing, |_| {}).unwrap();
        assert_eq!(v0, FirmwareVersion::from_parts(0, 0, 3, 0));
        assert_eq!(v1, FirmwareVersion::from_parts(0, 0, 3, 0));

        let guard = opener.hw.lock().unwrap();
        // Verify 4K delay (7ms) was triggered for both MCU0 and MCU1 (plus chunk retry).
        let count_4k_sleeps = guard.slept_ms.iter().filter(|&&ms| ms == 7).count();
        assert!(count_4k_sleeps >= 2);
        // Verify MCU1 opened 0x0022 directly when dongle didn't change PID.
        assert_eq!(
            guard.opened_pids,
            vec![
                PID_R6_DONGLE_8K,
                PID_R6_DONGLE_BL,
                PID_R6_DONGLE_8K,
                PID_R6_DONGLE_8K,
                PID_R6_DONGLE_8K,
            ]
        );
    }

    #[test]
    fn enter_and_exit_bl_tolerate_usb_reset_hid_error_for_mouse_and_receiver() {
        let tiny = ParsedFirmwareImage {
            start_addr: 0x0002_7000,
            raw_data: vec![0x5A; 32],
        };
        let timing = DfuTiming {
            bootloader_poll_ms: 17,
            ..DfuTiming::instant()
        };

        let mut mouse_hw = MockDfuHardware::new_mouse();
        mouse_hw.fail_reboot_reports_with_hid_error = true;
        let mut mouse_opener = MockHidOpener::new(mouse_hw);
        let mouse_ver = update_mouse(&mut mouse_opener, &tiny, timing, |_| {}).unwrap();
        assert_eq!(mouse_ver, FirmwareVersion::from_parts(0, 0, 3, 1));
        assert!(mouse_opener.hw.lock().unwrap().slept_ms.contains(&17));

        let mut rx_hw = MockDfuHardware::new_receiver_8k();
        rx_hw.fail_reboot_reports_with_hid_error = true;
        let mut rx_opener = MockHidOpener::new(rx_hw);
        let (v0, v1) =
            update_receiver_8k(&mut rx_opener, &tiny, &tiny, timing, timing, |_| {}).unwrap();
        assert_eq!(v0, FirmwareVersion::from_parts(0, 0, 3, 0));
        assert_eq!(v1, FirmwareVersion::from_parts(0, 0, 3, 0));
        let rx_sleeps = rx_opener
            .hw
            .lock()
            .unwrap()
            .slept_ms
            .iter()
            .filter(|&&ms| ms == 17)
            .count();
        assert!(rx_sleeps >= 2);
    }
}
