# AttackShark R6 Desktop Utility (`as-r6`)

A lightweight, native Windows desktop configuration and firmware update utility for the **AttackShark R6** wireless gaming mouse and **8K receiver**, written in pure **Rust**.

Designed as a fast, zero-bloat replacement for the stock ~100 MB WinForms/CEF installer and browser-only WebHID configurator:
- **Zero WebView2 / Chromium / Electron overhead** — pure Rust native GUI (`eframe` / `egui`) compiled to a single standalone executable.
- **Native Windows System Tray** — dynamically rendered `32×32` RGBA battery badge (`--` / `0..100%` + charging bolt), color-coded by charge level, with localized RU/EN context menu, profile switching, and `--minimized` autostart (`HKCU\...\Run`).
- **Built-in OTA & Offline DFU Recovery** — 2-mode firmware source UI (**Online Update** fetching `env-models.json` with automatic fallback to bundled verified `.hex` images when offline, plus **Manual (.hex files)**) for both the Mouse MCU and the Dual-MCU 8K Receiver (`AT405` + `820 RF`).

---

## Features

- **Dashboard**: Wired USB / 8K Wireless / Sleep status overview with dynamic 1-second USB topology hotplug detection (`Wired USB` ↔ `8K Receiver` ↔ `Disconnected`) independent of battery polling (`5..=300s`), post-connect/wake fresh battery confirmation with vector charging indicator, firmware version readout, online update notification, quick profile/DPI/polling switches, and interactive 2.4G receiver pairing guide.
- **Sensor & DPI (`PAW3950`)**: 1–6 configurable DPI stages (`50..=42000 DPI`, step `50`), independent X/Y DPI mode, per-stage RGB indicator color picker, polling rate (`125`–`8000 Hz`, automatically marking `2000/4000/8000 Hz` as wireless-only when wired), Lift-Off Distance (`0.7 / 1.0 / 2.0 mm`), click debounce (`0..=30 ms`), wireless sleep presets (`15s..30m` or Off), Motion Sync, Angle Snap, Ripple Control, Tracking Mode, and 8K Dongle LED toggle.
- **Button Remapper**: Remap all 6 physical AttackShark R6 buttons (`Left`, `Right`, `Middle`, `Back`, `Forward`, `DPI Loop`) to mouse clicks, rapid fire-click, keyboard shortcuts, multimedia keys, system power keys, DPI lock, profile cycling, battery indicator, or macro slots.
- **Macro Editor**: Create, reorder, and edit key down/up, modifier, mouse click, scroll, and millisecond delay steps; save locally in `settings.json` or read/write/delete across onboard mouse slots `1..=29`.
- **Firmware OTA/DFU**: Safe state-machine flashing with 32-byte XOR-`0x55` payload encoding and byte-for-byte flash verification for Mouse R6 (`0x0021` ↔ `0xB021`) and Dual-MCU 8K Receiver (`0x0022` ↔ `0xB022`).
- **System & Demo Mode**: Bilingual **Russian / English** interface with calibrated Cyrillic/monospace font baseline alignment, clean keyboard/arrow-step numeric inputs (no resize cursor), JSON profile export/import, profile/factory resets with confirmation, and an offline **Demo Mode** toggle in the **System** tab and disconnected banner (rather than the top bar) to explore all features without hardware plugged in.

---

## Architecture

```text
build.rs                    # Injects dev git SHA (AS_R6_GIT_SHA) and Windows .exe version/icon resources
src/
├── main.rs                 # GUI entry point, CLI flags (--minimized), tray & native window setup
├── lib.rs                  # Library root exporting protocol, dfu, tray, autostart, config, ui, and version labels
├── config.rs               # Persistent %APPDATA%\as-r6\settings.json & CLI parser
├── autostart.rs            # Windows Registry HKCU\...\Run integration (--minimized)
├── tray.rs                 # Dynamic 32x32 RGBA battery icon renderer & Win32 tray menu
├── protocol/
│   ├── mod.rs              # VID/PIDs, MI_02 & USB topology scan, HidTransport & MockHidTransport
│   ├── commands.rs         # Pure 65-byte HID packet builders, button/macro codecs, parsers
│   └── device.rs           # Retry/busy-poll state machine, fresh battery re-read, R6Device, R6DeviceManager, MouseState
├── dfu/
│   ├── mod.rs              # DFU target, phase, progress, and error types
│   ├── hex_parser.rs       # Strict Intel HEX parser + 32-byte XOR-0x55 packet builder
│   ├── manifest.rs         # Online env-models.json fetcher & bundled offline R6 .hex images
│   └── updater.rs          # Mouse & Dual-MCU 8K Receiver DFU orchestrators (HidOpener trait)
└── ui/
    ├── mod.rs              # AsR6App (eframe::App), top status bar, tray polling, minimize-to-tray lifecycle
    ├── theme.rs            # Dark palette, calibrated Cyrillic/mono fonts, vector bolt & numeric inputs
    ├── i18n.rs             # Bilingual Ru / En localization strings
    ├── worker.rs           # Background HID/DFU/Demo worker, 1s USB hotplug & battery confirmation
    ├── dashboard.rs        # Device overview, disconnected Demo shortcut, quick controls & 2.4G pairing modal
    ├── performance.rs      # DPI stages, RGB colors, polling rate, LOD, debounce, sensor flags
    ├── buttons.rs          # Button remapping editor
    ├── macros.rs           # Macro timeline editor & device slot manager
    ├── firmware.rs         # OTA/DFU firmware update UI
    └── system.rs           # Tray/autostart preferences, Demo Mode toggle, JSON export/import, resets

assets/
├── firmware/R6/            # Verified bundled R6 mouse & 8K receiver .hex recovery images
└── icons/                  # Device artwork and application icons
docs/
└── PROTOCOL.md             # Complete AttackShark R6 HID & DFU protocol specification
```

---

## Building & Testing (Windows PowerShell)

Requires **Rust 1.88+** (`edition = "2024"`, declarative `[lints]` with `unsafe_code = "forbid"` + Clippy `pedantic`, and an optimized `[profile.release]` with thin LTO and symbol stripping). Make sure Rust (`cargo` / `rustc`) is configured in your environment:

```powershell
$env:RUSTUP_HOME = "D:\Programs\Dev\rustup"
$env:CARGO_HOME = "D:\Programs\Dev\cargo"
$env:PATH = "D:\Programs\Dev\cargo\bin;$env:PATH"

# Formatting & strict lints
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# Run full unit & mock-protocol/DFU test suite
cargo test

# Optional read-only live USB hardware smoke test (requires physical R6 mouse or 8K dongle)
cargo test --test live_hardware -- --ignored --nocapture

# Build optimized standalone binary (target\release\as-r6.exe)
cargo build --release
```

### Launching
- Normal GUI launch: `.\target\release\as-r6.exe`
- Start minimized directly in system tray: `.\target\release\as-r6.exe --minimized` (or `-m`)

---

## Firmware Update Safety Notes

1. **Mouse Firmware DFU (`0x0021` ↔ `0xB021`)**: Always connect the AttackShark R6 mouse **directly via USB cable** before starting a mouse firmware update.
2. **8K Receiver Dual-MCU DFU (`0x0022` ↔ `0xB022`)**: Do **not** unplug the 8K receiver until both `AT405 (MCU0)` and `820 RF (MCU1)` phases report completion.
3. If an interruption occurs, re-flash via **Online Update** (which automatically falls back to bundled verified `.hex` firmware offline) or pick local `.hex` files in **Manual (.hex files)** mode.

---

## License

Licensed under the [MIT License](Cargo.toml).
