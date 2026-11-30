use crate::{
    config::DeviceConfig,
    device_api::{esp::request, Method, DATA_PATH},
    sensors::SensorReadings,
    telemetry::{build_payload, TelemetrySink, UploadResult},
};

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
        let payload = build_payload(readings, config)
            .map_err(|error| anyhow::anyhow!("payload error: {error:?}"))?;
        let response = request(config, Method::Post, DATA_PATH, Some(&payload))?;
        Ok(UploadResult::from_status(response.status))
    }
}
