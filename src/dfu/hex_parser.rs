//! Strict Intel HEX firmware parser and DFU write-packet builder.
//!
//! Enforces checksum validation, extended segment/linear addressing (`02`/`04`),
//! safe ignoring of start linear address records (`05`), and zero-gap contiguous
//! address progression before chunking payloads into 32-byte XOR-`0x55` HID reports.

use crate::protocol::{CAT_BOOTLOADER, REPORT_ID, REPORT_LEN};

use super::DfuError;

/// Maximum firmware payload bytes per DFU write/verify packet (`0x20`).
pub const DFU_CHUNK_SIZE: usize = 32;

/// XOR key applied to DFU firmware payload bytes (`pkt[12..65]`).
pub const DFU_XOR_KEY: u8 = 0x55;

/// Parsed contiguous firmware image ready for DFU streaming and verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFirmwareImage {
    /// Base flash address of the first byte in `raw_data`.
    pub start_addr: u32,
    /// Contiguous raw firmware binary bytes extracted from Intel HEX data records.
    pub raw_data: Vec<u8>,
}

impl ParsedFirmwareImage {
    /// Returns the number of DFU chunks (`<= DFU_CHUNK_SIZE` bytes each) in this image.
    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.raw_data.len().div_ceil(DFU_CHUNK_SIZE)
    }

    /// Splits `raw_data` into 65-byte DFU write packets targeting `dev_id`.
    ///
    /// Packet layout:
    /// - `pkt[0] = 0x00` (HID Report ID)
    /// - `pkt[3] = dev_id` (`0` = mouse / dongle AT405 MCU0, `1` = dongle 820 RF MCU1)
    /// - `pkt[4] = (chunk_len + 5) as u8` (`37` for full 32-byte chunks)
    /// - `pkt[5] = CAT_BOOTLOADER` (`0xB0`)
    /// - `pkt[6] = 0x02` (Write opcode)
    /// - `pkt[7] = chunk_len as u8`
    /// - `pkt[8..12] = addr.to_be_bytes()`
    /// - `pkt[12..12 + chunk_len] = chunk` (remaining bytes `12+chunk_len..65` zeroed)
    /// - `pkt[12..65]` XORed in-place with `0x55` (`DFU_XOR_KEY`)
    #[must_use]
    pub fn build_write_packets(&self, dev_id: u8) -> Vec<[u8; REPORT_LEN]> {
        self.raw_data
            .chunks(DFU_CHUNK_SIZE)
            .enumerate()
            .map(|(chunk_idx, chunk)| {
                let addr = self
                    .start_addr
                    .wrapping_add((chunk_idx * DFU_CHUNK_SIZE) as u32);
                let chunk_len = chunk.len();
                let mut pkt = [0u8; REPORT_LEN];
                pkt[0] = REPORT_ID;
                pkt[3] = dev_id;
                pkt[4] = (chunk_len + 5) as u8;
                pkt[5] = CAT_BOOTLOADER;
                pkt[6] = 0x02;
                pkt[7] = chunk_len as u8;
                pkt[8..12].copy_from_slice(&addr.to_be_bytes());
                pkt[12..12 + chunk_len].copy_from_slice(chunk);
                for byte in &mut pkt[12..REPORT_LEN] {
                    *byte ^= DFU_XOR_KEY;
                }
                pkt
            })
            .collect()
    }
}

/// Parses an Intel HEX formatted firmware file into a contiguous [`ParsedFirmwareImage`].
///
/// Supports record types:
/// - `00`: Data (requires strictly contiguous monotonic addresses with zero gaps)
/// - `01`: End Of File (stops parsing cleanly)
/// - `02`: Extended Segment Address (`upper_addr = (seg as u32) << 4`)
/// - `04`: Extended Linear Address (`upper_addr = (linear as u32) << 16`)
/// - `05`: Start Linear Address (validated and safely ignored)
pub fn parse_intel_hex(content: &str) -> Result<ParsedFirmwareImage, DfuError> {
    let mut upper_addr: u32 = 0;
    let mut start_addr: Option<u32> = None;
    let mut expected_next_addr: Option<u32> = None;
    let mut raw_data: Vec<u8> = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_num = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        let Some(hex_body) = line.strip_prefix(':') else {
            return Err(DfuError::InvalidHexRecord {
                line: line_num,
                reason: "record must start with ':'".to_owned(),
            });
        };

        if !hex_body.is_ascii() {
            return Err(DfuError::InvalidHexRecord {
                line: line_num,
                reason: "record contains non-ASCII characters".to_owned(),
            });
        }

        if hex_body.len() < 10 || hex_body.len() % 2 != 0 {
            return Err(DfuError::InvalidHexRecord {
                line: line_num,
                reason: format!(
                    "record hex length {} must be an even number >= 10",
                    hex_body.len()
                ),
            });
        }

        let bytes = decode_hex_bytes(line_num, hex_body)?;
        let byte_count = usize::from(bytes[0]);
        let expected_record_bytes = byte_count + 5;
        if bytes.len() != expected_record_bytes {
            return Err(DfuError::InvalidHexRecord {
                line: line_num,
                reason: format!(
                    "length field specifies {byte_count} data bytes ({expected_record_bytes} total), found {} bytes",
                    bytes.len()
                ),
            });
        }

        let total_sum = bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        if total_sum != 0 {
            let payload_sum = bytes[..bytes.len() - 1]
                .iter()
                .fold(0u8, |acc, &b| acc.wrapping_add(b));
            let expected = 0u8.wrapping_sub(payload_sum);
            let actual = bytes[bytes.len() - 1];
            return Err(DfuError::HexChecksumMismatch {
                line: line_num,
                expected,
                actual,
            });
        }

        let offset = u16::from_be_bytes([bytes[1], bytes[2]]);
        let record_type = bytes[3];
        let data = &bytes[4..4 + byte_count];

        match record_type {
            0x00 => {
                let full_addr = upper_addr.checked_add(u32::from(offset)).ok_or_else(|| {
                    DfuError::InvalidHexRecord {
                        line: line_num,
                        reason: "32-bit flash address overflow".to_owned(),
                    }
                })?;

                if data.is_empty() {
                    continue;
                }

                match expected_next_addr {
                    None => {
                        start_addr = Some(full_addr);
                    }
                    Some(expected_addr) if full_addr != expected_addr => {
                        return Err(DfuError::NonContiguousHexAddress {
                            line: line_num,
                            expected_addr,
                            actual_addr: full_addr,
                        });
                    }
                    Some(_) => {}
                }

                let next_addr = full_addr.checked_add(data.len() as u32).ok_or_else(|| {
                    DfuError::InvalidHexRecord {
                        line: line_num,
                        reason: "32-bit flash end address overflow".to_owned(),
                    }
                })?;
                expected_next_addr = Some(next_addr);
                raw_data.extend_from_slice(data);
            }
            0x01 => {
                if byte_count != 0 {
                    return Err(DfuError::InvalidHexRecord {
                        line: line_num,
                        reason: format!("EOF record (01) must have 0 data bytes, got {byte_count}"),
                    });
                }
                break;
            }
            0x02 => {
                if byte_count != 2 {
                    return Err(DfuError::InvalidHexRecord {
                        line: line_num,
                        reason: format!(
                            "extended segment address record (02) must have 2 bytes, got {byte_count}"
                        ),
                    });
                }
                let segment = u16::from_be_bytes([data[0], data[1]]);
                upper_addr = u32::from(segment) << 4;
            }
            0x04 => {
                if byte_count != 2 {
                    return Err(DfuError::InvalidHexRecord {
                        line: line_num,
                        reason: format!(
                            "extended linear address record (04) must have 2 bytes, got {byte_count}"
                        ),
                    });
                }
                let linear = u16::from_be_bytes([data[0], data[1]]);
                upper_addr = u32::from(linear) << 16;
            }
            0x05 => {
                if byte_count != 4 {
                    return Err(DfuError::InvalidHexRecord {
                        line: line_num,
                        reason: format!(
                            "start linear address record (05) must have 4 bytes, got {byte_count}"
                        ),
                    });
                }
                // Execution entry point metadata is not flashed to firmware memory.
            }
            other => {
                return Err(DfuError::UnsupportedHexRecordType {
                    line: line_num,
                    record_type: other,
                });
            }
        }
    }

    let Some(start_addr) = start_addr else {
        return Err(DfuError::EmptyHexImage);
    };
    if raw_data.is_empty() {
        return Err(DfuError::EmptyHexImage);
    }

    Ok(ParsedFirmwareImage {
        start_addr,
        raw_data,
    })
}

fn decode_hex_bytes(line_num: usize, hex_body: &str) -> Result<Vec<u8>, DfuError> {
    let mut bytes = Vec::with_capacity(hex_body.len() / 2);
    let (pairs, remainder) = hex_body.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(DfuError::InvalidHexRecord {
            line: line_num,
            reason: "odd number of hex digits".to_owned(),
        });
    }
    for pair in pairs {
        let pair_str = std::str::from_utf8(pair).map_err(|_| DfuError::InvalidHexRecord {
            line: line_num,
            reason: "invalid UTF-8 in hex digits".to_owned(),
        })?;
        let val = u8::from_str_radix(pair_str, 16).map_err(|_| DfuError::InvalidHexRecord {
            line: line_num,
            reason: format!("invalid hex byte '{pair_str}'"),
        })?;
        bytes.push(val);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dfu::manifest::{
        BUNDLED_DONGLE_820_HEX, BUNDLED_DONGLE_AT405_HEX, BUNDLED_MOUSE_HEX,
    };

    #[test]
    fn parses_all_three_bundled_r6_hex_images() {
        let mouse = parse_intel_hex(BUNDLED_MOUSE_HEX).unwrap();
        assert_eq!(mouse.start_addr, 0x0002_7000);
        assert_eq!(mouse.raw_data.len(), 136_028);

        let at405 = parse_intel_hex(BUNDLED_DONGLE_AT405_HEX).unwrap();
        assert_eq!(at405.start_addr, 0x0800_6000);
        assert_eq!(at405.raw_data.len(), 26_440);

        let rf820 = parse_intel_hex(BUNDLED_DONGLE_820_HEX).unwrap();
        assert_eq!(rf820.start_addr, 0x0000_7000);
        assert_eq!(rf820.raw_data.len(), 26_680);
    }

    #[test]
    fn write_packet_builder_encodes_headers_be_address_and_xor55_payload() {
        let mut raw_data = vec![0u8; 40];
        for (i, b) in raw_data.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(3).wrapping_add(1);
        }
        let image = ParsedFirmwareImage {
            start_addr: 0x0800_6000,
            raw_data: raw_data.clone(),
        };

        let packets = image.build_write_packets(1);
        assert_eq!(packets.len(), 2);

        // First packet: full 32-byte chunk at 0x08006000.
        let p0 = packets[0];
        assert_eq!(p0[0], 0x00);
        assert_eq!(p0[3], 1);
        assert_eq!(p0[4], 37);
        assert_eq!(p0[5], CAT_BOOTLOADER);
        assert_eq!(p0[6], 0x02);
        assert_eq!(p0[7], 32);
        assert_eq!(&p0[8..12], &0x0800_6000u32.to_be_bytes());
        for i in 0..32 {
            assert_eq!(p0[12 + i], raw_data[i] ^ 0x55);
        }
        for b in &p0[44..REPORT_LEN] {
            assert_eq!(*b, 0x55);
        }

        // Second packet: trailing 8-byte chunk at 0x08006020.
        let p1 = packets[1];
        assert_eq!(p1[3], 1);
        assert_eq!(p1[4], 13); // 8 + 5
        assert_eq!(p1[5], CAT_BOOTLOADER);
        assert_eq!(p1[6], 0x02);
        assert_eq!(p1[7], 8);
        assert_eq!(&p1[8..12], &0x0800_6020u32.to_be_bytes());
        for i in 0..8 {
            assert_eq!(p1[12 + i], raw_data[32 + i] ^ 0x55);
        }
        for b in &p1[20..REPORT_LEN] {
            assert_eq!(*b, 0x55);
        }
    }

    #[test]
    fn supports_extended_segment_address_02_and_crlf() {
        // Record 1: Extended Segment 0x1000 -> base 0x10000
        // Record 2: 4 bytes at offset 0x0020 -> 0x10020
        // Record 3: EOF
        let hex = ":020000021000EC\r\n:04002000AABBCCDDCE\r\n:00000001FF\r\n";
        let image = parse_intel_hex(hex).unwrap();
        assert_eq!(image.start_addr, 0x0001_0020);
        assert_eq!(image.raw_data, vec![0xAA, 0xBB, 0xCC, 0xDD]);
    }

    #[test]
    fn rejects_bad_checksum_non_contiguous_gaps_and_invalid_syntax() {
        // Bad checksum (last byte FF -> FE).
        let bad_csum = ":0400000001020304F1\n:00000001FF\n";
        let err = parse_intel_hex(bad_csum).unwrap_err();
        assert!(matches!(
            err,
            DfuError::HexChecksumMismatch {
                line: 1,
                expected: 0xF2,
                actual: 0xF1
            }
        ));

        // Gap between 0x0000..0x0004 and 0x0010.
        let gap = ":0400000001020304F2\n:0400100005060708D2\n:00000001FF\n";
        let err = parse_intel_hex(gap).unwrap_err();
        assert!(matches!(
            err,
            DfuError::NonContiguousHexAddress {
                line: 2,
                expected_addr: 0x0000_0004,
                actual_addr: 0x0000_0010
            }
        ));

        // Missing ':' prefix.
        assert!(matches!(
            parse_intel_hex("00000001FF"),
            Err(DfuError::InvalidHexRecord { line: 1, .. })
        ));

        // Unknown record type 03.
        let unknown_type = ":0400000300000000F9\n:00000001FF\n";
        assert!(matches!(
            parse_intel_hex(unknown_type),
            Err(DfuError::UnsupportedHexRecordType {
                line: 1,
                record_type: 0x03
            })
        ));

        // Empty HEX image (EOF only).
        assert!(matches!(
            parse_intel_hex(":00000001FF\n"),
            Err(DfuError::EmptyHexImage)
        ));
    }
}
