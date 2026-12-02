//! Pure AttackShark R6 HID command packet builders, data models, and response parsers.
//!
//! Every function in this module is pure (no I/O or sleeps) and operates on
//! fixed 65-byte HID Feature Report buffers `[u8; REPORT_LEN]` where byte `0`
//! is `REPORT_ID` (`0x00`) and response byte `1` is the normalized status byte.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{
    CAT_BUTTONS, CAT_LIGHTING, CAT_MACROS, CAT_PERFORMANCE, CAT_SYSTEM, ProtocolError, REPORT_ID,
    REPORT_LEN, TARGET_DONGLE_MCU0, TARGET_DONGLE_RF_MCU1, TARGET_MOUSE,
};

/// Maximum number of onboard mouse profiles (`0..=3`).
pub const MAX_PROFILES: u8 = 4;

/// Maximum number of DPI stages supported by the AttackShark R6 (`1..=6`).
pub const MAX_DPI_STAGES: usize = 6;

/// Sentinel sleep-timeout value (`0xFFFF`) indicating sleep is disabled.
pub const SLEEP_TIME_DISABLED: u16 = 0xFFFF;

/// Maximum macro ID slot scanned by `GetExistMacroInfo` (`1..=29`).
pub const MAX_MACRO_SLOTS: u16 = 29;

/// Maximum payload chunk size per `SetMacroData` packet (`65 - 14 = 51` bytes).
pub const MACRO_SET_CHUNK_MAX: usize = 51;

/// Standard chunk size per `GetMacroData` request (`50` bytes).
pub const MACRO_GET_CHUNK_MAX: usize = 50;

/// Bitmask bit `0x80` ORed onto an opcode to form a GET request.
const OP_GET_FLAG: u8 = 0x80;

// System category (`0x00`) opcodes.
const OP_SYS_FACTORY_RESET: u8 = 0x00;
const OP_SYS_FW_VERSION: u8 = 0x01;
const OP_SYS_BATTERY: u8 = 0x03;
const OP_SYS_PROFILE: u8 = 0x05;
const OP_SYS_SLEEP_TIME: u8 = 0x07;
const OP_SYS_DEBOUNCE: u8 = 0x08;
const OP_SYS_CONNECTED_PID: u8 = 0x0B;
const OP_SYS_PAIR_STATUS: u8 = 0x0C;
const OP_SYS_RESET_PROFILE: u8 = 0x0D;

// Performance category (`0x01`) opcodes.
const OP_PERF_POLLING_RATE: u8 = 0x00;
const OP_PERF_DPI_STAGES: u8 = 0x01;
const OP_PERF_ACTIVE_DPI: u8 = 0x02;
const OP_PERF_ANGLE_SNAP: u8 = 0x04;
const OP_PERF_LOD: u8 = 0x08;
const OP_PERF_MOTION_SYNC: u8 = 0x09;
const OP_PERF_RIPPLE_CONTROL: u8 = 0x0A;
const OP_PERF_DPI_XY_INDEP: u8 = 0x0D;
const OP_PERF_SENSOR_WAKEUP: u8 = 0x11;
const OP_PERF_TRACKING_MODE: u8 = 0x13;

// Lighting category (`0x02`) opcodes.
const OP_LIGHT_DPI_COLORS: u8 = 0x01;
const OP_LIGHT_DONGLE_LED: u8 = 0x04;

// Buttons category (`0x03`) opcodes.
const OP_BTN_MAPPING: u8 = 0x00;

// Macros category (`0x04`) opcodes.
const OP_MACRO_ALLOC_OR_SIZE: u8 = 0x01;
const OP_MACRO_DELETE: u8 = 0x02;
const OP_MACRO_DATA: u8 = 0x03;

/// Active transport / mouse connection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConnectionMode {
    /// Connected directly over USB cable (`PID 0x0021`).
    Wired,
    /// Connected wirelessly via the 8K USB receiver (`PID 0x0022`).
    Wireless8K,
    /// No mouse reachable (either unplugged or 8K dongle idle / mouse asleep).
    #[default]
    Disconnected,
    /// Virtual simulated device for UI preview or testing.
    Mock,
}

impl fmt::Display for ConnectionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wired => f.write_str("Wired USB"),
            Self::Wireless8K => f.write_str("8K Wireless"),
            Self::Disconnected => f.write_str("Disconnected"),
            Self::Mock => f.write_str("Mock Device"),
        }
    }
}

/// Mouse battery charge level and charging indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BatteryStatus {
    /// `true` when mouse reports active charging over USB.
    pub is_charging: bool,
    /// Battery charge percentage clamped to `0..=100`.
    pub percent: u8,
}

/// 4-part firmware version (`major.minor.patch.build`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct FirmwareVersion {
    /// Raw 4-byte version tuple `[b0, b1, b2, b3]`.
    pub bytes: [u8; 4],
}

impl FirmwareVersion {
    /// Constructs a `FirmwareVersion` from `[major, minor, patch, build]` components.
    #[must_use]
    pub const fn from_parts(major: u8, minor: u8, patch: u8, build: u8) -> Self {
        Self {
            bytes: [major, minor, patch, build],
        }
    }

    /// Returns the major version component.
    #[must_use]
    pub const fn major(&self) -> u8 {
        self.bytes[0]
    }

    /// Returns the minor version component.
    #[must_use]
    pub const fn minor(&self) -> u8 {
        self.bytes[1]
    }

    /// Returns the patch version component.
    #[must_use]
    pub const fn patch(&self) -> u8 {
        self.bytes[2]
    }

    /// Returns the build version component.
    #[must_use]
    pub const fn build(&self) -> u8 {
        self.bytes[3]
    }

    /// Returns `true` when all four version bytes are zero (`0.0.0.0`).
    #[must_use]
    pub const fn is_zero(&self) -> bool {
        matches!(self.bytes, [0, 0, 0, 0])
    }

    /// Returns `true` if `self` represents a strictly newer version than `other`.
    #[must_use]
    pub const fn is_newer_than(&self, other: &Self) -> bool {
        let a = u32::from_be_bytes(self.bytes);
        let b = u32::from_be_bytes(other.bytes);
        a > b
    }

    /// Formats the version compactly without zero-padding (e.g. `"0.0.3.1"`).
    #[must_use]
    pub fn format_short(&self) -> String {
        format!(
            "{}.{}.{}.{}",
            self.bytes[0], self.bytes[1], self.bytes[2], self.bytes[3]
        )
    }

    /// Formats the version with two-digit zero-padding (e.g. `"00.00.03.01"`),
    /// matching `DriverCore` and firmware release filenames.
    #[must_use]
    pub fn format_padded(&self) -> String {
        format!(
            "{:02}.{:02}.{:02}.{:02}",
            self.bytes[0], self.bytes[1], self.bytes[2], self.bytes[3]
        )
    }
}

impl fmt::Display for FirmwareVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}",
            self.bytes[0], self.bytes[1], self.bytes[2], self.bytes[3]
        )
    }
}

/// Connected wireless mouse VID/PID reported by the 8K dongle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ConnectedDeviceIds {
    /// USB Vendor ID of the paired mouse (`0` if unreachable/idle).
    pub vid: u16,
    /// USB Product ID of the paired mouse (`0` if unreachable/idle).
    pub pid: u16,
}

/// Supported USB/wireless polling rates and their wire-protocol codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum PollingRate {
    /// 125 Hz (`0x08`).
    Hz125 = 8,
    /// 250 Hz (`0x04`).
    Hz250 = 4,
    /// 500 Hz (`0x02`).
    Hz500 = 2,
    /// 1000 Hz (`0x01` on write; `0x01` or `0x10` on read).
    Hz1000 = 1,
    /// 2000 Hz (`0x20`).
    Hz2000 = 32,
    /// 4000 Hz (`0x40`).
    Hz4000 = 64,
    /// 8000 Hz (`0x80`).
    Hz8000 = 128,
}

impl PollingRate {
    /// All supported polling rates in ascending frequency order.
    pub const ALL: [Self; 7] = [
        Self::Hz125,
        Self::Hz250,
        Self::Hz500,
        Self::Hz1000,
        Self::Hz2000,
        Self::Hz4000,
        Self::Hz8000,
    ];

    /// Returns the wire-protocol byte written to the mouse.
    #[must_use]
    pub const fn to_wire_code(self) -> u8 {
        self as u8
    }

    /// Parses a wire-protocol polling rate byte (accepting both `1` and `16` for 1000 Hz).
    pub fn from_wire_code(code: u8) -> Result<Self, ProtocolError> {
        match code {
            8 => Ok(Self::Hz125),
            4 => Ok(Self::Hz250),
            2 => Ok(Self::Hz500),
            1 | 16 => Ok(Self::Hz1000),
            32 => Ok(Self::Hz2000),
            64 => Ok(Self::Hz4000),
            128 => Ok(Self::Hz8000),
            other => Err(ProtocolError::InvalidResponse {
                context: "polling_rate",
                detail: format!("unknown polling rate code: 0x{other:02X}"),
            }),
        }
    }

    /// Returns the polling frequency in Hertz.
    #[must_use]
    pub const fn hz(self) -> u16 {
        match self {
            Self::Hz125 => 125,
            Self::Hz250 => 250,
            Self::Hz500 => 500,
            Self::Hz1000 => 1000,
            Self::Hz2000 => 2000,
            Self::Hz4000 => 4000,
            Self::Hz8000 => 8000,
        }
    }
}

impl fmt::Display for PollingRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz", self.hz())
    }
}

/// Lift-off distance (LOD) sensor preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Lod {
    /// 0.7 mm (PAW3950 low-lift mode, wire code `0x87` / `135`).
    Mm0_7 = 0x87,
    /// 1.0 mm (wire code `0x01`).
    Mm1_0 = 1,
    /// 2.0 mm (wire code `0x02`).
    Mm2_0 = 2,
}

impl Lod {
    /// All supported lift-off distance presets.
    pub const ALL: [Self; 3] = [Self::Mm0_7, Self::Mm1_0, Self::Mm2_0];

    /// Returns the wire-protocol byte value.
    #[must_use]
    pub const fn to_wire_code(self) -> u8 {
        self as u8
    }

    /// Decodes a wire-protocol LOD code.
    pub fn from_wire_code(code: u8) -> Result<Self, ProtocolError> {
        match code {
            0x87 => Ok(Self::Mm0_7),
            1 => Ok(Self::Mm1_0),
            2 => Ok(Self::Mm2_0),
            other => Err(ProtocolError::InvalidResponse {
                context: "lod",
                detail: format!("unknown LOD code: 0x{other:02X}"),
            }),
        }
    }

    /// Returns the lift-off distance in millimeters.
    #[must_use]
    pub const fn mm(self) -> f32 {
        match self {
            Self::Mm0_7 => 0.7,
            Self::Mm1_0 => 1.0,
            Self::Mm2_0 => 2.0,
        }
    }
}

impl fmt::Display for Lod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1} mm", self.mm())
    }
}

/// A single DPI stage with independent X/Y DPI values and RGB indicator color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiStage {
    /// Horizontal DPI sensitivity.
    pub x: u16,
    /// Vertical DPI sensitivity.
    pub y: u16,
    /// Indicator RGB color `[R, G, B]`.
    pub color: [u8; 3],
}

impl Default for DpiStage {
    fn default() -> Self {
        Self {
            x: 800,
            y: 800,
            color: [0x00, 0xA8, 0xFF],
        }
    }
}

/// Remappable physical mouse button and scroll/DPI input identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ButtonId {
    /// Primary left mouse button (`1`).
    Left = 1,
    /// Secondary right mouse button (`2`).
    Right = 2,
    /// Middle scroll-wheel click (`3`).
    Middle = 3,
    /// Side back button (`4`).
    Backward = 4,
    /// Side forward button (`5`).
    Forward = 5,
    /// Scroll wheel up (`16`).
    ScrollUp = 16,
    /// Scroll wheel down (`17`).
    ScrollDown = 17,
    /// Dedicated DPI+ button (`18`).
    DpiUp = 18,
    /// Dedicated DPI- button (`19`).
    DpiDown = 19,
    /// DPI loop-up button (`20`).
    DpiLoopUp = 20,
    /// DPI loop-down button (`21`).
    DpiLoopDown = 21,
}

impl ButtonId {
    /// All standard AttackShark R6 remappable button IDs.
    pub const ALL: [Self; 11] = [
        Self::Left,
        Self::Right,
        Self::Middle,
        Self::Backward,
        Self::Forward,
        Self::ScrollUp,
        Self::ScrollDown,
        Self::DpiUp,
        Self::DpiDown,
        Self::DpiLoopUp,
        Self::DpiLoopDown,
    ];

    /// Primary clickable mouse buttons (`Left`, `Right`, `Middle`, `Backward`, `Forward`).
    pub const PRIMARY: [Self; 5] = [
        Self::Left,
        Self::Right,
        Self::Middle,
        Self::Backward,
        Self::Forward,
    ];

    /// The 6 physical buttons present on the AttackShark R6 mouse.
    pub const R6_SUPPORTED: [Self; 6] = [
        Self::Left,
        Self::Right,
        Self::Middle,
        Self::Backward,
        Self::Forward,
        Self::DpiLoopUp,
    ];

    /// Returns the wire-protocol button ID byte.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Converts a wire-protocol button ID byte into a `ButtonId`.
    pub fn from_u8(id: u8) -> Result<Self, ProtocolError> {
        match id {
            1 => Ok(Self::Left),
            2 => Ok(Self::Right),
            3 => Ok(Self::Middle),
            4 => Ok(Self::Backward),
            5 => Ok(Self::Forward),
            16 => Ok(Self::ScrollUp),
            17 => Ok(Self::ScrollDown),
            18 => Ok(Self::DpiUp),
            19 => Ok(Self::DpiDown),
            20 => Ok(Self::DpiLoopUp),
            21 => Ok(Self::DpiLoopDown),
            other => Err(ProtocolError::InvalidResponse {
                context: "button_id",
                detail: format!("unknown button id: {other}"),
            }),
        }
    }
}

impl fmt::Display for ButtonId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Left => f.write_str("Left Click"),
            Self::Right => f.write_str("Right Click"),
            Self::Middle => f.write_str("Middle Click"),
            Self::Backward => f.write_str("Back"),
            Self::Forward => f.write_str("Forward"),
            Self::ScrollUp => f.write_str("Scroll Up"),
            Self::ScrollDown => f.write_str("Scroll Down"),
            Self::DpiUp => f.write_str("DPI +"),
            Self::DpiDown => f.write_str("DPI -"),
            Self::DpiLoopUp => f.write_str("DPI Loop +"),
            Self::DpiLoopDown => f.write_str("DPI Loop -"),
        }
    }
}

/// Action assigned to a mouse button (`CAT_BUTTONS = 0x03`, `op = 0x00`/`0x80`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonAction {
    /// Button disabled (`func = 0`, `[]`).
    Disabled,
    /// Standard mouse button code (`func = 1`, `[code]`).
    MouseButton(u8),
    /// Rapid/fire multi-click (`func = 2`, `[button, 1, count, delay_hi, delay_lo]`).
    FireClick {
        /// Target mouse button code (`1` = Left, etc.).
        button: u8,
        /// Number of clicks per trigger.
        count: u8,
        /// Interval between clicks in milliseconds.
        delay_ms: u16,
    },
    /// Keyboard key + modifier mask (`func = 4`, `[modifiers, hid_key]`).
    KeyboardCombo {
        /// HID modifier bitmask (LCtrl=0x01, LShift=0x02, LAlt=0x04, LGui=0x08, ...).
        modifiers: u8,
        /// USB HID Keyboard Usage ID.
        hid_key: u8,
    },
    /// USB HID Consumer Control media key (`func = 5`, big-endian `u16`).
    MediaKey(u16),
    /// System power key (`func = 6`, `[code]`).
    PowerKey(u8),
    /// Cycle DPI stages upwards (`func = 7`, `[6]`).
    DpiCycleUp,
    /// Cycle DPI stages downwards (`func = 7`, `[7]`).
    DpiCycleDown,
    /// Step DPI stage up (`func = 7`, `[1]`).
    DpiStageUp,
    /// Step DPI stage down (`func = 7`, `[2]`).
    DpiStageDown,
    /// Temporarily lock DPI to `dpi` while held (`func = 7`, `[5, hi, lo, hi, lo]`).
    DpiLock(u16),
    /// Profile switching action (`func = 8`, `[code]`; `1=Up, 2=Down, 3=LoopUp, 4=LoopDown`).
    ProfileAction(u8),
    /// Show battery indicator LED (`func = 12`, `[1]`).
    BatteryIndicator,
    /// Macro playback mode I: run `loops` times (`func = 16`, `[id_hi, id_lo, loops]`).
    MacroI {
        /// Stored macro slot ID (`1..=29`).
        macro_id: u16,
        /// Repeat count.
        loops: u8,
    },
    /// Macro playback mode II: loop until pressed again (`func = 17`, `[id_hi, id_lo]`).
    MacroII(u16),
    /// Macro playback mode III: loop while button held (`func = 18`, `[id_hi, id_lo]`).
    MacroIII(u16),
    /// Unrecognized or vendor-specific binding preserved losslessly for roundtrip.
    Raw {
        /// Raw function ID byte at `buf[10]`.
        function_id: u8,
        /// Raw payload bytes from `buf[12..12 + len]`.
        data: Vec<u8>,
    },
}

impl ButtonAction {
    /// Encodes this action into `(function_id, payload_bytes)`.
    #[must_use]
    pub fn to_wire(&self) -> (u8, Vec<u8>) {
        match self {
            Self::Disabled => (0, Vec::new()),
            Self::MouseButton(code) => (1, vec![*code]),
            Self::FireClick {
                button,
                count,
                delay_ms,
            } => {
                let [hi, lo] = delay_ms.to_be_bytes();
                (2, vec![*button, 1, *count, hi, lo])
            }
            Self::KeyboardCombo { modifiers, hid_key } => (4, vec![*modifiers, *hid_key]),
            Self::MediaKey(code) => (5, code.to_be_bytes().to_vec()),
            Self::PowerKey(code) => (6, vec![*code]),
            Self::DpiStageUp => (7, vec![1]),
            Self::DpiStageDown => (7, vec![2]),
            Self::DpiLock(dpi) => {
                let [hi, lo] = dpi.to_be_bytes();
                (7, vec![5, hi, lo, hi, lo])
            }
            Self::DpiCycleUp => (7, vec![6]),
            Self::DpiCycleDown => (7, vec![7]),
            Self::ProfileAction(code) => (8, vec![*code]),
            Self::BatteryIndicator => (12, vec![1]),
            Self::MacroI { macro_id, loops } => {
                let [hi, lo] = macro_id.to_be_bytes();
                (16, vec![hi, lo, *loops])
            }
            Self::MacroII(macro_id) => (17, macro_id.to_be_bytes().to_vec()),
            Self::MacroIII(macro_id) => (18, macro_id.to_be_bytes().to_vec()),
            Self::Raw { function_id, data } => (*function_id, data.clone()),
        }
    }

    /// Decodes a `ButtonAction` from `(function_id, payload_bytes)`.
    #[must_use]
    pub fn from_wire(function_id: u8, data: &[u8]) -> Self {
        match (function_id, data) {
            (0, []) => Self::Disabled,
            (1, [code]) => Self::MouseButton(*code),
            (2, [button, 1, count, hi, lo]) => Self::FireClick {
                button: *button,
                count: *count,
                delay_ms: u16::from_be_bytes([*hi, *lo]),
            },
            (4, [modifiers, hid_key]) => Self::KeyboardCombo {
                modifiers: *modifiers,
                hid_key: *hid_key,
            },
            (5, [hi, lo]) => Self::MediaKey(u16::from_be_bytes([*hi, *lo])),
            (6, [code]) => Self::PowerKey(*code),
            (7, [1]) => Self::DpiStageUp,
            (7, [2]) => Self::DpiStageDown,
            (7, [5, hi, lo] | [5, hi, lo, _, _]) => Self::DpiLock(u16::from_be_bytes([*hi, *lo])),
            (7, [6]) => Self::DpiCycleUp,
            (7, [7]) => Self::DpiCycleDown,
            (8, [code]) => Self::ProfileAction(*code),
            (12, [1]) => Self::BatteryIndicator,
            (16, [hi, lo, loops]) => Self::MacroI {
                macro_id: u16::from_be_bytes([*hi, *lo]),
                loops: *loops,
            },
            (17, [hi, lo]) => Self::MacroII(u16::from_be_bytes([*hi, *lo])),
            (18, [hi, lo]) => Self::MacroIII(u16::from_be_bytes([*hi, *lo])),
            _ => Self::Raw {
                function_id,
                data: data.to_vec(),
            },
        }
    }
}

/// A single recorded or scripted macro timeline step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MacroEvent {
    /// Keyboard HID key press (`0x02, key`).
    KeyDown(u8),
    /// Keyboard HID key release (`0x03, key`).
    KeyUp(u8),
    /// Keyboard modifier key press (`0x09, mod_bit`).
    ModifierDown(u8),
    /// Keyboard modifier key release (`0x0A, mod_bit`).
    ModifierUp(u8),
    /// Mouse button press (`0x01, button_code`, where `button_code != 0`).
    MouseDown(u8),
    /// Mouse button release (`0x01, 0x00`).
    MouseUp,
    /// Scroll wheel up tick (`0x10, 0x01`).
    ScrollUp,
    /// Scroll wheel down tick (`0x10, 0xFF`).
    ScrollDown,
    /// Delay in milliseconds (`0x20..=0x23` variable-length big-endian 1..4 bytes).
    DelayMs(u32),
}

/// Validates that `profile` is within `0..4`.
pub fn validate_profile(profile: u8) -> Result<u8, ProtocolError> {
    if profile < MAX_PROFILES {
        Ok(profile)
    } else {
        Err(ProtocolError::InvalidArgument(format!(
            "profile must be 0..={}, got {profile}",
            MAX_PROFILES - 1
        )))
    }
}

/// Validates a 0-based profile (`0..=3`) and encodes it to the 1-based wire value (`1..=4`).
fn wire_profile(profile: u8) -> Result<u8, ProtocolError> {
    validate_profile(profile).map(|p| p + 1)
}

/// Core 65-byte HID packet framer.
///
/// Layout:
/// - `buf[0] = REPORT_ID` (`0x00`)
/// - `buf[3] = target`
/// - `buf[4] = payload_len`
/// - `buf[5] = category`
/// - `buf[6] = opcode`
/// - `buf[7..]` = `payload`
#[must_use]
pub fn build_packet(
    target: u8,
    payload_len: u8,
    category: u8,
    opcode: u8,
    payload: &[u8],
) -> [u8; REPORT_LEN] {
    let mut buf = [0u8; REPORT_LEN];
    buf[0] = REPORT_ID;
    buf[3] = target;
    buf[4] = payload_len;
    buf[5] = category;
    buf[6] = opcode;
    let copy_len = payload.len().min(REPORT_LEN - 7);
    buf[7..7 + copy_len].copy_from_slice(&payload[..copy_len]);
    buf
}

/// Shared helper for profile-scoped 1-byte GET packets (`NewProtocol = 1`).
fn build_profile_get(target: u8, category: u8, opcode: u8, profile: u8) -> [u8; REPORT_LEN] {
    build_packet(target, 2, category, opcode | OP_GET_FLAG, &[profile])
}

/// Shared helper for profile-scoped 1-byte SET packets (`NewProtocol = 1`).
fn build_profile_set_u8(
    target: u8,
    category: u8,
    opcode: u8,
    profile: u8,
    value: u8,
) -> [u8; REPORT_LEN] {
    build_packet(target, 2, category, opcode, &[profile, value])
}

/// Parses a single `u8` at `resp[8]` for profile-scoped GET responses.
#[must_use]
pub const fn parse_profile_u8(resp: &[u8; REPORT_LEN]) -> u8 {
    resp[8]
}

/// Parses a boolean (`== 1`) at `resp[8]` for profile-scoped GET responses.
#[must_use]
pub const fn parse_profile_bool(resp: &[u8; REPORT_LEN]) -> bool {
    resp[8] == 1
}

// ---------------------------------------------------------------------------
// System / Identity / Battery / Profiles
// ---------------------------------------------------------------------------

/// Builds a `GET_BATTERY` request (`buf[3]=2, buf[4]=2, buf[5]=0, buf[6]=0x83`).
#[must_use]
pub fn build_get_battery() -> [u8; REPORT_LEN] {
    build_packet(
        TARGET_MOUSE,
        2,
        CAT_SYSTEM,
        OP_SYS_BATTERY | OP_GET_FLAG,
        &[],
    )
}

/// Parses a `GET_BATTERY` response (`is_charging = resp[7] == 1`, `percent = resp[8].min(100)`).
#[must_use]
pub fn parse_battery(resp: &[u8; REPORT_LEN]) -> BatteryStatus {
    BatteryStatus {
        is_charging: resp[7] == 1,
        percent: resp[8].min(100),
    }
}

/// Builds a `GET_FW_VERSION` request for `target_dev_id` (`0` = dongle AT405, `1` = dongle RF, `2` = mouse).
#[must_use]
pub fn build_get_firmware_version(target_dev_id: u8) -> [u8; REPORT_LEN] {
    build_packet(
        target_dev_id,
        16,
        CAT_SYSTEM,
        OP_SYS_FW_VERSION | OP_GET_FLAG,
        &[],
    )
}

/// Parses a `GET_FW_VERSION` response from `resp[7..11]`.
#[must_use]
pub const fn parse_firmware_version(resp: &[u8; REPORT_LEN]) -> FirmwareVersion {
    FirmwareVersion {
        bytes: [resp[7], resp[8], resp[9], resp[10]],
    }
}

/// Builds a `GET_DEVICE_PID` request to query the wireless mouse VID/PID connected to the 8K dongle.
#[must_use]
pub fn build_get_connected_device_ids() -> [u8; REPORT_LEN] {
    build_packet(
        TARGET_DONGLE_RF_MCU1,
        6,
        CAT_SYSTEM,
        OP_SYS_CONNECTED_PID | OP_GET_FLAG,
        &[2],
    )
}

/// Parses connected wireless device VID/PID from `resp[9..13]`.
#[must_use]
pub const fn parse_connected_device_ids(resp: &[u8; REPORT_LEN]) -> ConnectedDeviceIds {
    ConnectedDeviceIds {
        vid: u16::from_be_bytes([resp[9], resp[10]]),
        pid: u16::from_be_bytes([resp[11], resp[12]]),
    }
}

/// Builds a `GET_PROFILE` request (`buf[3]=2, buf[4]=1, buf[5]=0, buf[6]=0x85`).
#[must_use]
pub fn build_get_profile() -> [u8; REPORT_LEN] {
    build_packet(
        TARGET_MOUSE,
        1,
        CAT_SYSTEM,
        OP_SYS_PROFILE | OP_GET_FLAG,
        &[],
    )
}

/// Parses active profile index (`0..=3`) from 1-based wire value (`1..=4` or `0`) at `resp[7]`.
pub fn parse_profile(resp: &[u8; REPORT_LEN]) -> Result<u8, ProtocolError> {
    match resp[7] {
        0 => Ok(0),
        1..=MAX_PROFILES => Ok(resp[7] - 1),
        other => Err(ProtocolError::InvalidResponse {
            context: "profile",
            detail: format!("profile wire index {other} out of range 0..={MAX_PROFILES}"),
        }),
    }
}

/// Builds a `SET_PROFILE` request (`buf[3]=2, buf[4]=1, buf[5]=0, buf[6]=0x05, buf[7]=profile+1`).
pub fn build_set_profile(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_packet(
        TARGET_MOUSE,
        1,
        CAT_SYSTEM,
        OP_SYS_PROFILE,
        &[p],
    ))
}

/// Builds a `RESET_PROFILE` request (`buf[3]=2, buf[4]=1, buf[5]=0, buf[6]=0x0D, buf[7]=profile+1`).
pub fn build_reset_profile(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_packet(
        TARGET_MOUSE,
        1,
        CAT_SYSTEM,
        OP_SYS_RESET_PROFILE,
        &[p],
    ))
}

/// Builds a `FACTORY_RESET` request (`buf[3]=2, buf[4]=2, buf[5]=0, buf[6]=0x00, buf[7]=0xC0, buf[8]=1`).
#[must_use]
pub fn build_factory_reset() -> [u8; REPORT_LEN] {
    build_packet(
        TARGET_MOUSE,
        2,
        CAT_SYSTEM,
        OP_SYS_FACTORY_RESET,
        &[0xC0, 1],
    )
}

/// Builds a `GET_SLEEP_TIME` request (`buf[3]=2, buf[4]=3, buf[5]=0, buf[6]=0x87, buf[7]=profile+1`).
pub fn build_get_sleep_time(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_packet(
        TARGET_MOUSE,
        3,
        CAT_SYSTEM,
        OP_SYS_SLEEP_TIME | OP_GET_FLAG,
        &[p],
    ))
}

/// Parses sleep timeout in seconds (`0xFFFF` = disabled) from `resp[8..10]`.
#[must_use]
pub const fn parse_sleep_time(resp: &[u8; REPORT_LEN]) -> u16 {
    u16::from_be_bytes([resp[8], resp[9]])
}

/// Builds a `SET_SLEEP_TIME` request (`buf[3]=2, buf[4]=3, buf[5]=0, buf[6]=0x07, buf[7]=profile+1, buf[8..10]=secs`).
pub fn build_set_sleep_time(profile: u8, secs: u16) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    let [hi, lo] = secs.to_be_bytes();
    Ok(build_packet(
        TARGET_MOUSE,
        3,
        CAT_SYSTEM,
        OP_SYS_SLEEP_TIME,
        &[p, hi, lo],
    ))
}

/// Builds a `GET_DEBOUNCE_TIME` request.
pub fn build_get_debounce_time(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_SYSTEM,
        OP_SYS_DEBOUNCE,
        p,
    ))
}

/// Builds a `SET_DEBOUNCE_TIME` request (`ms` in milliseconds).
pub fn build_set_debounce_time(profile: u8, ms: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_SYSTEM,
        OP_SYS_DEBOUNCE,
        p,
        ms,
    ))
}

/// Builds a `SET_PAIR_STATUS` request (`buf[3]=1, buf[4]=1, buf[5]=0, buf[6]=0x0C, buf[7]=status`).
#[must_use]
pub fn build_set_pair_status(status: u8) -> [u8; REPORT_LEN] {
    build_packet(
        TARGET_DONGLE_RF_MCU1,
        1,
        CAT_SYSTEM,
        OP_SYS_PAIR_STATUS,
        &[status],
    )
}

/// Builds a `GET_PAIR_STATUS` request (`buf[3]=1, buf[4]=0, buf[5]=0, buf[6]=0x8C`).
#[must_use]
pub fn build_get_pair_status() -> [u8; REPORT_LEN] {
    build_packet(
        TARGET_DONGLE_RF_MCU1,
        0,
        CAT_SYSTEM,
        OP_SYS_PAIR_STATUS | OP_GET_FLAG,
        &[],
    )
}

/// Parses pairing status byte from `resp[7]`.
#[must_use]
pub const fn parse_pair_status(resp: &[u8; REPORT_LEN]) -> u8 {
    resp[7]
}

// ---------------------------------------------------------------------------
// Performance / DPI / Sensor Flags / Dongle LED
// ---------------------------------------------------------------------------

/// Builds a `GET_POLLING_RATE` request.
pub fn build_get_polling_rate(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_POLLING_RATE,
        p,
    ))
}

/// Builds a `SET_POLLING_RATE` request.
pub fn build_set_polling_rate(
    profile: u8,
    rate: PollingRate,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_POLLING_RATE,
        p,
        rate.to_wire_code(),
    ))
}

/// Parses a `GET_POLLING_RATE` response from `resp[8]`.
pub fn parse_polling_rate(resp: &[u8; REPORT_LEN]) -> Result<PollingRate, ProtocolError> {
    PollingRate::from_wire_code(resp[8])
}

/// Builds a `GET_ACTIVE_DPI_STAGE` request.
pub fn build_get_active_dpi_stage(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_ACTIVE_DPI,
        p,
    ))
}

/// Builds a `SET_ACTIVE_DPI_STAGE` request (`stage` in `0..MAX_DPI_STAGES`, wire-encoded as `stage + 1`).
pub fn build_set_active_dpi_stage(
    profile: u8,
    stage: u8,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    if usize::from(stage) >= MAX_DPI_STAGES {
        return Err(ProtocolError::InvalidArgument(format!(
            "DPI stage index must be 0..{MAX_DPI_STAGES}, got {stage}"
        )));
    }
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_ACTIVE_DPI,
        p,
        stage + 1,
    ))
}

/// Parses the active DPI stage index (`0..MAX_DPI_STAGES`) from 1-based wire value (`1..=6` or `0`) at `resp[8]`.
pub fn parse_active_dpi_stage(resp: &[u8; REPORT_LEN]) -> Result<u8, ProtocolError> {
    const MAX_STAGE_WIRE: u8 = MAX_DPI_STAGES as u8;
    match resp[8] {
        0 => Ok(0),
        1..=MAX_STAGE_WIRE => Ok(resp[8] - 1),
        other => Err(ProtocolError::InvalidResponse {
            context: "active_dpi_stage",
            detail: format!(
                "active DPI stage wire index {other} out of range 0..={MAX_STAGE_WIRE}"
            ),
        }),
    }
}

/// Builds a `GET_DPI_STAGES` request (`buf[3]=2, buf[4]=10, buf[5]=1, buf[6]=0x81, buf[7]=profile+1, buf[8]=6`).
pub fn build_get_dpi_stages(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_packet(
        TARGET_MOUSE,
        10,
        CAT_PERFORMANCE,
        OP_PERF_DPI_STAGES | OP_GET_FLAG,
        &[p, MAX_DPI_STAGES as u8],
    ))
}

/// Parses `(x, y)` DPI pairs from `GET_DPI_STAGES` response (`resp[8]` count, `resp[9..]`).
#[must_use]
pub fn parse_dpi_stages(resp: &[u8; REPORT_LEN]) -> Vec<(u16, u16)> {
    let count = usize::from(resp[8]).min(MAX_DPI_STAGES);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = 9 + 4 * i;
        let x = u16::from_be_bytes([resp[base], resp[base + 1]]);
        let y = u16::from_be_bytes([resp[base + 2], resp[base + 3]]);
        out.push((x, y));
    }
    out
}

/// Builds a `SET_DPI_STAGES` request (`buf[4] = 26 = 2 + MAX_DPI_STAGES * 4`, zero-padded).
pub fn build_set_dpi_stages(
    profile: u8,
    stages: &[DpiStage],
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    if stages.is_empty() || stages.len() > MAX_DPI_STAGES {
        return Err(ProtocolError::InvalidArgument(format!(
            "DPI stages count must be 1..={MAX_DPI_STAGES}, got {}",
            stages.len()
        )));
    }

    let mut payload = Vec::with_capacity(2 + stages.len() * 4);
    payload.push(p);
    payload.push(stages.len() as u8);
    for stage in stages {
        payload.extend_from_slice(&stage.x.to_be_bytes());
        payload.extend_from_slice(&stage.y.to_be_bytes());
    }

    Ok(build_packet(
        TARGET_MOUSE,
        (2 + MAX_DPI_STAGES * 4) as u8,
        CAT_PERFORMANCE,
        OP_PERF_DPI_STAGES,
        &payload,
    ))
}

/// Builds a `GET_DPI_COLORS` request (`buf[3]=2, buf[4]=19, buf[5]=2, buf[6]=0x81, buf[7]=profile+1`).
pub fn build_get_dpi_colors(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_packet(
        TARGET_MOUSE,
        19,
        CAT_LIGHTING,
        OP_LIGHT_DPI_COLORS | OP_GET_FLAG,
        &[p],
    ))
}

/// Parses 6 RGB color triplets `[R, G, B]` from `resp[8..26]`.
#[must_use]
pub fn parse_dpi_colors(resp: &[u8; REPORT_LEN]) -> [[u8; 3]; MAX_DPI_STAGES] {
    let mut colors = [[0u8; 3]; MAX_DPI_STAGES];
    for (i, slot) in colors.iter_mut().enumerate() {
        let base = 8 + 3 * i;
        *slot = [resp[base], resp[base + 1], resp[base + 2]];
    }
    colors
}

/// Builds a `SET_DPI_COLORS` request (`buf[3]=2, buf[4]=19, buf[5]=2, buf[6]=0x01, buf[7]=profile+1`).
pub fn build_set_dpi_colors(
    profile: u8,
    colors: &[[u8; 3]],
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    if colors.len() > MAX_DPI_STAGES {
        return Err(ProtocolError::InvalidArgument(format!(
            "DPI colors count must be <= {MAX_DPI_STAGES}, got {}",
            colors.len()
        )));
    }
    let mut payload = Vec::with_capacity(1 + MAX_DPI_STAGES * 3);
    payload.push(p);
    for i in 0..MAX_DPI_STAGES {
        let rgb = colors.get(i).copied().unwrap_or([0, 0, 0]);
        payload.extend_from_slice(&rgb);
    }
    Ok(build_packet(
        TARGET_MOUSE,
        19,
        CAT_LIGHTING,
        OP_LIGHT_DPI_COLORS,
        &payload,
    ))
}

/// Builds a `GET_DPI_XY_INDEPENDENT` request (`op = 0x8D`).
pub fn build_get_dpi_xy_independent(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_DPI_XY_INDEP,
        p,
    ))
}

/// Builds a `SET_DPI_XY_INDEPENDENT` request (`op = 0x0D`).
pub fn build_set_dpi_xy_independent(
    profile: u8,
    enabled: bool,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_DPI_XY_INDEP,
        p,
        u8::from(enabled),
    ))
}

/// Builds a `GET_LOD` request (`op = 0x88`).
pub fn build_get_lod(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_LOD,
        p,
    ))
}

/// Builds a `SET_LOD` request (`op = 0x08`).
pub fn build_set_lod(profile: u8, lod: Lod) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_LOD,
        p,
        lod.to_wire_code(),
    ))
}

/// Parses a `GET_LOD` response from `resp[8]`.
pub fn parse_lod(resp: &[u8; REPORT_LEN]) -> Result<Lod, ProtocolError> {
    Lod::from_wire_code(resp[8])
}

/// Builds a `GET_ANGLE_SNAP` request (`op = 0x84`).
pub fn build_get_angle_snap(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_ANGLE_SNAP,
        p,
    ))
}

/// Builds a `SET_ANGLE_SNAP` request (`op = 0x04`).
pub fn build_set_angle_snap(profile: u8, enabled: bool) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_ANGLE_SNAP,
        p,
        u8::from(enabled),
    ))
}

/// Builds a `GET_MOTION_SYNC` request (`op = 0x89`).
pub fn build_get_motion_sync(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_MOTION_SYNC,
        p,
    ))
}

/// Builds a `SET_MOTION_SYNC` request (`op = 0x09`).
pub fn build_set_motion_sync(
    profile: u8,
    enabled: bool,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_MOTION_SYNC,
        p,
        u8::from(enabled),
    ))
}

/// Builds a `GET_RIPPLE_CONTROL` request (`op = 0x8A`).
pub fn build_get_ripple_control(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_RIPPLE_CONTROL,
        p,
    ))
}

/// Builds a `SET_RIPPLE_CONTROL` request (`op = 0x0A`).
pub fn build_set_ripple_control(
    profile: u8,
    enabled: bool,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_RIPPLE_CONTROL,
        p,
        u8::from(enabled),
    ))
}

/// Builds a `GET_SENSOR_MOVE_WAKEUP` request (`op = 0x91`).
pub fn build_get_sensor_move_wakeup(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_SENSOR_WAKEUP,
        p,
    ))
}

/// Builds a `SET_SENSOR_MOVE_WAKEUP` request (`op = 0x11`).
pub fn build_set_sensor_move_wakeup(
    profile: u8,
    enabled: bool,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_SENSOR_WAKEUP,
        p,
        u8::from(enabled),
    ))
}

/// Builds a `GET_TRACKING_MODE` request (`op = 0x93`).
pub fn build_get_tracking_mode(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_TRACKING_MODE,
        p,
    ))
}

/// Builds a `SET_TRACKING_MODE` request (`op = 0x13`).
pub fn build_set_tracking_mode(profile: u8, mode: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_MOUSE,
        CAT_PERFORMANCE,
        OP_PERF_TRACKING_MODE,
        p,
        mode,
    ))
}

/// Builds a `GET_DONGLE_LED` request (`target=0, cat=2, op=0x84`).
pub fn build_get_dongle_led(profile: u8) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_get(
        TARGET_DONGLE_MCU0,
        CAT_LIGHTING,
        OP_LIGHT_DONGLE_LED,
        p,
    ))
}

/// Builds a `SET_DONGLE_LED` request (`target=0, cat=2, op=0x04`).
pub fn build_set_dongle_led(profile: u8, enabled: bool) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_profile_set_u8(
        TARGET_DONGLE_MCU0,
        CAT_LIGHTING,
        OP_LIGHT_DONGLE_LED,
        p,
        u8::from(enabled),
    ))
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// Builds a `GET_BUTTON` request (`buf[3]=2, buf[4]=15, buf[5]=3, buf[6]=0x80`).
pub fn build_get_button(profile: u8, button: ButtonId) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    Ok(build_packet(
        TARGET_MOUSE,
        15,
        CAT_BUTTONS,
        OP_BTN_MAPPING | OP_GET_FLAG,
        &[p, button.as_u8(), 0, 0xFF, 10],
    ))
}

/// Builds a `SET_BUTTON` request (`buf[3]=2, buf[4]=5+len, buf[5]=3, buf[6]=0x00`).
pub fn build_set_button(
    profile: u8,
    button: ButtonId,
    action: &ButtonAction,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    let p = wire_profile(profile)?;
    let (func_id, data) = action.to_wire();
    let max_data = REPORT_LEN - 12;
    if data.len() > max_data {
        return Err(ProtocolError::InvalidArgument(format!(
            "button action payload length {} exceeds max {max_data}",
            data.len()
        )));
    }

    let mut payload = Vec::with_capacity(5 + data.len());
    payload.push(p);
    payload.push(button.as_u8());
    payload.push(0);
    payload.push(func_id);
    payload.push(data.len() as u8);
    payload.extend_from_slice(&data);

    Ok(build_packet(
        TARGET_MOUSE,
        payload.len() as u8,
        CAT_BUTTONS,
        OP_BTN_MAPPING,
        &payload,
    ))
}

/// Parses a `GET_BUTTON` response (`func_id = resp[10], len = resp[11], data = resp[12..12+len]`).
pub fn parse_button_action(resp: &[u8; REPORT_LEN]) -> Result<ButtonAction, ProtocolError> {
    let func_id = resp[10];
    if func_id == 0xFF {
        return Ok(ButtonAction::Disabled);
    }
    let len = usize::from(resp[11]);
    let end = 12 + len;
    if end > REPORT_LEN {
        return Err(ProtocolError::InvalidResponse {
            context: "button_action",
            detail: format!("button payload length {len} overflows 65-byte report"),
        });
    }
    Ok(ButtonAction::from_wire(func_id, &resp[12..end]))
}

// ---------------------------------------------------------------------------
// Macros
// ---------------------------------------------------------------------------

/// Encodes a slice of `MacroEvent`s into the AttackShark R6 binary macro stream
/// (`0x01, 0x02, 0x03, 0x09, 0x0A, 0x10, 0x20..=0x23`).
#[must_use]
pub fn encode_macro_events(events: &[MacroEvent]) -> Vec<u8> {
    let mut out = Vec::with_capacity(events.len() * 3);
    for event in events {
        match *event {
            MacroEvent::MouseDown(btn) => out.extend_from_slice(&[0x01, btn]),
            MacroEvent::MouseUp => out.extend_from_slice(&[0x01, 0x00]),
            MacroEvent::KeyDown(key) => out.extend_from_slice(&[0x02, key]),
            MacroEvent::KeyUp(key) => out.extend_from_slice(&[0x03, key]),
            MacroEvent::ModifierDown(mods) => out.extend_from_slice(&[0x09, mods]),
            MacroEvent::ModifierUp(mods) => out.extend_from_slice(&[0x0A, mods]),
            MacroEvent::ScrollUp => out.extend_from_slice(&[0x10, 0x01]),
            MacroEvent::ScrollDown => out.extend_from_slice(&[0x10, 0xFF]),
            MacroEvent::DelayMs(ms) => {
                let be = ms.to_be_bytes();
                if ms <= 0xFF {
                    out.extend_from_slice(&[0x20, be[3]]);
                } else if ms <= 0xFFFF {
                    out.extend_from_slice(&[0x21, be[2], be[3]]);
                } else if ms <= 0x00FF_FFFF {
                    out.extend_from_slice(&[0x22, be[1], be[2], be[3]]);
                } else {
                    out.extend_from_slice(&[0x23, be[0], be[1], be[2], be[3]]);
                }
            }
        }
    }
    out
}

/// Decodes a binary macro stream back into `Vec<MacroEvent>`.
pub fn decode_macro_events(data: &[u8]) -> Result<Vec<MacroEvent>, ProtocolError> {
    let mut events = Vec::new();
    let mut idx = 0usize;

    while idx < data.len() {
        let tag = data[idx];
        let remaining = data.len() - idx;
        match tag {
            0x01 => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                let btn = data[idx + 1];
                if btn == 0 {
                    events.push(MacroEvent::MouseUp);
                } else {
                    events.push(MacroEvent::MouseDown(btn));
                }
                idx += 2;
            }
            0x02 => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                events.push(MacroEvent::KeyDown(data[idx + 1]));
                idx += 2;
            }
            0x03 => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                events.push(MacroEvent::KeyUp(data[idx + 1]));
                idx += 2;
            }
            0x09 => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                events.push(MacroEvent::ModifierDown(data[idx + 1]));
                idx += 2;
            }
            0x0A => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                events.push(MacroEvent::ModifierUp(data[idx + 1]));
                idx += 2;
            }
            0x10 => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                match data[idx + 1] {
                    0x01 => events.push(MacroEvent::ScrollUp),
                    0xFF => events.push(MacroEvent::ScrollDown),
                    other => {
                        return Err(ProtocolError::InvalidResponse {
                            context: "macro_scroll",
                            detail: format!("unknown scroll direction byte 0x{other:02X} at {idx}"),
                        });
                    }
                }
                idx += 2;
            }
            0x20 => {
                if remaining < 2 {
                    return Err(truncated_macro_err(idx, tag));
                }
                events.push(MacroEvent::DelayMs(u32::from(data[idx + 1])));
                idx += 2;
            }
            0x21 => {
                if remaining < 3 {
                    return Err(truncated_macro_err(idx, tag));
                }
                let ms = u32::from(u16::from_be_bytes([data[idx + 1], data[idx + 2]]));
                events.push(MacroEvent::DelayMs(ms));
                idx += 3;
            }
            0x22 => {
                if remaining < 4 {
                    return Err(truncated_macro_err(idx, tag));
                }
                let ms = u32::from_be_bytes([0, data[idx + 1], data[idx + 2], data[idx + 3]]);
                events.push(MacroEvent::DelayMs(ms));
                idx += 4;
            }
            0x23 => {
                if remaining < 5 {
                    return Err(truncated_macro_err(idx, tag));
                }
                let ms = u32::from_be_bytes([
                    data[idx + 1],
                    data[idx + 2],
                    data[idx + 3],
                    data[idx + 4],
                ]);
                events.push(MacroEvent::DelayMs(ms));
                idx += 5;
            }
            other => {
                return Err(ProtocolError::InvalidResponse {
                    context: "macro_events",
                    detail: format!("unknown macro event opcode 0x{other:02X} at offset {idx}"),
                });
            }
        }
    }

    Ok(events)
}

fn truncated_macro_err(offset: usize, tag: u8) -> ProtocolError {
    ProtocolError::InvalidResponse {
        context: "macro_events",
        detail: format!("truncated macro event 0x{tag:02X} at offset {offset}"),
    }
}

/// Builds an `AllocateMacroDataSize` request (`buf[3]=2, buf[4]=6, buf[5]=4, buf[6]=0x01`).
#[must_use]
pub fn build_allocate_macro_data_size(macro_id: u16, total_size: u32) -> [u8; REPORT_LEN] {
    let [id_hi, id_lo] = macro_id.to_be_bytes();
    let [s0, s1, s2, s3] = total_size.to_be_bytes();
    build_packet(
        TARGET_MOUSE,
        6,
        CAT_MACROS,
        OP_MACRO_ALLOC_OR_SIZE,
        &[id_hi, id_lo, s0, s1, s2, s3],
    )
}

/// Builds a `SetMacroData` chunk request (up to 51 bytes per chunk).
pub fn build_set_macro_data(
    macro_id: u16,
    offset: u32,
    chunk: &[u8],
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    if chunk.len() > MACRO_SET_CHUNK_MAX {
        return Err(ProtocolError::InvalidArgument(format!(
            "macro upload chunk length {} exceeds max {MACRO_SET_CHUNK_MAX}",
            chunk.len()
        )));
    }
    let [id_hi, id_lo] = macro_id.to_be_bytes();
    let [o0, o1, o2, o3] = offset.to_be_bytes();
    let len_u8 = chunk.len() as u8;
    let mut payload = Vec::with_capacity(7 + chunk.len());
    payload.extend_from_slice(&[id_hi, id_lo, o0, o1, o2, o3, len_u8]);
    payload.extend_from_slice(chunk);

    Ok(build_packet(
        TARGET_MOUSE,
        7 + len_u8,
        CAT_MACROS,
        OP_MACRO_DATA,
        &payload,
    ))
}

/// Builds a `GetMacroDataSize` request (`buf[3]=2, buf[4]=6, buf[5]=4, buf[6]=0x81`).
#[must_use]
pub fn build_get_macro_data_size(macro_id: u16) -> [u8; REPORT_LEN] {
    let [id_hi, id_lo] = macro_id.to_be_bytes();
    build_packet(
        TARGET_MOUSE,
        6,
        CAT_MACROS,
        OP_MACRO_ALLOC_OR_SIZE | OP_GET_FLAG,
        &[id_hi, id_lo],
    )
}

/// Builds a `GetExistMacroInfo` probe request for `macro_id` (`1..=29`).
#[must_use]
pub fn build_get_exist_macro_info(macro_id: u16) -> [u8; REPORT_LEN] {
    build_get_macro_data_size(macro_id)
}

/// Parses the 32-bit big-endian macro size from `GetMacroDataSize` / `GetExistMacroInfo` (`resp[9..13]`).
#[must_use]
pub const fn parse_macro_data_size(resp: &[u8; REPORT_LEN]) -> u32 {
    u32::from_be_bytes([resp[9], resp[10], resp[11], resp[12]])
}

/// Builds a `GetMacroData` chunk request (up to 51 bytes, typically `<= 50`).
pub fn build_get_macro_data(
    macro_id: u16,
    offset: u32,
    len: u8,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    if usize::from(len) > MACRO_SET_CHUNK_MAX {
        return Err(ProtocolError::InvalidArgument(format!(
            "macro read chunk length {len} exceeds max {MACRO_SET_CHUNK_MAX}"
        )));
    }
    let [id_hi, id_lo] = macro_id.to_be_bytes();
    let [o0, o1, o2, o3] = offset.to_be_bytes();
    Ok(build_packet(
        TARGET_MOUSE,
        7 + len,
        CAT_MACROS,
        OP_MACRO_DATA | OP_GET_FLAG,
        &[id_hi, id_lo, o0, o1, o2, o3, len],
    ))
}

/// Parses a `GetMacroData` response chunk of `expected_len` bytes starting at `resp[14..]`.
pub fn parse_macro_data_chunk(
    resp: &[u8; REPORT_LEN],
    expected_len: usize,
) -> Result<&[u8], ProtocolError> {
    let end = 14 + expected_len;
    if end > REPORT_LEN {
        return Err(ProtocolError::InvalidResponse {
            context: "macro_data",
            detail: format!("requested chunk length {expected_len} overflows 65-byte report"),
        });
    }
    Ok(&resp[14..end])
}

/// Builds a `DeleteMacro` request (`buf[3]=2, buf[4]=2, buf[5]=4, buf[6]=0x02`).
#[must_use]
pub fn build_delete_macro(macro_id: u16) -> [u8; REPORT_LEN] {
    let [id_hi, id_lo] = macro_id.to_be_bytes();
    build_packet(
        TARGET_MOUSE,
        2,
        CAT_MACROS,
        OP_MACRO_DELETE,
        &[id_hi, id_lo],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_framing_basics() {
        let pkt = build_get_battery();
        assert_eq!(pkt[0], 0x00);
        assert_eq!(pkt[3], 2);
        assert_eq!(pkt[4], 2);
        assert_eq!(pkt[5], 0);
        assert_eq!(pkt[6], 0x83);

        let fw_mouse = build_get_firmware_version(TARGET_MOUSE);
        assert_eq!(
            (fw_mouse[3], fw_mouse[4], fw_mouse[5], fw_mouse[6]),
            (2, 16, 0, 0x81)
        );

        let fw_dongle = build_get_firmware_version(TARGET_DONGLE_MCU0);
        assert_eq!(
            (fw_dongle[3], fw_dongle[4], fw_dongle[5], fw_dongle[6]),
            (0, 16, 0, 0x81)
        );

        let pid_pkt = build_get_connected_device_ids();
        assert_eq!(
            (pid_pkt[3], pid_pkt[4], pid_pkt[5], pid_pkt[6], pid_pkt[7]),
            (1, 6, 0, 0x8B, 2)
        );
    }

    #[test]
    fn battery_and_firmware_and_connected_ids_parsing() {
        let mut resp = [0u8; REPORT_LEN];
        resp[7] = 1;
        resp[8] = 140; // clamps to 100
        let bat = parse_battery(&resp);
        assert!(bat.is_charging);
        assert_eq!(bat.percent, 100);

        resp[7..11].copy_from_slice(&[0, 0, 3, 1]);
        let fw = parse_firmware_version(&resp);
        assert_eq!(fw.format_short(), "0.0.3.1");
        assert_eq!(fw.format_padded(), "00.00.03.01");

        resp[9..13].copy_from_slice(&[0x37, 0x3E, 0x00, 0x21]);
        let ids = parse_connected_device_ids(&resp);
        assert_eq!(ids.vid, 0x373E);
        assert_eq!(ids.pid, 0x0021);
    }

    #[test]
    fn polling_rate_1000hz_read_alias_and_write_code() {
        assert_eq!(PollingRate::from_wire_code(1).unwrap(), PollingRate::Hz1000);
        assert_eq!(
            PollingRate::from_wire_code(16).unwrap(),
            PollingRate::Hz1000
        );
        assert_eq!(PollingRate::Hz1000.to_wire_code(), 1);
        assert_eq!(PollingRate::Hz8000.to_wire_code(), 128);
        assert_eq!(
            PollingRate::from_wire_code(128).unwrap(),
            PollingRate::Hz8000
        );
        assert!(PollingRate::from_wire_code(0x99).is_err());
    }

    #[test]
    fn profile_reset_and_factory_reset_packets() {
        let get_p = build_get_profile();
        assert_eq!((get_p[3], get_p[4], get_p[5], get_p[6]), (2, 1, 0, 0x85));

        let set_p = build_set_profile(2).unwrap();
        assert_eq!(
            (set_p[3], set_p[4], set_p[5], set_p[6], set_p[7]),
            (2, 1, 0, 0x05, 3)
        );
        assert_eq!(parse_profile(&set_p).unwrap(), 2);

        let mut zero_p = [0u8; REPORT_LEN];
        assert_eq!(parse_profile(&zero_p).unwrap(), 0);
        zero_p[7] = 1;
        assert_eq!(parse_profile(&zero_p).unwrap(), 0);
        zero_p[7] = 4;
        assert_eq!(parse_profile(&zero_p).unwrap(), 3);
        zero_p[7] = 5;
        assert!(parse_profile(&zero_p).is_err());

        let reset_p = build_reset_profile(1).unwrap();
        assert_eq!(
            (reset_p[3], reset_p[4], reset_p[5], reset_p[6], reset_p[7]),
            (2, 1, 0, 0x0D, 2)
        );

        let factory = build_factory_reset();
        assert_eq!(
            (
                factory[3], factory[4], factory[5], factory[6], factory[7], factory[8]
            ),
            (2, 2, 0, 0x00, 0xC0, 1)
        );

        assert!(build_set_profile(4).is_err());
    }

    #[test]
    fn dpi_stages_and_colors_roundtrip() {
        let stages = vec![
            DpiStage {
                x: 400,
                y: 400,
                color: [255, 0, 0],
            },
            DpiStage {
                x: 800,
                y: 1200,
                color: [0, 255, 0],
            },
            DpiStage {
                x: 30000,
                y: 30000,
                color: [0, 0, 255],
            },
        ];

        let pkt = build_set_dpi_stages(1, &stages).unwrap();
        assert_eq!(pkt[3], 2);
        assert_eq!(pkt[4], 26); // 2 + MAX_DPI_STAGES * 4
        assert_eq!(pkt[5], 1);
        assert_eq!(pkt[6], 0x01);
        assert_eq!(pkt[7], 2); // profile 1 -> wire 2
        assert_eq!(pkt[8], 3);
        assert_eq!(pkt[21..33], [0u8; 12]);

        // Simulate GET response echoing pkt[8..21] back at resp[8..21].
        let parsed = parse_dpi_stages(&pkt);
        assert_eq!(parsed, vec![(400, 400), (800, 1200), (30000, 30000)]);

        let get_stages = build_get_dpi_stages(3).unwrap();
        assert_eq!((get_stages[7], get_stages[8]), (4, 6));

        let active_get = build_get_active_dpi_stage(1).unwrap();
        assert_eq!((active_get[5], active_get[6], active_get[7]), (1, 0x82, 2));

        let active_set_0 = build_set_active_dpi_stage(1, 0).unwrap();
        assert_eq!(
            (
                active_set_0[5],
                active_set_0[6],
                active_set_0[7],
                active_set_0[8]
            ),
            (1, 0x02, 2, 1)
        );
        assert_eq!(parse_active_dpi_stage(&active_set_0).unwrap(), 0);

        let active_set_5 = build_set_active_dpi_stage(3, 5).unwrap();
        assert_eq!((active_set_5[7], active_set_5[8]), (4, 6));
        assert_eq!(parse_active_dpi_stage(&active_set_5).unwrap(), 5);

        let mut active_resp = [0u8; REPORT_LEN];
        assert_eq!(parse_active_dpi_stage(&active_resp).unwrap(), 0);
        active_resp[8] = 7;
        assert!(parse_active_dpi_stage(&active_resp).is_err());

        let colors: Vec<[u8; 3]> = stages.iter().map(|s| s.color).collect();
        let color_pkt = build_set_dpi_colors(1, &colors).unwrap();
        assert_eq!(
            (
                color_pkt[3],
                color_pkt[4],
                color_pkt[5],
                color_pkt[6],
                color_pkt[7]
            ),
            (2, 19, 2, 0x01, 2)
        );
        let parsed_colors = parse_dpi_colors(&color_pkt);
        assert_eq!(parsed_colors[0], [255, 0, 0]);
        assert_eq!(parsed_colors[1], [0, 255, 0]);
        assert_eq!(parsed_colors[2], [0, 0, 255]);
        assert_eq!(parsed_colors[3], [0, 0, 0]);
    }

    #[test]
    fn sleep_debounce_lod_sensor_flags_and_dongle_led() {
        let sleep_set = build_set_sleep_time(0, SLEEP_TIME_DISABLED).unwrap();
        assert_eq!(
            (
                sleep_set[3],
                sleep_set[4],
                sleep_set[5],
                sleep_set[6],
                sleep_set[7],
                sleep_set[8],
                sleep_set[9]
            ),
            (2, 3, 0, 0x07, 1, 0xFF, 0xFF)
        );
        assert_eq!(parse_sleep_time(&sleep_set), 0xFFFF);

        let sleep_get = build_get_sleep_time(2).unwrap();
        assert_eq!((sleep_get[6], sleep_get[7]), (0x87, 3));

        let debounce_set = build_set_debounce_time(3, 6).unwrap();
        assert_eq!(
            (debounce_set[6], debounce_set[7], debounce_set[8]),
            (0x08, 4, 6)
        );

        let lod_set = build_set_lod(0, Lod::Mm0_7).unwrap();
        assert_eq!(
            (
                lod_set[3], lod_set[4], lod_set[5], lod_set[6], lod_set[7], lod_set[8]
            ),
            (2, 2, 1, 0x08, 1, 0x87)
        );
        assert_eq!(parse_lod(&lod_set).unwrap(), Lod::Mm0_7);

        let led_set = build_set_dongle_led(2, true).unwrap();
        assert_eq!(
            (
                led_set[3], led_set[4], led_set[5], led_set[6], led_set[7], led_set[8]
            ),
            (0, 2, 2, 0x04, 3, 1)
        );
        assert!(parse_profile_bool(&led_set));

        let wake = build_set_sensor_move_wakeup(0, true).unwrap();
        assert_eq!((wake[5], wake[6], wake[7], wake[8]), (1, 0x11, 1, 1));
        let track = build_set_tracking_mode(0, 2).unwrap();
        assert_eq!((track[5], track[6], track[7], track[8]), (1, 0x13, 1, 2));
    }

    #[test]
    fn button_action_roundtrips() {
        assert_eq!(
            ButtonId::R6_SUPPORTED,
            [
                ButtonId::Left,
                ButtonId::Right,
                ButtonId::Middle,
                ButtonId::Backward,
                ButtonId::Forward,
                ButtonId::DpiLoopUp,
            ]
        );

        let get_btn = build_get_button(2, ButtonId::DpiLoopUp).unwrap();
        assert_eq!(
            (
                get_btn[3],
                get_btn[4],
                get_btn[5],
                get_btn[6],
                get_btn[7],
                get_btn[8],
                get_btn[9],
                get_btn[10],
                get_btn[11]
            ),
            (2, 15, 3, 0x80, 3, ButtonId::DpiLoopUp.as_u8(), 0, 0xFF, 10)
        );

        let mut blank_slot = [0u8; REPORT_LEN];
        blank_slot[10] = 0xFF;
        blank_slot[11] = 0xFF;
        assert_eq!(
            parse_button_action(&blank_slot).unwrap(),
            ButtonAction::Disabled
        );

        let actions = vec![
            ButtonAction::Disabled,
            ButtonAction::MouseButton(1),
            ButtonAction::FireClick {
                button: 1,
                count: 3,
                delay_ms: 120,
            },
            ButtonAction::KeyboardCombo {
                modifiers: 0x01,
                hid_key: 0x06,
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
                macro_id: 5,
                loops: 2,
            },
            ButtonAction::MacroII(7),
            ButtonAction::MacroIII(12),
            ButtonAction::Raw {
                function_id: 0x44,
                data: vec![0xAA, 0xBB],
            },
        ];

        for action in actions {
            let pkt = build_set_button(2, ButtonId::Forward, &action).unwrap();
            assert_eq!(pkt[3], 2);
            assert_eq!(pkt[5], 3);
            assert_eq!(pkt[6], 0x00);
            assert_eq!(pkt[7], 3);
            assert_eq!(pkt[8], ButtonId::Forward.as_u8());
            assert_eq!(pkt[9], 0);
            let decoded = parse_button_action(&pkt).unwrap();
            assert_eq!(decoded, action);
        }
    }

    #[test]
    fn macro_events_roundtrip_including_all_delay_widths() {
        let events = vec![
            MacroEvent::ModifierDown(0x01),
            MacroEvent::KeyDown(0x04),
            MacroEvent::DelayMs(0),
            MacroEvent::DelayMs(255),
            MacroEvent::KeyUp(0x04),
            MacroEvent::ModifierUp(0x01),
            MacroEvent::DelayMs(256),
            MacroEvent::DelayMs(65_535),
            MacroEvent::MouseDown(1),
            MacroEvent::DelayMs(65_536),
            MacroEvent::DelayMs(16_777_215),
            MacroEvent::MouseUp,
            MacroEvent::ScrollUp,
            MacroEvent::ScrollDown,
            MacroEvent::DelayMs(16_777_216),
            MacroEvent::DelayMs(0x1234_5678),
        ];

        let bytes = encode_macro_events(&events);
        // Verify variable delay byte lengths: 1..4 bytes payload.
        assert!(bytes.windows(2).any(|w| w == [0x20, 0xFF]));
        assert!(bytes.windows(3).any(|w| w == [0x21, 0xFF, 0xFF]));
        assert!(bytes.windows(4).any(|w| w == [0x22, 0xFF, 0xFF, 0xFF]));
        assert!(
            bytes
                .windows(5)
                .any(|w| w == [0x23, 0x12, 0x34, 0x56, 0x78])
        );

        let decoded = decode_macro_events(&bytes).unwrap();
        assert_eq!(decoded, events);
    }

    #[test]
    fn macro_packet_builders_match_protocol_offsets() {
        let alloc = build_allocate_macro_data_size(3, 512);
        assert_eq!(
            &alloc[3..13],
            &[2, 6, 4, 0x01, 0x00, 0x03, 0x00, 0x00, 0x02, 0x00]
        );

        let data = vec![0x02, 0x04, 0x20, 0x0A, 0x03, 0x04];
        let set = build_set_macro_data(3, 51, &data).unwrap();
        assert_eq!(
            &set[3..14],
            &[2, 7 + 6, 4, 0x03, 0x00, 0x03, 0x00, 0x00, 0x00, 51, 6]
        );
        assert_eq!(&set[14..20], data.as_slice());

        let get = build_get_macro_data(3, 50, 50).unwrap();
        assert_eq!(
            &get[3..14],
            &[2, 57, 4, 0x83, 0x00, 0x03, 0x00, 0x00, 0x00, 50, 50]
        );

        let del = build_delete_macro(3);
        assert_eq!(&del[3..9], &[2, 2, 4, 0x02, 0x00, 0x03]);
    }

    #[test]
    fn validation_and_error_cases() {
        assert!(build_set_dpi_stages(0, &[]).is_err());
        assert!(build_set_dpi_stages(0, &[DpiStage::default(); 7]).is_err());
        assert!(build_set_dpi_colors(0, &[[0, 0, 0]; 7]).is_err());
        assert!(build_set_active_dpi_stage(0, 6).is_err());
        assert!(build_set_macro_data(1, 0, &[0u8; 52]).is_err());
        assert!(build_get_macro_data(1, 0, 52).is_err());

        // Truncated macro event and unknown tag return InvalidResponse.
        assert!(decode_macro_events(&[0x02]).is_err());
        assert!(decode_macro_events(&[0x23, 0x01, 0x02]).is_err());
        assert!(decode_macro_events(&[0x10, 0x05]).is_err());
        assert!(decode_macro_events(&[0xEE, 0x00]).is_err());

        // Button payload overflow returns InvalidResponse.
        let mut bad_btn = [0u8; REPORT_LEN];
        bad_btn[10] = 4;
        bad_btn[11] = 60;
        assert!(parse_button_action(&bad_btn).is_err());

        // Pairing packets.
        let pair_set = build_set_pair_status(1);
        assert_eq!(
            (
                pair_set[3],
                pair_set[4],
                pair_set[5],
                pair_set[6],
                pair_set[7]
            ),
            (1, 1, 0, 0x0C, 1)
        );
        let pair_get = build_get_pair_status();
        assert_eq!(
            (pair_get[3], pair_get[4], pair_get[5], pair_get[6]),
            (1, 0, 0, 0x8C)
        );
    }
}
