# AttackShark R6 Desktop Utility (`as-r6`) — Workspace Rules

## Project Overview
Native minimalist Windows desktop configuration and firmware update utility for the **AttackShark R6** mouse and 8K receiver, written in **Rust**.

## Tech Stack
- **Rust**: `edition = "2024"`, MSRV `rust-version = "1.88"`, declarative `[lints]` (`unsafe_code = "forbid"`, Clippy `pedantic`), `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "unwind"` for panic recovery)
- **UI**: `eframe` / `egui` (`egui_extras` for image loaders) — pure Rust dark minimalist UI, no WebView2 dependency
- **USB HID**: `hidapi` (65-byte HID Feature Reports with Report ID `0x00`)
- **System Tray & Autostart**: `tray-icon`, `image` (dynamic 32x32 RGBA battery badge), `winreg` (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` with `--minimized`)
- **Firmware OTA/DFU & Storage**: `reqwest` (`rustls`), `serde`, `serde_json`, `rfd`
- **Build & Packaging**: `build.rs` + `winresource` (Windows `.exe` version/icon metadata from `assets/icons/LogoMain.ico` and `AS_R6_GIT_SHA` dev version suffix)

## Repository Layout
- `build.rs`: injects `AS_R6_GIT_SHA` for debug builds and compiles Windows `.exe` version/icon resources
- `src/lib.rs`: crate root and `format_app_version` / `app_version_label` helpers
- `src/protocol/` (`mod.rs`, `commands.rs`, `device.rs`): VID/PID discovery, `MI_02` selection, `UsbTopologySnapshot` scanning, 65-byte report builders/parsers, retry state machine, post-burst fresh battery re-read, `R6Device`, `R6DeviceManager`, `MouseState`
- `src/dfu/` (`mod.rs`, `hex_parser.rs`, `manifest.rs`, `updater.rs`): Intel HEX parser, XOR-`0x55` DFU packet builder, `env-models.json` online fetcher, bundled offline `.hex` recovery, single/dual-MCU DFU orchestrators
- `src/ui/` (`mod.rs`, `theme.rs`, `i18n.rs`, `worker.rs`, `dashboard.rs`, `performance.rs`, `buttons.rs`, `macros.rs`, `firmware.rs`, `system.rs`): `eframe::App` (`logic` + `ui` on `eframe 0.37`), non-blocking worker with 1s USB topology hotplug & 2s post-connect/wake battery confirmation, calibrated Cyrillic/monospace fonts, vector charging indicator, `numeric_input` widgets, Demo Mode in **System** tab & disconnected banner, bilingual RU/EN UI
- `src/config.rs`, `src/autostart.rs`, `src/tray.rs`, `src/main.rs`: `%APPDATA%\as-r6\settings.json`, Windows Registry autostart, dynamic 32x32 battery tray icon & menu
- `docs/PROTOCOL.md`, `README.md`, `README.ru.md`: full protocol specification and bilingual documentation

## Hardware & Protocol Invariants (`VID 0x373E`)
- **PIDs**: Wired Mouse `0x0021`, 8K Dongle `0x0022`, Mouse Bootloader `0xB021`, 8K Dongle Bootloader `0xB022`.
- **Interface**: Select `MI_02` (or 65-byte Feature Report collection in DFU mode).
- **Framing**: 65-byte buffer `buf[0..65]`, `buf[0] = 0x00`, `buf[1] = 0xA1` (ACK) in response, `buf[3] = target` (`0x02` mouse, `0x00` dongle AT405 MCU0, `0x01` dongle 820 RF/MCU1), `buf[4] = payload_len`, `buf[5] = category`, `buf[6] = opcode` (`0x80 | op` for GET).
- **NewProtocol = 1**: Profile-scoped commands carry 1-based wire `profile_id` (`1..=4`, mapping to `0..=3` in `MouseState`) at `buf[7]` and value starting at `buf[8]` (`active_dpi_stage` is also 1-based `1..=6` on the wire for `0..=5`; `build_set_dpi_stages` uses fixed `payload_len = 26`).
- **DFU (`0xB0`)**: Intel HEX parsed into contiguous `Vec<u8>`, chunked by 32 bytes, big-endian address at `pkt[8..12]`, payload at `pkt[12..65]` XORed with `0x55`. 8K Receiver flashes MCU0 (`dev_id = 0`, 1ms/1ms/1ms delays) then MCU1 (`dev_id = 1`, 4ms/5ms/5ms delays). `Online` mode automatically falls back to bundled offline `.hex` images on network/HTTP errors, and `enterBL`/`exitBL` feature reports tolerate Windows `ERROR_GEN_FAILURE` (`0x0000001F`) caused by mid-transfer USB resets.

## Worker & UI Invariants
- **USB Hotplug & Battery Confirmation (`src/ui/worker.rs`, `src/protocol/`)**: `DeviceWorker` polls `UsbTopologySnapshot` (`RealHidTransport::scan_usb_topology`, preferring `Wired` > `Wireless8K` > `Disconnected` and tracking `active_device_path`) every `1s` (`TOPOLOGY_POLL_INTERVAL`) independently of `battery_poll_secs`; `R6Device::read_full_state` re-reads battery after the initial burst, and the worker schedules a one-shot fresh battery confirmation `2s` (`BATTERY_SETTLE_DELAY`) after connect or sleep wake.
- **Typography, Widgets & Demo Mode (`src/ui/theme.rs`, `src/ui/mod.rs`, `src/ui/system.rs`, `src/ui/dashboard.rs`)**: Windows UI/monospace fonts (`segoeui.ttf`/`arial.ttf`, `consola.ttf`/`lucon.ttf`) use calibrated `FontTweak::y_offset_factor` (`font_y_offset_factor`) with egui's Cyrillic fallbacks intact; charging state renders via vector `draw_charging_bolt` (`battery_badge`, `battery_bar`); numeric fields use `theme::numeric_input` (keyboard + Up/Down arrow stepping, Enter/blur commit, Escape revert, no resize cursor); and the Demo Mode toggle lives in the **System** tab (and disconnected banner) rather than the top bar.

## Build, Lint & Test Commands (Windows PowerShell)
Always configure `RUSTUP_HOME` and `CARGO_HOME` in the shell session before calling Cargo:
```powershell
$env:RUSTUP_HOME = "D:\Programs\Dev\rustup"
$env:CARGO_HOME = "D:\Programs\Dev\cargo"
$env:PATH = "D:\Programs\Dev\cargo\bin;$env:PATH"
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --test live_hardware -- --ignored --nocapture
cargo build --release
```

## Git Workflow
- `main`: Stable releases only
- `dev`: Integration branch
- `feat/*`: Feature branches off `dev`, merged back to `dev` after tests pass
- Conventional Commits in English (`feat:`, `fix:`, `refactor:`, `test:`, `docs:`, `chore:`)
- Keep `README.md`, `README.ru.md`, `docs/PROTOCOL.md`, and `.agents/AGENTS.md` synchronized with architectural changes.
