//! The GATT service the phone connects to: the Nordic UART Service (NUS).
//! The device advertises as `AirMonitor-XXXX`, where `XXXX` is the last two
//! bytes of its MAC.

/// The Nordic UART Service.
pub const NUS_SERVICE_UUID: &str = "6E400001-B5A3-F393-E0A9-E50E24DCCA9E";
/// RX: the phone writes commands here.
pub const NUS_RX_UUID: &str = "6E400002-B5A3-F393-E0A9-E50E24DCCA9E";
/// TX: the device notifies replies here.
pub const NUS_TX_UUID: &str = "6E400003-B5A3-F393-E0A9-E50E24DCCA9E";
