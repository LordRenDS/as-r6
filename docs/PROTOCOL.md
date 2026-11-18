# AttackShark R6 USB HID & DFU Protocol Specification

This document specifies the reverse-engineered USB HID Feature Report protocol and firmware DFU bootloader protocol implemented in `as-r6` (`src/protocol/` and `src/dfu/`).

---

## 1. USB Hardware Identifiers (`VID 0x373E`)

| Mode / Hardware | VID | PID | Target USB Interface | Notes |
| --- | --- | --- | --- | --- |
| Wired Mouse (Normal) | `0x373E` | `0x0021` | `MI_02` | Direct USB connection (max 1000 Hz) |
| 8K Wireless Receiver (Normal) | `0x373E` | `0x0022` | `MI_02` | Proxies mouse traffic; supports 2000/4000/8000 Hz |
| Mouse Bootloader (DFU) | `0x373E` | `0xB021` | 65-byte Feature Report TLC | Prioritizes vendor usage page `>= 0xFF00` |
| 8K Receiver Bootloader (DFU) | `0x373E` | `0xB022` | 65-byte Feature Report TLC | Prioritizes vendor usage page `>= 0xFF00` |

### Interface Selection
- For normal PIDs (`0x0021`, `0x0022`), select the HID interface whose path contains `mi_02` (case-insensitive) or whose `interface_number == 2`.
- When multiple Top-Level Collections exist, prefer vendor usage pages (`>= 0xFF00`) advertising a 64-byte payload (`65`-byte Feature Report with Report ID `0x00`).

---

## 2. 65-Byte Feature Report Framing

Every request and normalized response is a fixed **65-byte** HID Feature Report (`[u8; 65]`):

| Byte Offset | Field | Value / Description |
| --- | --- | --- |
| `0` | `REPORT_ID` | Always `0x00` |
| `1` | `status` (RX only) | `0xA1` = ACK (`STATUS_OK`), `0x02` = DFU alt ACK (`STATUS_ALT_OK`), `< 0xA1` = busy, `> 0xA1` = error |
| `2` | Reserved | `0x00` |
| `3` | `target` | `0x00` = Dongle AT405 (`MCU0`), `0x01` = Dongle 820 RF (`MCU1`), `0x02` = Mouse (`TARGET_MOUSE`) |
| `4` | `payload_len` | Payload byte length |
| `5` | `category` | `0x00` System, `0x01` Performance, `0x02` Lighting, `0x03` Buttons, `0x04` Macros, `0xB0` Bootloader |
| `6` | `opcode` | Write opcode `op`, or Read opcode `0x80 \| op` |
| `7..65` | `payload` | Command parameters; under `NewProtocol = 1`, `buf[7]` = 1-based `profile_id` (`1..=4` on wire for Rust index `0..=3`) for profile-scoped commands |

### Report Normalization
Some HID drivers omit the leading `0x00` Report ID on `GetFeatureReport`, returning either 64 bytes or 65 bytes with `0xA1`/`0x02` at index `0`. `normalize_feature_report` shifts those reads right by 1 byte and sets `out[0] = 0x00` so response status is always read from `resp[1]`.

---

## 3. Retry & Busy-Wait State Machine

Implemented in `exchange_hid_with_retry` (`src/protocol/device.rs`):

1. **Outer loop** up to `MAX_OUTER_RETRIES = 5` attempts.
2. Send request via `send_feature_report`, then wait `delay_ms` (default `30 ms` for normal commands).
3. Read response via `get_feature_report`:
   - If `resp[1] == 0xA1` (or `0x02` when `accept_alt_ok = true` during DFU): return `Ok(resp)`.
   - If `resp[1] < 0xA1` (device busy): poll `get_feature_report` up to `MAX_BUSY_POLLS = 30` times, sleeping `delay_ms` between polls.
   - If `resp[1] > 0xA1` or busy polls are exhausted: break and resend the packet in the outer loop.

For fast sleep/battery probing (`probe_mouse_awake`, `probe_battery_fast`), `exchange_hid_once` sends once and runs at most 3 quick busy checks (~90–120 ms) before returning `DeviceBusyTimeout`.

---

## 4. Command Reference

### Category `0x00` — System, Battery, Profiles, Pairing

| Command | Target | Len | Op (SET / GET) | Request Payload (`buf[7..]`) | Response (`resp[7..]`) |
| --- | --- | --- | --- | --- | --- |
| `FactoryReset` | `0x02` | `2` | `0x00` / — | `[0xC0, 0x01]` | ACK |
| `FwVersion` | `0`/`1`/`2` | `16` | — / `0x81` | `[]` | `resp[7..11]`: `[major, minor, patch, build]` |
| `Battery` | `0x02` | `2` | — / `0x83` | `[]` | `resp[7]` = charging (`0`/`1`), `resp[8]` = `%` (`0..=100`) |
| `ActiveProfile` | `0x02` | `1` | `0x05` / `0x85` | SET: `[wire_profile]` (`1..=4` for `0..=3`) | GET: `resp[7]` = `1..=4` (or `0`, mapped to `0..=3`) |
| `SleepTime` | `0x02` | `3` | `0x07` / `0x87` | `[wire_profile]` (+ `u16 BE` secs; `0xFFFF` = Off) | `resp[8..10]` = `u16 BE` secs |
| `DebounceTime` | `0x02` | `2` | `0x08` / `0x88` | `[wire_profile]` (+ `u8` ms) | `resp[8]` = `u8` ms |
| `ConnectedDevicePID` | `0x01` | `6` | — / `0x8B` | `[0x02]` | `resp[9..11]` = VID BE, `resp[11..13]` = PID BE (`0`, `0xF024`, or mouse PID) |
| `PairStatus` | `0x01` | `1`/`0` | `0x0C` / `0x8C` | SET: `[status]` (`1` = start) | `resp[7]` = status (`1` = pairing, `2` = paired) |
| `ResetProfile` | `0x02` | `1` | `0x0D` / — | `[wire_profile]` (`1..=4` for `0..=3`) | ACK |

### Category `0x01` — Performance & Sensor (PAW3950)

All commands target `0x02` (`TARGET_MOUSE`) and carry 1-based wire `profile_id` (`1..=4` for Rust `0..=3`) at `buf[7]`.

| Command | Len | Op (SET / GET) | Value (`buf[8..]` / `resp[8..]`) |
| --- | --- | --- | --- |
| `PollingRate` | `2` | `0x00` / `0x80` | `8`=125Hz, `4`=250Hz, `2`=500Hz, `1` (or read `16`)=1000Hz, `32`=2000Hz, `64`=4000Hz, `128`=8000Hz |
| `DpiStages` | `26` / `10` | `0x01` / `0x81` | `buf[8] = count` (`1..=6`), followed by `count` pairs of `[x_hi, x_lo, y_hi, y_lo]` (`50..=42000`), SET zero-padded to `len = 26` (`2 + 6 * 4`) |
| `ActiveDpiStage` | `2` | `0x02` / `0x82` | `1..=6` on wire (`0..=5` in Rust; `0` decoded as `0`) |
| `AngleSnap` | `2` | `0x04` / `0x84` | `0`/`1` |
| `Lod` | `2` | `0x08` / `0x88` | `0x87` = 0.7mm, `0x01` = 1.0mm, `0x02` = 2.0mm |
| `MotionSync` | `2` | `0x09` / `0x89` | `0`/`1` |
| `RippleControl` | `2` | `0x0A` / `0x8A` | `0`/`1` |
| `DpiXyIndependent` | `2` | `0x0D` / `0x8D` | `0`/`1` |
| `SensorMoveWakeup` | `2` | `0x11` / `0x91` | `0`/`1` (not implemented on R6 firmware; returns `0xA3`, skipped during `read_full_state`) |
| `TrackingMode` | `2` | `0x13` / `0x93` | `0` = Standard, `1` = High Speed, `2` = Gaming |

### Category `0x02` — Lighting

| Command | Target | Len | Op (SET / GET) | Payload (`buf[7..]` / `resp[7..]`) |
| --- | --- | --- | --- | --- |
| `DpiColors` | `0x02` | `19` | `0x01` / `0x81` | `buf[7]=wire_profile` (`1..=4`), `buf[8..26]` = 6 × `[R, G, B]` |
| `DongleLed` | `0x00` | `2` | `0x04` / `0x84` | `buf[7]=wire_profile` (`1..=4`), `buf[8]` = `0`/`1` |

### Category `0x03` — Button Remapping

- **GET**: `target=0x02, len=15, cat=0x03, op=0x80, payload=[wire_profile, button_id, 0, 0xFF, 10]` (blank/unconfigured flash slots returning `resp[10] == 0xFF` decode as `Disabled`)
- **SET**: `target=0x02, len=5+data.len(), cat=0x03, op=0x00, payload=[wire_profile, button_id, 0, func_id, data.len(), data...]`
- **R6 Supported Physical Button IDs**: `[1, 2, 3, 4, 5, 20]` (`Left`, `Right`, `Middle`, `Backward`, `Forward`, `DpiLoopUp`).
- **All Defined Button IDs**: `1` Left, `2` Right, `3` Middle, `4` Backward, `5` Forward, `16` ScrollUp, `17` ScrollDown, `18` DpiUp, `19` DpiDown, `20` DpiLoopUp, `21` DpiLoopDown.
- **Function IDs (`buf[10]`)**:
  - `0` (`[]`): Disabled
  - `1` (`[code]`): Mouse Button (`1..=5`)
  - `2` (`[btn, 1, count, delay_hi, delay_lo]`): Fire / Rapid Click
  - `4` (`[modifiers, hid_key]`): Keyboard Combo
  - `5` (`[hi, lo]`): Consumer Control Media Key
  - `6` (`[code]`): System Power Key
  - `7`: DPI Control (`[1]` Stage+, `[2]` Stage-, `[5, hi, lo, hi, lo]` DPI Lock, `[6]` Cycle+, `[7]` Cycle-)
  - `8` (`[code]`): Profile Switch (`1`=Up, `2`=Down, `3`=Loop+, `4`=Loop-)
  - `12` (`[1]`): Battery Indicator
  - `16` (`[id_hi, id_lo, loops]`): Macro Mode I (repeat `loops` times)
  - `17` (`[id_hi, id_lo]`): Macro Mode II (toggle loop)
  - `18` (`[id_hi, id_lo]`): Macro Mode III (loop while held)

### Category `0x04` — Macros (`macro_id` `1..=29`)

| Command | Len | Op (SET / GET) | Payload |
| --- | --- | --- | --- |
| `AllocateMacroDataSize` / `GetMacroDataSize` | `6` | `0x01` / `0x81` | `buf[7..9]=id_be`; SET adds `buf[9..13]=size_be`; GET reads `resp[9..13]` |
| `DeleteMacro` | `2` | `0x02` / — | `buf[7..9]=id_be` |
| `SetMacroData` / `GetMacroData` | `7+N` | `0x03` / `0x83` | `buf[7..9]=id_be, buf[9..13]=offset_be, buf[13]=len, buf[14..]=chunk` (`SET <= 51B`, `GET <= 50B`) |

#### Macro Binary Stream Opcodes
- `0x01, btn`: `MouseDown(btn)` (`btn != 0`), or `MouseUp` (`btn == 0`)
- `0x02, key`: `KeyDown(hid_key)`
- `0x03, key`: `KeyUp(hid_key)`
- `0x09, mod`: `ModifierDown(mod_mask)`
- `0x0A, mod`: `ModifierUp(mod_mask)`
- `0x10, 0x01` / `0x10, 0xFF`: `ScrollUp` / `ScrollDown`
- `0x20..=0x23`: `DelayMs(u32)` encoded as 1..4 big-endian bytes (`0x20`: 1B, `0x21`: 2B, `0x22`: 3B, `0x23`: 4B)

---

## 5. Firmware OTA & Bootloader DFU Protocol (`0xB0`)

### Online Catalog
- Manifest endpoint: `https://www.xvalleyinno.top/AttackShark/Config/env-models.json`
- Firmware files base URL: `https://www.xvalleyinno.top/AttackShark/Config/fwfiles/R6/`
- Parsed fields for `"ModelEN": "R6"`: `DeviceFWFile_00`, `Receiver4K8KFWFile_00` (`AT405`), `Receiver4K8KFWFile_01` (`820 RF`), `DeviceBLVID`/`DeviceBLPID` (`373E`/`B021`), `Receiver4K8KBLVID`/`Receiver4K8KBLPID` (`373E`/`B022`).

### Bootloader Packets
| Step | Header (`[dev_id, len, cat, op]`) | Payload |
| --- | --- | --- |
| `enterBL(dev_id)` | `[dev_id, 1, 0x00, 0x00]` | `buf[7] = 0xB0` |
| `getBLFWVer(dev_id)` | `[dev_id, 6, 0xB0, 0x80]` | Version bytes at `resp[9..13]` formatted `{:x}.{:02x}.{:02x}.{:02x}`; ready when string contains `'b'`/`'B'` |
| `erase(dev_id)` | `[dev_id, 8, 0xB0, 0x01]` | `[]` |
| `write(dev_id, addr, chunk)` | `[dev_id, chunk_len + 5, 0xB0, 0x02]` | `pkt[7]=chunk_len` (`<= 32`), `pkt[8..12]=addr_be`, `pkt[12..65]` XORed with `0x55` |
| `verify(dev_id, addr)` | `[dev_id, 32, 0xB0, 0x83]` | `pkt[7]=32`, `pkt[8..12]=addr_be`; read back `resp[12..12+chunk_len] ^ 0x55` |
| `exitBL(dev_id)` | `[dev_id, 1, 0xB0, 0x04]` | `buf[7] = 0xB0` |

### Update Sequences & Timings
- **Wired Mouse (`0x0021` ↔ `0xB021`)**: `enterBL(0)` → poll `0xB021` → `getBLFWVer(0)` → `flash_mcu(0)` (`1ms / 1ms / 1ms` write/4K-flush/verify delays) → `exitBL(0)` → poll `0x0021` and verify non-`0.0.0.0` app firmware.
- **Dual-MCU 8K Receiver (`0x0022` ↔ `0xB022`)**:
  1. **MCU0 (AT405)**: `enterBL(0)` → poll `0xB022` → `getBLFWVer(0)` → `flash_mcu(0)` (`1ms / 1ms / 1ms`) → `exitBL(0)` → poll `0x0022` and verify `get_fw_version(0) != 0.0.0.0`.
  2. **MCU1 (820 RF)**: `enterBL(1)` on `0x0022` → reopen `0x0022` (or `0xB022`) → `getBLFWVer(1)` → `flash_mcu(1)` (`4ms / 5ms / 5ms`) → `exitBL(1)` → poll `0x0022` and verify `get_fw_version(1) != 0.0.0.0`.
- **Windows USB Reset Tolerance**: On Windows, `HidD_SetFeature` frequently returns `ERROR_GEN_FAILURE` (`0x0000001F`) when `enterBL` or `exitBL` causes the MCU to reset its USB interface mid-transfer. `as-r6` treats `ProtocolError::Hid(_)` during those reboot feature reports as an expected reset signal and sleeps `bootloader_poll_ms` (`500 ms`) before polling for bootloader enumeration.
