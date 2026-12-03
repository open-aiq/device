pub mod aqi;
pub mod ble;
#[cfg(target_os = "espidf")]
pub mod board;
pub mod buttons;
pub mod config;
pub mod device_api;
pub mod devlog;
pub mod display;
pub mod led;
pub mod lines;
pub mod ota;
#[cfg(test)]
mod readme;
pub mod selftest;
pub mod sensors;
pub mod storage;
pub mod telemetry;
pub mod wifi;

pub use sensors::schedule::{CLIMATE_INTERVAL_MS, UPLOAD_INTERVAL_MS};
/// Firmware version reported over BLE (`FW:`) and HTTP (`X-Firmware-Version`).
pub const FIRMWARE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Milliseconds since power-on: the one clock the main loop, the LED and the
/// device logs share.
#[cfg(target_os = "espidf")]
pub fn uptime_ms() -> u64 {
    (unsafe { esp_idf_svc::sys::esp_timer_get_time() } / 1_000) as u64
}
