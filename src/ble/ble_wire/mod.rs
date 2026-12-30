//! The BLE provisioning contract, one file per part:
//!
//! - [`service`]: the GATT service and its UUIDs
//! - [`command`]: every command the phone sends
//! - [`reply`]: every line the device sends back
//! - [`error`]: the codes after `ERROR:`
//!
//! Mirrors `Command`, `Setter`, `Reply`, `DeviceErrorCode` and the NUS UUIDs
//! in `app/lib/ble/ble_wire.dart`; keep the two in step. docs.air-iq.net reads
//! these files from each shipped release, so keep each entry as a `///` doc
//! followed by its `pub const` or table row.
//!
//! Lines are `KEY` or `KEY:value`. Build them with the helpers in [`reply`]
//! rather than `format!` at the call site.

pub mod command;
pub mod error;
pub mod reply;
pub mod service;

pub use error::ErrorCode;

/// Splits a key from its value, as in `SSID:home`.
pub const SEPARATOR: char = ':';
/// Splits the parts of a value, as in `NET:-61,open,Home`.
pub const LIST_SEPARATOR: char = ',';

#[cfg(test)]
mod tests {
    use super::{command, reply, service, ErrorCode};

    /// The one place the wire strings are spelled out. If this fails, the
    /// app (`app/lib/ble/ble_wire.dart`, pinned by `test/ble/ble_wire_test.dart`)
    /// needs the same change, and docs.air-iq.net reads these files.
    #[test]
    fn wire_format_is_unchanged() {
        let uuids = [
            (
                service::NUS_SERVICE_UUID,
                "6E400001-B5A3-F393-E0A9-E50E24DCCA9E",
            ),
            (service::NUS_RX_UUID, "6E400002-B5A3-F393-E0A9-E50E24DCCA9E"),
            (service::NUS_TX_UUID, "6E400003-B5A3-F393-E0A9-E50E24DCCA9E"),
        ];
        for (actual, expected) in uuids {
            assert_eq!(actual, expected);
        }
        // The app's maxCommandBytes; ErrorCode::CommandTooLong's doc says 512.
        assert_eq!(crate::ble::RX_BUFFER_LIMIT, 512);

        let commands = [
            (command::PING, "PING"),
            (command::STATUS, "STATUS"),
            (command::INFO, "INFO"),
            (command::SCAN, "SCAN"),
            (command::READ, "READ"),
            (command::LIVE_ON, "LIVE:ON"),
            (command::LIVE_OFF, "LIVE:OFF"),
            (command::OTA_CHECK, "OTA:CHECK"),
            (command::SAVE, "SAVE"),
            (command::LOAD, "LOAD"),
            (command::CLEAR, "CLEAR"),
            (command::SSID, "SSID"),
            (command::PASS, "PASS"),
            (command::LAT, "LAT"),
            (command::LON, "LON"),
            (command::ADDR, "ADDR"),
            (command::LOCTIME, "LOCTIME"),
            (command::DEVID, "DEVID"),
            (command::DEVKEY, "DEVKEY"),
        ];
        let replies = [
            (reply::PONG, "PONG"),
            (reply::INFO_BEGIN, "INFO_BEGIN"),
            (reply::INFO_END, "INFO_END"),
            (reply::SCAN_BEGIN, "SCAN_BEGIN"),
            (reply::SCAN_END, "SCAN_END"),
            (reply::SAVE_BEGIN, "SAVE_BEGIN"),
            (reply::SAVE_END, "SAVE_END"),
            (reply::LOAD_BEGIN, "LOAD_BEGIN"),
            (reply::LOAD_END, "LOAD_END"),
            (reply::WIFI_CONNECTING, "WIFI_CONNECTING"),
            (reply::SAVE_OK, "SAVE_OK"),
            (reply::CLEARED, "CLEARED all stored config"),
            (reply::OK_LIVE_ON, "OK: live on"),
            (reply::OK_LIVE_OFF, "OK: live off"),
            (reply::OK_OTA_CHECK, "OK: ota check"),
            (reply::OK_PASSWORD_SET, "OK: password set"),
            (reply::OK_DEVICE_KEY_SET, "OK: device key set"),
            (reply::OK_ADDRESS_SET, "OK: address set"),
            (reply::OTA_NONE, "OTA:NONE"),
            (reply::OTA_FAILED, "OTA:FAILED"),
            (reply::OTA_STARTING, "OTA:STARTING"),
            // Field keys, sent as `<KEY>:<value>`.
            (reply::FW, "FW"),
            (reply::MAC, "MAC"),
            (reply::DEVID, "DEVID"),
            (reply::DEVKEY_SET, "DEVKEY_SET"),
            (reply::PASS_SET, "PASS_SET"),
            (reply::WIFI, "WIFI"),
            (reply::SSID, "SSID"),
            (reply::IP, "IP"),
            (reply::LAT, "LAT"),
            (reply::LON, "LON"),
            (reply::LAST_UPLOAD, "LAST_UPLOAD"),
            (reply::NET, "NET"),
            (reply::READING, "READING"),
            (reply::SAVE_FAILED, "SAVE_FAILED"),
            (reply::ERROR, "ERROR"),
            // Values.
            (reply::CONNECTED, "connected"),
            (reply::DISCONNECTED, "disconnected"),
            (reply::NO_IP, "0.0.0.0"),
            (reply::NONE, "none"),
            (reply::OPEN, "open"),
            (reply::SECURED, "secured"),
            (reply::FAILED_WIFI, "WIFI"),
            (reply::FAILED_STORAGE, "STORAGE"),
        ];
        for (actual, expected) in commands.into_iter().chain(replies) {
            assert_eq!(actual, expected);
        }

        assert_eq!(reply::field(reply::FW, "1.2.3"), "FW:1.2.3");
        assert_eq!(reply::flag(reply::DEVKEY_SET, true), "DEVKEY_SET:1");
        assert_eq!(reply::flag(reply::PASS_SET, false), "PASS_SET:0");
        assert_eq!(
            reply::list(reply::NET, &[&-61, &reply::OPEN, &"My, Wifi"]),
            "NET:-61,open,My, Wifi"
        );
        assert_eq!(
            reply::list(reply::LAST_UPLOAD, &[&201, &42]),
            "LAST_UPLOAD:201,42"
        );
        assert_eq!(
            reply::field(reply::LAST_UPLOAD, reply::NONE),
            "LAST_UPLOAD:none"
        );
        assert_eq!(
            reply::field(reply::SAVE_FAILED, reply::FAILED_STORAGE),
            "SAVE_FAILED:STORAGE"
        );
        assert_eq!(
            reply::field(reply::WIFI, reply::wifi(true)),
            "WIFI:connected"
        );
        assert_eq!(reply::field(reply::READING, "{}"), "READING:{}");
        assert_eq!(
            reply::ok_set(command::LAT, "24.860700"),
            "OK: LAT set to 24.860700"
        );
        assert_eq!(reply::ota_starting("1.4.0"), "OTA:STARTING 1.4.0");
        assert_eq!(reply::status(false, None), "WiFi: disconnected IP: 0.0.0.0");
        assert_eq!(
            reply::status(true, Some("10.0.0.7")),
            "WiFi: connected IP: 10.0.0.7"
        );

        let errors = [
            (ErrorCode::Scan, "ERROR:SCAN"),
            (ErrorCode::NoReading, "ERROR:NO_READING"),
            (ErrorCode::Storage, "ERROR:STORAGE"),
            (ErrorCode::CommandTooLong, "ERROR:COMMAND_TOO_LONG"),
            (ErrorCode::InvalidUtf8, "ERROR:INVALID_UTF8"),
            (ErrorCode::InvalidLat, "ERROR:INVALID_LAT"),
            (ErrorCode::InvalidLon, "ERROR:INVALID_LON"),
            (ErrorCode::InvalidAddr, "ERROR:INVALID_ADDR"),
            (ErrorCode::InvalidLocTime, "ERROR:INVALID_LOCTIME"),
            (ErrorCode::UnknownCommand, "ERROR:UNKNOWN_COMMAND"),
        ];
        for (code, expected) in errors {
            assert_eq!(reply::error(code), expected);
        }
        assert_eq!(
            ErrorCode::ALL.to_vec(),
            errors.map(|(code, _)| code).to_vec(),
            "ErrorCode::ALL lists every code once, in order"
        );
    }
}
