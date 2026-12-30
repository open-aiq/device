//! Phone -> device: every command line the phone can send.
//!
//! A command is matched in any letter case (`info` works like `INFO`); a
//! setter's value keeps its case. Each doc comment's `Reply:` line lists the
//! lines the device sends back, in order.

/// Checks the link is alive.
/// Reply: `PONG`.
pub const PING: &str = "PING";

/// One-line WiFi summary.
/// Reply: `WiFi: connected IP: <ip>`, or `WiFi: disconnected IP: 0.0.0.0`.
pub const STATUS: &str = "STATUS";

/// Everything the app shows about the monitor.
/// Reply: `INFO_BEGIN`, `FW:<ver>`, `MAC:<hex>`, `DEVID:<id>`, `DEVKEY_SET:0/1`,
/// `WIFI:connected/disconnected`, `SSID:<ssid>`, `IP:<ip>`,
/// `LAST_UPLOAD:<http>,<secs ago>` or `LAST_UPLOAD:none`, `INFO_END`.
pub const INFO: &str = "INFO";

/// Lists nearby WiFi networks, strongest first, at most 15.
/// Reply: `SCAN_BEGIN`, `NET:<rssi>,<open/secured>,<ssid>` per network (the
/// SSID may contain commas), `SCAN_END`. If the scan fails: `SCAN_BEGIN`,
/// `ERROR:SCAN`, `SCAN_END`.
pub const SCAN: &str = "SCAN";

/// The latest 20 s sample, with PM from the latest burst.
/// Reply: `READING:{json}`, or `ERROR:NO_READING`.
pub const READ: &str = "READ";

/// Streams every new sample until `LIVE:OFF` or disconnect.
/// Reply: `OK: live on`, then `READING:{json}` after every sample.
pub const LIVE_ON: &str = "LIVE:ON";

/// Stops the live stream.
/// Reply: `OK: live off`.
pub const LIVE_OFF: &str = "LIVE:OFF";

/// Checks the backend for an approved update and installs it.
/// Reply: `OK: ota check`, then `OTA:NONE` (nothing to install, or a new image
/// is still being verified), `OTA:STARTING <ver>`, or `OTA:FAILED` (WiFi is
/// down, or the check failed). After `OTA:STARTING`, `OTA:NONE` follows if the
/// job was cancelled, or `OTA:FAILED` if the install failed; a good install
/// reboots instead.
pub const OTA_CHECK: &str = "OTA:CHECK";

/// Saves the setters to storage and reconnects WiFi. Credentials are saved
/// even when WiFi then fails.
/// Reply: `SAVE_BEGIN`, then `WIFI_CONNECTING` and `SAVE_OK` + `IP:<ip>` or
/// `SAVE_FAILED:WIFI`; or `SAVE_FAILED:STORAGE` with no `WIFI_CONNECTING`;
/// then `SAVE_END`.
pub const SAVE: &str = "SAVE";

/// The saved provisioning, secrets as set/unset flags.
/// Reply: `LOAD_BEGIN`, `SSID:`, `PASS_SET:0/1`, `LAT:`, `LON:`, `DEVID:`,
/// `DEVKEY_SET:0/1`, `LOAD_END`.
pub const LOAD: &str = "LOAD";

/// Factory reset: wipes the provisioning and every BLE bond.
/// Reply: `CLEARED all stored config`, or `ERROR:STORAGE` if the wipe failed.
pub const CLEAR: &str = "CLEAR";

// Setters, sent as `<KEY>:<value>`. They change RAM only; `SAVE` persists them.

/// WiFi network name.
/// Reply: `OK: SSID set to <name>`.
pub const SSID: &str = "SSID";

/// WiFi password. Never echoed.
/// Reply: `OK: password set`.
pub const PASS: &str = "PASS";

/// Latitude in degrees. A new latitude or longitude clears `ADDR` and
/// `LOCTIME`, so send those after both.
/// Reply: `OK: LAT set to <6dp>`, or `ERROR:INVALID_LAT`.
pub const LAT: &str = "LAT";

/// Longitude in degrees.
/// Reply: `OK: LON set to <6dp>`, or `ERROR:INVALID_LON`.
pub const LON: &str = "LON";

/// The address of that place, at most 200 characters. Optional, and never
/// echoed.
/// Reply: `OK: address set`, or `ERROR:INVALID_ADDR`.
pub const ADDR: &str = "ADDR";

/// When the phone took the location, in Unix seconds. After `SAVE`, the
/// device sends the location to the backend once.
/// Reply: `OK: LOCTIME set to <seconds>`, or `ERROR:INVALID_LOCTIME`.
pub const LOCTIME: &str = "LOCTIME";

/// The device ID from the dashboard (`dev_...`).
/// Reply: `OK: DEVID set to <id>`.
pub const DEVID: &str = "DEVID";

/// The device key from the dashboard (`sk_...`). Never echoed.
/// Reply: `OK: device key set`.
pub const DEVKEY: &str = "DEVKEY";
