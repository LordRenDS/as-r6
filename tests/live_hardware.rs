use std::time::{Duration, Instant};

use as_r6::protocol::commands::ConnectionMode;
use as_r6::protocol::device::R6DeviceManager;

#[test]
#[ignore = "requires physical AttackShark R6 USB hardware"]
fn live_hardware_read_only_smoke_test() {
    let (mut dev, mode) = R6DeviceManager::connect()
        .expect("AttackShark R6 wired mouse (0x0021) or 8K receiver (0x0022) must be plugged in");

    assert!(
        matches!(mode, ConnectionMode::Wireless8K | ConnectionMode::Wired),
        "expected Wired or Wireless8K connection mode, got {mode:?}"
    );

    let start = Instant::now();
    let state = R6DeviceManager::load_state(&mut dev, mode)
        .expect("non-destructive read_full_state should succeed");
    let elapsed = start.elapsed();

    if mode == ConnectionMode::Wireless8K {
        assert!(
            state.dongle_fw_version.is_some(),
            "8K dongle firmware version must be present in Wireless8K mode"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "Wireless8K load_state took {elapsed:?}, expected < 5s"
        );
    }

    println!("elapsed: {elapsed:?}");
    println!("connection_mode: {:?}", state.connection_mode);
    println!("mouse_asleep: {}", state.mouse_asleep);
    println!("dongle_fw_version: {:?}", state.dongle_fw_version);
    println!("dongle_rf_fw_version: {:?}", state.dongle_rf_fw_version);
    println!("mouse_fw_version: {:?}", state.mouse_fw_version);
    println!("battery: {:?}", state.battery);
    println!("active_profile: {}", state.active_profile);
    println!("active_dpi_stage: {}", state.active_dpi_stage);
    println!("polling_rate: {:?}", state.polling_rate);
    println!("lod: {:?}", state.lod);
    println!("debounce_ms: {}", state.debounce_ms);
    println!("sleep_secs: {}", state.sleep_secs);
    println!("buttons: {:?}", state.buttons);
}
