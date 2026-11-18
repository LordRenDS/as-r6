//! Firmware manifest resolution, version comparison, online download, and offline bundles.
//!
//! Parses AttackShark's `env-models.json` catalog to locate R6 mouse and 8K
//! receiver firmware filenames and bootloader VID/PID identifiers, while also
//! embedding verified `.hex` firmware binaries for reliable offline recovery.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::commands::FirmwareVersion;

use super::hex_parser::{parse_intel_hex, ParsedFirmwareImage};
use super::DfuError;

/// Official AttackShark device/firmware catalog JSON endpoint.
pub const ENV_MODELS_URL: &str = "https://www.xvalleyinno.top/AttackShark/Config/env-models.json";

/// Official base URL for AttackShark R6 firmware `.hex` files.
pub const FW_BASE_URL: &str = "https://www.xvalleyinno.top/AttackShark/Config/fwfiles/R6/";

/// Default bundled R6 mouse firmware filename.
pub const DEFAULT_MOUSE_HEX_NAME: &str = "XMG_R6_8K_Mouse_840_APP_3950_v0.00.03.01_20250905.hex";

/// Default bundled R6 8K dongle AT405 (MCU0) firmware filename.
pub const DEFAULT_DONGLE_AT405_HEX_NAME: &str =
    "XMG_R6_8K_Dongle_AT405_APP_v0.00.03.00_20250701.hex";

/// Default bundled R6 8K dongle 820 RF (MCU1) firmware filename.
pub const DEFAULT_DONGLE_820_HEX_NAME: &str = "XMG_R6_8K_Dongle_820_APP_v0.00.03.00_20250701.hex";

/// Embedded offline R6 mouse application firmware (`v0.00.03.01`).
pub const BUNDLED_MOUSE_HEX: &str =
    include_str!("../../assets/firmware/R6/XMG_R6_8K_Mouse_840_APP_3950_v0.00.03.01_20250905.hex");

/// Embedded offline R6 8K dongle AT405 MCU0 firmware (`v0.00.03.00`).
pub const BUNDLED_DONGLE_AT405_HEX: &str =
    include_str!("../../assets/firmware/R6/XMG_R6_8K_Dongle_AT405_APP_v0.00.03.00_20250701.hex");

/// Embedded offline R6 8K dongle 820 RF MCU1 firmware (`v0.00.03.00`).
pub const BUNDLED_DONGLE_820_HEX: &str =
    include_str!("../../assets/firmware/R6/XMG_R6_8K_Dongle_820_APP_v0.00.03.00_20250701.hex");

const HTTP_TIMEOUT_SECS: u64 = 15;

/// Source selection for mouse or 8K receiver firmware images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirmwareSource {
    /// Fetch `env-models.json` and download the latest `.hex` images over HTTPS.
    Online,
    /// Use the verified `.hex` images bundled directly inside the application binary.
    BundledOffline,
    /// Load a single `.hex` file from the local filesystem (mouse DFU).
    LocalFile(PathBuf),
    /// Load local `.hex` files for the dual-MCU 8K receiver (`mcu0` AT405 + `mcu1` 820 RF).
    LocalDualFiles {
        /// Path to the AT405 (MCU0) Intel HEX image.
        mcu0: PathBuf,
        /// Optional path to the 820 RF (MCU1) Intel HEX image.
        mcu1: Option<PathBuf>,
    },
}

/// R6 firmware metadata parsed from AttackShark's `env-models.json` catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct R6FirmwareManifest {
    /// Model name (`"R6"`).
    pub model_en: String,
    /// Server subfolder under `Config/fwfiles/` (typically `"R6"`).
    pub fw_folder: String,
    /// Mouse MCU firmware `.hex` filename (`DeviceFWFile_00`).
    pub mouse_fw_file: String,
    /// 8K Receiver AT405 MCU0 firmware `.hex` filename (`Receiver4K8KFWFile_00`).
    pub receiver_mcu0_fw_file: String,
    /// 8K Receiver 820 RF MCU1 firmware `.hex` filename (`Receiver4K8KFWFile_01`).
    pub receiver_mcu1_fw_file: String,
    /// Mouse bootloader USB Vendor ID (`DeviceBLVID`).
    pub device_bl_vid: u16,
    /// Mouse bootloader USB Product ID (`DeviceBLPID`).
    pub device_bl_pid: u16,
    /// 8K Receiver bootloader USB Vendor ID (`Receiver4K8KBLVID`).
    pub receiver_bl_vid: u16,
    /// 8K Receiver bootloader USB Product ID (`Receiver4K8KBLPID`).
    pub receiver_bl_pid: u16,
    /// Version extracted from `mouse_fw_file`.
    pub mouse_fw_version: Option<FirmwareVersion>,
    /// Version extracted from `receiver_mcu0_fw_file`.
    pub receiver_mcu0_fw_version: Option<FirmwareVersion>,
    /// Version extracted from `receiver_mcu1_fw_file`.
    pub receiver_mcu1_fw_version: Option<FirmwareVersion>,
}

impl R6FirmwareManifest {
    /// Returns an offline manifest populated with the bundled R6 defaults.
    #[must_use]
    pub fn bundled() -> Self {
        Self {
            model_en: "R6".to_owned(),
            fw_folder: "R6".to_owned(),
            mouse_fw_file: DEFAULT_MOUSE_HEX_NAME.to_owned(),
            receiver_mcu0_fw_file: DEFAULT_DONGLE_AT405_HEX_NAME.to_owned(),
            receiver_mcu1_fw_file: DEFAULT_DONGLE_820_HEX_NAME.to_owned(),
            device_bl_vid: crate::protocol::VID_ATTACK_SHARK,
            device_bl_pid: crate::protocol::PID_R6_MOUSE_BL,
            receiver_bl_vid: crate::protocol::VID_ATTACK_SHARK,
            receiver_bl_pid: crate::protocol::PID_R6_DONGLE_BL,
            mouse_fw_version: parse_version_from_filename(DEFAULT_MOUSE_HEX_NAME),
            receiver_mcu0_fw_version: parse_version_from_filename(DEFAULT_DONGLE_AT405_HEX_NAME),
            receiver_mcu1_fw_version: parse_version_from_filename(DEFAULT_DONGLE_820_HEX_NAME),
        }
    }

    /// Builds the full HTTPS download URL for a `.hex` filename listed in this manifest.
    #[must_use]
    pub fn firmware_url(&self, filename: &str) -> String {
        let folder = self.fw_folder.trim_matches('/');
        if folder.is_empty() || folder == "R6" {
            format!("{FW_BASE_URL}{filename}")
        } else {
            format!("https://www.xvalleyinno.top/AttackShark/Config/fwfiles/{folder}/{filename}")
        }
    }
}

/// Parses an AttackShark `env-models.json` payload and extracts the `"R6"` entry.
pub fn parse_env_models_json(json_text: &str) -> Result<R6FirmwareManifest, DfuError> {
    let entries: Vec<Value> = serde_json::from_str(json_text)?;
    let r6_entry = entries
        .iter()
        .find(|entry| entry.get("ModelEN").and_then(Value::as_str) == Some("R6"))
        .ok_or_else(|| {
            DfuError::ManifestMissing("no entry with ModelEN == \"R6\" in env-models.json".into())
        })?;

    let fw_folder = r6_entry
        .get("FWFolder")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("R6")
        .trim()
        .to_owned();

    let mouse_fw_file = required_nonempty_str(r6_entry, "DeviceFWFile_00")?;
    let receiver_mcu0_fw_file = required_nonempty_str(r6_entry, "Receiver4K8KFWFile_00")?;
    let receiver_mcu1_fw_file = required_nonempty_str(r6_entry, "Receiver4K8KFWFile_01")?;

    let device_bl_vid = parse_hex_u16_field(r6_entry, "DeviceBLVID")?;
    let device_bl_pid = parse_hex_u16_field(r6_entry, "DeviceBLPID")?;
    let receiver_bl_vid = parse_hex_u16_field(r6_entry, "Receiver4K8KBLVID")?;
    let receiver_bl_pid = parse_hex_u16_field(r6_entry, "Receiver4K8KBLPID")?;

    Ok(R6FirmwareManifest {
        model_en: "R6".to_owned(),
        fw_folder,
        mouse_fw_version: parse_version_from_filename(&mouse_fw_file),
        receiver_mcu0_fw_version: parse_version_from_filename(&receiver_mcu0_fw_file),
        receiver_mcu1_fw_version: parse_version_from_filename(&receiver_mcu1_fw_file),
        mouse_fw_file,
        receiver_mcu0_fw_file,
        receiver_mcu1_fw_file,
        device_bl_vid,
        device_bl_pid,
        receiver_bl_vid,
        receiver_bl_pid,
    })
}

/// Extracts a 4-part `FirmwareVersion` from an AttackShark firmware filename
/// (e.g. `"XMG_R6_8K_Mouse_840_APP_3950_v0.00.03.01_20250905.hex"` -> `0.0.3.1`).
#[must_use]
pub fn parse_version_from_filename(filename: &str) -> Option<FirmwareVersion> {
    let base = filename
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(filename)
        .trim();
    let stem = strip_hex_extension(base);

    for token in stem.split(['_', '-']) {
        let candidate = token.strip_prefix(['v', 'V']).unwrap_or(token);
        if !candidate.contains('.') {
            continue;
        }
        let parts: Vec<&str> = candidate.split('.').collect();
        if parts.len() != 4 {
            continue;
        }
        if let (Ok(major), Ok(minor), Ok(patch), Ok(build)) = (
            parts[0].parse::<u8>(),
            parts[1].parse::<u8>(),
            parts[2].parse::<u8>(),
            parts[3].parse::<u8>(),
        ) {
            return Some(FirmwareVersion::from_parts(major, minor, patch, build));
        }
    }

    None
}

fn strip_hex_extension(name: &str) -> &str {
    if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".hex") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

fn required_nonempty_str(obj: &Value, key: &str) -> Result<String, DfuError> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| DfuError::ManifestMissing(format!("missing or empty field '{key}'")))
}

fn parse_hex_u16_field(obj: &Value, key: &str) -> Result<u16, DfuError> {
    let raw = required_nonempty_str(obj, key)?;
    let trimmed = raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| raw.trim().strip_prefix("0X"))
        .unwrap_or(raw.trim());
    u16::from_str_radix(trimmed, 16)
        .map_err(|_| DfuError::ManifestMissing(format!("invalid hex u16 in '{key}': '{raw}'")))
}

fn build_http_client() -> Result<reqwest::blocking::Client, DfuError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .build()
        .map_err(DfuError::from)
}

/// Fetches and parses the live AttackShark R6 firmware manifest from [`ENV_MODELS_URL`].
pub fn fetch_r6_manifest() -> Result<R6FirmwareManifest, DfuError> {
    let client = build_http_client()?;
    let body = client
        .get(ENV_MODELS_URL)
        .send()?
        .error_for_status()?
        .text()?;
    parse_env_models_json(&body)
}

/// Downloads an Intel HEX firmware file as UTF-8 text from `url`.
pub fn download_hex_file(url: &str) -> Result<String, DfuError> {
    let client = build_http_client()?;
    let body = client.get(url).send()?.error_for_status()?.text()?;
    Ok(body)
}

/// Parses the embedded offline mouse firmware image.
pub fn load_bundled_mouse_firmware() -> Result<ParsedFirmwareImage, DfuError> {
    parse_intel_hex(BUNDLED_MOUSE_HEX)
}

/// Parses the embedded offline 8K dongle AT405 (MCU0) firmware image.
pub fn load_bundled_dongle_at405_firmware() -> Result<ParsedFirmwareImage, DfuError> {
    parse_intel_hex(BUNDLED_DONGLE_AT405_HEX)
}

/// Parses the embedded offline 8K dongle 820 RF (MCU1) firmware image.
pub fn load_bundled_dongle_820_firmware() -> Result<ParsedFirmwareImage, DfuError> {
    parse_intel_hex(BUNDLED_DONGLE_820_HEX)
}

/// Reads and parses an Intel HEX file from disk.
pub fn load_local_hex_firmware(path: &Path) -> Result<ParsedFirmwareImage, DfuError> {
    let content = std::fs::read_to_string(path)?;
    parse_intel_hex(&content)
}

fn load_bundled_mouse_with_version(
) -> Result<(ParsedFirmwareImage, Option<FirmwareVersion>), DfuError> {
    let image = load_bundled_mouse_firmware()?;
    let version = parse_version_from_filename(DEFAULT_MOUSE_HEX_NAME);
    Ok((image, version))
}

fn load_bundled_receiver_8k_images() -> Result<(ParsedFirmwareImage, ParsedFirmwareImage), DfuError>
{
    Ok((
        load_bundled_dongle_at405_firmware()?,
        load_bundled_dongle_820_firmware()?,
    ))
}

fn load_mouse_image_with<F, D>(
    source: &FirmwareSource,
    fetch_manifest: F,
    download_hex: D,
) -> Result<(ParsedFirmwareImage, Option<FirmwareVersion>), DfuError>
where
    F: FnOnce() -> Result<R6FirmwareManifest, DfuError>,
    D: FnOnce(&str) -> Result<String, DfuError>,
{
    match source {
        FirmwareSource::Online => {
            let manifest = match fetch_manifest() {
                Ok(m) => m,
                Err(DfuError::Network(_)) => return load_bundled_mouse_with_version(),
                Err(err) => return Err(err),
            };
            let url = manifest.firmware_url(&manifest.mouse_fw_file);
            let hex = match download_hex(&url) {
                Ok(h) => h,
                Err(DfuError::Network(_)) => return load_bundled_mouse_with_version(),
                Err(err) => return Err(err),
            };
            let image = parse_intel_hex(&hex)?;
            Ok((image, manifest.mouse_fw_version))
        }
        FirmwareSource::BundledOffline => load_bundled_mouse_with_version(),
        FirmwareSource::LocalFile(path) => {
            let image = load_local_hex_firmware(path)?;
            let version = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(parse_version_from_filename);
            Ok((image, version))
        }
        FirmwareSource::LocalDualFiles { .. } => Err(DfuError::InvalidFirmwareSource(
            "mouse update expects a single .hex file, online source, or bundled offline image"
                .to_owned(),
        )),
    }
}

/// Resolves and parses the mouse firmware image from `source`.
///
/// When `source` is [`FirmwareSource::Online`] and fetching the manifest or
/// downloading the `.hex` payload fails with a network/HTTP error, transparently
/// falls back to [`load_bundled_mouse_firmware`].
pub fn load_mouse_image(
    source: &FirmwareSource,
) -> Result<(ParsedFirmwareImage, Option<FirmwareVersion>), DfuError> {
    load_mouse_image_with(source, fetch_r6_manifest, download_hex_file)
}

fn load_receiver_8k_images_with<F, D>(
    source: &FirmwareSource,
    fetch_manifest: F,
    mut download_hex: D,
) -> Result<(ParsedFirmwareImage, ParsedFirmwareImage), DfuError>
where
    F: FnOnce() -> Result<R6FirmwareManifest, DfuError>,
    D: FnMut(&str) -> Result<String, DfuError>,
{
    match source {
        FirmwareSource::Online => {
            let manifest = match fetch_manifest() {
                Ok(m) => m,
                Err(DfuError::Network(_)) => return load_bundled_receiver_8k_images(),
                Err(err) => return Err(err),
            };
            let mcu0_hex =
                match download_hex(&manifest.firmware_url(&manifest.receiver_mcu0_fw_file)) {
                    Ok(h) => h,
                    Err(DfuError::Network(_)) => return load_bundled_receiver_8k_images(),
                    Err(err) => return Err(err),
                };
            let mcu1_hex =
                match download_hex(&manifest.firmware_url(&manifest.receiver_mcu1_fw_file)) {
                    Ok(h) => h,
                    Err(DfuError::Network(_)) => return load_bundled_receiver_8k_images(),
                    Err(err) => return Err(err),
                };
            Ok((parse_intel_hex(&mcu0_hex)?, parse_intel_hex(&mcu1_hex)?))
        }
        FirmwareSource::BundledOffline => load_bundled_receiver_8k_images(),
        FirmwareSource::LocalDualFiles {
            mcu0,
            mcu1: Some(mcu1),
        } => Ok((
            load_local_hex_firmware(mcu0)?,
            load_local_hex_firmware(mcu1)?,
        )),
        FirmwareSource::LocalDualFiles { mcu1: None, .. } | FirmwareSource::LocalFile(_) => {
            Err(DfuError::InvalidFirmwareSource(
                "8K receiver DFU requires both MCU0 (AT405) and MCU1 (820 RF) firmware files"
                    .to_owned(),
            ))
        }
    }
}

/// Resolves and parses both MCU0 (AT405) and MCU1 (820 RF) firmware images for the 8K receiver.
///
/// When `source` is [`FirmwareSource::Online`] and fetching the manifest or
/// downloading either `.hex` payload fails with a network/HTTP error,
/// transparently falls back to the bundled AT405 and 820 RF offline images.
pub fn load_receiver_8k_images(
    source: &FirmwareSource,
) -> Result<(ParsedFirmwareImage, ParsedFirmwareImage), DfuError> {
    load_receiver_8k_images_with(source, fetch_r6_manifest, download_hex_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ENV_MODELS_JSON: &str = r#"[
      {
        "AppTitle": "ATTACK SHARK GAMING Drive",
        "AppVer": "1.0.3",
        "DeviceInitFilterVID": "373E"
      },
      {
        "ModelEN": "X3",
        "ModelCN": "X3",
        "FWFolder": "X3",
        "DeviceBLVID": "373E",
        "DeviceBLPID": "B001",
        "DeviceFWFile_00": "X3_v0.00.01.00.hex",
        "Receiver4K8KBLVID": "373E",
        "Receiver4K8KBLPID": "B002",
        "Receiver4K8KFWFile_00": "X3_Dongle_v0.00.01.00.hex",
        "Receiver4K8KFWFile_01": "X3_820_v0.00.01.00.hex"
      },
      {
        "ModelEN": "R6",
        "ModelCN": "R6",
        "FWFolder": "R6",
        "DeviceBLVID": "373E",
        "DeviceBLPID": "B021",
        "DeviceFWFile_00": "XMG_R6_8K_Mouse_840_APP_3950_v0.00.03.01_20250905.hex",
        "DeviceFWFile_01": "",
        "Receiver4K8KBLVID": "373E",
        "Receiver4K8KBLPID": "B022",
        "Receiver4K8KFWFile_00": "XMG_R6_8K_Dongle_AT405_APP_v0.00.03.00_20250701.hex",
        "Receiver4K8KFWFile_01": "XMG_R6_8K_Dongle_820_APP_v0.00.03.00_20250701.hex"
      }
    ]"#;

    #[test]
    fn parses_r6_entry_from_env_models_json() {
        let manifest = parse_env_models_json(SAMPLE_ENV_MODELS_JSON).unwrap();
        assert_eq!(manifest.model_en, "R6");
        assert_eq!(manifest.fw_folder, "R6");
        assert_eq!(manifest.device_bl_vid, 0x373E);
        assert_eq!(manifest.device_bl_pid, 0xB021);
        assert_eq!(manifest.receiver_bl_vid, 0x373E);
        assert_eq!(manifest.receiver_bl_pid, 0xB022);
        assert_eq!(manifest.mouse_fw_file, DEFAULT_MOUSE_HEX_NAME);
        assert_eq!(
            manifest.receiver_mcu0_fw_file,
            DEFAULT_DONGLE_AT405_HEX_NAME
        );
        assert_eq!(manifest.receiver_mcu1_fw_file, DEFAULT_DONGLE_820_HEX_NAME);
        assert_eq!(
            manifest.mouse_fw_version,
            Some(FirmwareVersion::from_parts(0, 0, 3, 1))
        );
        assert_eq!(
            manifest.receiver_mcu0_fw_version,
            Some(FirmwareVersion::from_parts(0, 0, 3, 0))
        );
        assert_eq!(
            manifest.firmware_url(&manifest.mouse_fw_file),
            format!("{FW_BASE_URL}{DEFAULT_MOUSE_HEX_NAME}")
        );
    }

    #[test]
    fn parses_and_compares_versions_from_filenames() {
        let mouse_v = parse_version_from_filename(DEFAULT_MOUSE_HEX_NAME).unwrap();
        let dongle_v = parse_version_from_filename(DEFAULT_DONGLE_AT405_HEX_NAME).unwrap();
        assert_eq!(mouse_v, FirmwareVersion::from_parts(0, 0, 3, 1));
        assert_eq!(dongle_v, FirmwareVersion::from_parts(0, 0, 3, 0));
        assert!(mouse_v.is_newer_than(&dongle_v));
        assert!(!dongle_v.is_newer_than(&mouse_v));
        assert!(!mouse_v.is_newer_than(&mouse_v));

        let custom = parse_version_from_filename("custom_V1.02.03.04.HEX").unwrap();
        assert_eq!(custom, FirmwareVersion::from_parts(1, 2, 3, 4));
        assert!(custom.is_newer_than(&mouse_v));

        assert_eq!(parse_version_from_filename("no_version_tag.hex"), None);
    }

    #[test]
    fn bundled_offline_loaders_parse_all_three_r6_images() {
        let (mouse, ver) = load_mouse_image(&FirmwareSource::BundledOffline).unwrap();
        assert_eq!(mouse.start_addr, 0x0002_7000);
        assert_eq!(mouse.raw_data.len(), 136_028);
        assert_eq!(ver, Some(FirmwareVersion::from_parts(0, 0, 3, 1)));

        let (at405, rf820) = load_receiver_8k_images(&FirmwareSource::BundledOffline).unwrap();
        assert_eq!(at405.start_addr, 0x0800_6000);
        assert_eq!(at405.raw_data.len(), 26_440);
        assert_eq!(rf820.start_addr, 0x0000_7000);
        assert_eq!(rf820.raw_data.len(), 26_680);
    }

    #[test]
    fn rejects_invalid_manifest_and_mismatched_firmware_sources() {
        let missing_r6 = r#"[{"AppTitle": "Test"}, {"ModelEN": "X3"}]"#;
        assert!(matches!(
            parse_env_models_json(missing_r6),
            Err(DfuError::ManifestMissing(_))
        ));

        assert!(matches!(
            load_receiver_8k_images(&FirmwareSource::LocalFile(PathBuf::from("single.hex"))),
            Err(DfuError::InvalidFirmwareSource(_))
        ));
    }

    fn synthetic_network_error() -> DfuError {
        let err = reqwest::blocking::Client::new()
            .get("http://")
            .send()
            .unwrap_err();
        DfuError::Network(err)
    }

    #[test]
    fn online_loader_falls_back_to_bundled_images_on_network_error() {
        let expected_mouse = load_bundled_mouse_firmware().unwrap();
        let expected_at405 = load_bundled_dongle_at405_firmware().unwrap();
        let expected_820 = load_bundled_dongle_820_firmware().unwrap();

        // Manifest fetch failure -> bundled mouse & receiver images.
        let (mouse_img, mouse_ver) = load_mouse_image_with(
            &FirmwareSource::Online,
            || Err(synthetic_network_error()),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(mouse_img, expected_mouse);
        assert_eq!(mouse_ver, Some(FirmwareVersion::from_parts(0, 0, 3, 1)));

        let (rx0, rx1) = load_receiver_8k_images_with(
            &FirmwareSource::Online,
            || Err(synthetic_network_error()),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(rx0, expected_at405);
        assert_eq!(rx1, expected_820);

        // HEX download failure after manifest fetch -> bundled images.
        let (mouse_img2, _) = load_mouse_image_with(
            &FirmwareSource::Online,
            || Ok(R6FirmwareManifest::bundled()),
            |_| Err(synthetic_network_error()),
        )
        .unwrap();
        assert_eq!(mouse_img2, expected_mouse);

        let (rx0_2, rx1_2) = load_receiver_8k_images_with(
            &FirmwareSource::Online,
            || Ok(R6FirmwareManifest::bundled()),
            |_| Err(synthetic_network_error()),
        )
        .unwrap();
        assert_eq!(rx0_2, expected_at405);
        assert_eq!(rx1_2, expected_820);

        // Non-network manifest errors still propagate.
        let non_net_err = load_mouse_image_with(
            &FirmwareSource::Online,
            || Err(DfuError::ManifestMissing("bad manifest".to_owned())),
            |_| unreachable!(),
        );
        assert!(matches!(non_net_err, Err(DfuError::ManifestMissing(_))));
    }
}
