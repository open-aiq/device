//! Device -> phone: every fixed line, field key and value the device sends,
//! plus the helpers that build the rest. Each reply is one line ending in `\n`.

use core::fmt::Display;

use super::{ErrorCode, LIST_SEPARATOR, SEPARATOR};

// Whole lines.

/// Answers `PING`.
pub const PONG: &str = "PONG";
/// Opens the `INFO` block.
pub const INFO_BEGIN: &str = "INFO_BEGIN";
/// Closes the `INFO` block.
pub const INFO_END: &str = "INFO_END";
/// Opens the `SCAN` block.
pub const SCAN_BEGIN: &str = "SCAN_BEGIN";
/// Closes the `SCAN` block.
pub const SCAN_END: &str = "SCAN_END";
/// Opens the `SAVE` block.
pub const SAVE_BEGIN: &str = "SAVE_BEGIN";
/// Closes the `SAVE` block.
pub const SAVE_END: &str = "SAVE_END";
/// Opens the `LOAD` block.
pub const LOAD_BEGIN: &str = "LOAD_BEGIN";
/// Closes the `LOAD` block.
pub const LOAD_END: &str = "LOAD_END";
/// `SAVE` stored the config and is joining WiFi.
pub const WIFI_CONNECTING: &str = "WIFI_CONNECTING";
/// `SAVE` joined WiFi; `IP:<ip>` follows.
pub const SAVE_OK: &str = "SAVE_OK";
/// `CLEAR` wiped the provisioning and the BLE bonds.
pub const CLEARED: &str = "CLEARED all stored config";
/// Answers `LIVE:ON`.
pub const OK_LIVE_ON: &str = "OK: live on";
/// Answers `LIVE:OFF`.
pub const OK_LIVE_OFF: &str = "OK: live off";
/// Answers `OTA:CHECK` before the check starts.
pub const OK_OTA_CHECK: &str = "OK: ota check";
/// Answers `PASS:<secret>` without echoing it.
pub const OK_PASSWORD_SET: &str = "OK: password set";
/// Answers `DEVKEY:<key>` without echoing it.
pub const OK_DEVICE_KEY_SET: &str = "OK: device key set";
/// Answers `ADDR:<address>` without echoing it.
pub const OK_ADDRESS_SET: &str = "OK: address set";
/// No update to install, a new image is still being verified, or the job was
/// cancelled.
pub const OTA_NONE: &str = "OTA:NONE";
/// WiFi is down, the check failed, or the install failed.
pub const OTA_FAILED: &str = "OTA:FAILED";
/// An update is installing. Followed by a space and its version.
pub const OTA_STARTING: &str = "OTA:STARTING";

// Field keys, sent as `<KEY>:<value>`.

/// Firmware version.
pub const FW: &str = "FW";
/// MAC address in hex.
pub const MAC: &str = "MAC";
/// Device ID.
pub const DEVID: &str = "DEVID";
/// Whether a device key is saved: `1` or `0`.
pub const DEVKEY_SET: &str = "DEVKEY_SET";
/// Whether a WiFi password is saved: `1` or `0`.
pub const PASS_SET: &str = "PASS_SET";
/// `connected` or `disconnected`.
pub const WIFI: &str = "WIFI";
/// WiFi network name.
pub const SSID: &str = "SSID";
/// IP address, `0.0.0.0` when offline.
pub const IP: &str = "IP";
/// Latitude, 6 decimal places.
pub const LAT: &str = "LAT";
/// Longitude, 6 decimal places.
pub const LON: &str = "LON";
/// `<http status>,<seconds ago>` of the last upload, or `none`.
pub const LAST_UPLOAD: &str = "LAST_UPLOAD";
/// One scanned network: `<rssi>,<open/secured>,<ssid>`.
pub const NET: &str = "NET";
/// A sample as JSON, with the upload's field names, flattened.
pub const READING: &str = "READING";
/// Why `SAVE` failed: `WIFI` or `STORAGE`.
pub const SAVE_FAILED: &str = "SAVE_FAILED";
/// A failure; the value is an [`ErrorCode`].
pub const ERROR: &str = "ERROR";

// Values.

/// WiFi is up.
pub const CONNECTED: &str = "connected";
/// WiFi is down.
pub const DISCONNECTED: &str = "disconnected";
/// The IP while offline.
pub const NO_IP: &str = "0.0.0.0";
/// No upload yet.
pub const NONE: &str = "none";
/// A network with no password.
pub const OPEN: &str = "open";
/// A network with a password.
pub const SECURED: &str = "secured";
/// `SAVE_FAILED:WIFI`: saved, but WiFi didn't connect.
pub const FAILED_WIFI: &str = "WIFI";
/// `SAVE_FAILED:STORAGE`: nothing was saved.
pub const FAILED_STORAGE: &str = "STORAGE";

/// `<KEY>:<value>`.
pub fn field(key: &str, value: impl Display) -> String {
    format!("{key}{SEPARATOR}{value}")
}

/// `<KEY>:1` or `<KEY>:0`.
pub fn flag(key: &str, set: bool) -> String {
    field(key, u8::from(set))
}

/// `<KEY>:<a>,<b>,…`.
pub fn list(key: &str, parts: &[&dyn Display]) -> String {
    let mut value = String::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            value.push(LIST_SEPARATOR);
        }
        value.push_str(&part.to_string());
    }
    field(key, value)
}

/// `OK: <KEY> set to <value>`, the answer to a setter.
pub fn ok_set(key: &str, value: impl Display) -> String {
    format!("OK: {key} set to {value}")
}

/// `OTA:STARTING <version>`.
pub fn ota_starting(version: impl Display) -> String {
    format!("{OTA_STARTING} {version}")
}

/// The `STATUS` answer: `WiFi: <connected|disconnected> IP: <ip>`.
pub fn status(connected: bool, ip: Option<&str>) -> String {
    format!("WiFi: {} IP: {}", wifi(connected), ip.unwrap_or(NO_IP))
}

pub fn wifi(connected: bool) -> &'static str {
    if connected {
        CONNECTED
    } else {
        DISCONNECTED
    }
}

/// `ERROR:<code>`.
pub fn error(code: ErrorCode) -> String {
    field(ERROR, code)
}
