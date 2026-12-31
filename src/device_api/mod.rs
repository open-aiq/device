//! The device's side of the backend API: where it sends requests, the
//! routes it calls and the headers that authenticate it. docs.air-iq.net
//! reads this block from each shipped release, so keep each entry as a `///`
//! doc followed by its `pub const`.

/// The backend the firmware talks to unless a development build sets
/// `BACKEND_BASE_URL` (a release refuses to build with it set).
pub const DEFAULT_BACKEND_BASE_URL: &str = "https://api.air-iq.net/api/v1";

/// The backend this build talks to. Every route below is appended to it.
pub const BACKEND_BASE_URL: &str = match option_env!("BACKEND_BASE_URL") {
    Some(value) => value,
    None => DEFAULT_BACKEND_BASE_URL,
};

/// `POST`: the averaged reading, every upload interval.
pub const DATA_PATH: &str = "/data";
/// `POST`: a new location from the app, once.
pub const LOCATION_PATH: &str = "/device/location";
/// `GET`: the approved update job, after each good upload or on `OTA:CHECK`.
pub const OTA_PATH: &str = "/device/ota";
/// `POST`: update progress: `downloading`, `installing`, `succeeded`, `failed`.
pub const OTA_STATUS_PATH: &str = "/device/ota/status";
/// `POST`: a batch of device log entries.
pub const LOGS_PATH: &str = "/device/logs";

/// The device ID from the dashboard, sent on every request.
pub const DEVICE_ID_HEADER: &str = "X-Device-ID";
/// The device key from the dashboard, sent on every request.
pub const DEVICE_KEY_HEADER: &str = "X-Device-Key";
/// The running firmware version (`CARGO_PKG_VERSION`), sent on every request.
pub const FIRMWARE_VERSION_HEADER: &str = "X-Firmware-Version";
/// The screen controller this build is for (`sh1106` or `ssd1306`), sent on
/// every request so updates match the screen.
pub const SCREEN_HEADER: &str = "X-Screen";
/// Sent on every request, so the backend answers in JSON.
pub const ACCEPT_HEADER: &str = "accept";
/// Sent with every request body.
pub const CONTENT_TYPE_HEADER: &str = "content-type";
/// The media type of every request and response body.
pub const JSON_MEDIA_TYPE: &str = "application/json";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    Get,
    Post,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl ApiResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[cfg(target_os = "espidf")]
pub mod esp;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::OledController;

    /// The backend routes and headers, spelled out. If this fails, the
    /// backend's device routes and auth middleware need the same change.
    #[test]
    fn contract_is_unchanged() {
        assert_eq!(DEFAULT_BACKEND_BASE_URL, "https://api.air-iq.net/api/v1");
        let routes = [
            (DATA_PATH, "/data"),
            (LOCATION_PATH, "/device/location"),
            (OTA_PATH, "/device/ota"),
            (OTA_STATUS_PATH, "/device/ota/status"),
            (LOGS_PATH, "/device/logs"),
        ];
        let headers = [
            (DEVICE_ID_HEADER, "X-Device-ID"),
            (DEVICE_KEY_HEADER, "X-Device-Key"),
            (FIRMWARE_VERSION_HEADER, "X-Firmware-Version"),
            (SCREEN_HEADER, "X-Screen"),
            (OledController::Sh1106.name(), "sh1106"),
            (OledController::Ssd1306.name(), "ssd1306"),
            (ACCEPT_HEADER, "accept"),
            (CONTENT_TYPE_HEADER, "content-type"),
            (JSON_MEDIA_TYPE, "application/json"),
        ];
        for (actual, expected) in routes.into_iter().chain(headers) {
            assert_eq!(actual, expected);
        }
    }

    /// Without a BACKEND_BASE_URL override, the firmware talks to the
    /// default backend.
    #[test]
    fn base_url_falls_back_to_the_default() {
        match option_env!("BACKEND_BASE_URL") {
            Some(value) => assert_eq!(BACKEND_BASE_URL, value),
            None => assert_eq!(BACKEND_BASE_URL, DEFAULT_BACKEND_BASE_URL),
        }
    }
}
