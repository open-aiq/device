use crate::{
    config::DeviceConfig,
    device_api::{esp::request, Method, DATA_PATH, LOCATION_PATH},
    sensors::SensorReadings,
    telemetry::{build_payload, location_payload, TelemetrySink, UploadResult},
};

/// Sends the saved location to the backend's location log. `ok` means it's
/// stored; a repeat is harmless.
pub fn send_location(config: &DeviceConfig) -> anyhow::Result<UploadResult> {
    let payload =
        location_payload(config).map_err(|error| anyhow::anyhow!("payload error: {error:?}"))?;
    let response = request(config, Method::Post, LOCATION_PATH, Some(&payload))?;
    Ok(UploadResult::from_status(response.status))
}

pub struct EspTelemetrySink;

impl TelemetrySink for EspTelemetrySink {
    type Error = anyhow::Error;

    fn upload(
        &mut self,
        config: &DeviceConfig,
        readings: &SensorReadings,
    ) -> Result<UploadResult, Self::Error> {
        if !config.has_device_credentials() {
            return Ok(UploadResult::NOT_SENT);
        }
        let payload =
            build_payload(readings).map_err(|error| anyhow::anyhow!("payload error: {error:?}"))?;
        let response = request(config, Method::Post, DATA_PATH, Some(&payload))?;
        Ok(UploadResult::from_status(response.status))
    }
}
