use serde::Serialize;

use crate::{
    aqi::compute_us_aqi,
    config::DeviceConfig,
    sensors::{ClimateReading, PmReading, SensorReadings},
    UPLOAD_INTERVAL_MS,
};

#[derive(Default)]
pub struct Aggregator {
    pub pm_count: u32,
    pub climate_count: u32,
    pm1_sum: f64,
    pm25_sum: f64,
    pm10_sum: f64,
    particles_sum: f64,
    temperature_sum: f64,
    humidity_sum: f64,
    heat_index_sum: f64,
}

impl Aggregator {
    pub fn add_pm(&mut self, pm: &PmReading) {
        self.pm_count += 1;
        self.pm1_sum += f64::from(pm.pm1_0);
        self.pm25_sum += f64::from(pm.pm2_5);
        self.pm10_sum += f64::from(pm.pm10_0);
        self.particles_sum += f64::from(pm.particles_0_3um);
    }

    pub fn add_climate(&mut self, climate: &ClimateReading) {
        self.climate_count += 1;
        self.temperature_sum += f64::from(climate.temperature_c);
        self.humidity_sum += f64::from(climate.humidity);
        self.heat_index_sum += f64::from(climate.heat_index_c);
    }

    pub fn complete(&self) -> bool {
        self.pm_count > 0 && self.climate_count > 0
    }

    pub fn mean(&self) -> Option<SensorReadings> {
        if !self.complete() {
            return None;
        }
        let pm = PmReading {
            pm1_0: (self.pm1_sum / f64::from(self.pm_count)).round() as u16,
            pm2_5: (self.pm25_sum / f64::from(self.pm_count)).round() as u16,
            pm10_0: (self.pm10_sum / f64::from(self.pm_count)).round() as u16,
            particles_0_3um: (self.particles_sum / f64::from(self.pm_count)).round() as u16,
        };
        let climate = ClimateReading {
            temperature_c: (self.temperature_sum / f64::from(self.climate_count)) as f32,
            humidity: (self.humidity_sum / f64::from(self.climate_count)) as f32,
            heat_index_c: (self.heat_index_sum / f64::from(self.climate_count)) as f32,
        };
        let aqi = compute_us_aqi(pm.pm2_5, pm.pm10_0);
        Some(SensorReadings {
            pm: Some(pm),
            climate: Some(climate),
            aqi: Some(aqi),
        })
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Serialize)]
struct PmsPayload<'a> {
    pm1_0: u16,
    pm2_5: u16,
    pm10_0: u16,
    provider: &'a str,
}

#[derive(Serialize)]
struct TemperaturePayload<'a> {
    temperature: f32,
    humidity: f32,
    heat_index: f32,
    provider: &'a str,
}

/// The body of `POST /device/location`. The backend refuses unknown fields.
#[derive(Serialize)]
struct LocationPayload<'a> {
    lat: f64,
    lon: f64,
    #[serde(skip_serializing_if = "str::is_empty")]
    address: &'a str,
    ts: i64,
}

/// The saved location, as the backend's location log takes it.
pub fn location_payload(config: &DeviceConfig) -> Result<String, PayloadError> {
    serde_json::to_string(&LocationPayload {
        lat: config.lat,
        lon: config.lon,
        address: &config.address,
        ts: config.location_ts,
    })
    .map_err(|_| PayloadError::Serialize)
}

#[derive(Serialize)]
struct UploadPayload<'a> {
    pms_data: PmsPayload<'a>,
    aqi: u16,
    temperature_data: TemperaturePayload<'a>,
}

pub fn build_payload(readings: &SensorReadings) -> Result<String, PayloadError> {
    let pm = readings.pm.as_ref().ok_or(PayloadError::Incomplete)?;
    let climate = readings.climate.as_ref().ok_or(PayloadError::Incomplete)?;
    let aqi = readings.aqi.ok_or(PayloadError::Incomplete)?;
    let payload = UploadPayload {
        pms_data: PmsPayload {
            pm1_0: pm.pm1_0,
            pm2_5: pm.pm2_5,
            pm10_0: pm.pm10_0,
            provider: "pms5003",
        },
        aqi: aqi.aqi,
        temperature_data: TemperaturePayload {
            temperature: climate.temperature_c,
            humidity: climate.humidity,
            heat_index: climate.heat_index_c,
            provider: "sht30",
        },
    };
    serde_json::to_string(&payload).map_err(|_| PayloadError::Serialize)
}

/// Latest single sample streamed over BLE as `READING:{json}` (keys match the upload payload).
#[derive(Serialize)]
struct LiveReading {
    pm1_0: Option<u16>,
    pm2_5: Option<u16>,
    pm10_0: Option<u16>,
    aqi: Option<u16>,
    temperature: Option<f32>,
    humidity: Option<f32>,
    heat_index: Option<f32>,
    uptime_ms: u64,
}

pub fn live_reading_json(readings: &SensorReadings, uptime_ms: u64) -> String {
    let pm = readings.pm.as_ref();
    let climate = readings.climate.as_ref();
    let round1 = |value: f32| (value * 10.0).round() / 10.0;
    serde_json::to_string(&LiveReading {
        pm1_0: pm.map(|value| value.pm1_0),
        pm2_5: pm.map(|value| value.pm2_5),
        pm10_0: pm.map(|value| value.pm10_0),
        aqi: readings.aqi.map(|value| value.aqi),
        temperature: climate.map(|value| round1(value.temperature_c)),
        humidity: climate.map(|value| round1(value.humidity)),
        heat_index: climate.map(|value| round1(value.heat_index_c)),
        uptime_ms,
    })
    .unwrap_or_else(|_| "{}".to_owned())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PayloadError {
    Incomplete,
    Serialize,
}

/// How an upload went. `http_code` is the HTTP status, `0` when nothing was
/// sent (offline or not set up) and `-1` when the request got no answer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UploadResult {
    pub ok: bool,
    pub http_code: i32,
}

impl UploadResult {
    /// Nothing was sent.
    pub const NOT_SENT: Self = Self {
        ok: false,
        http_code: 0,
    };
    /// The request never got an answer.
    pub const NO_ANSWER: Self = Self {
        ok: false,
        http_code: -1,
    };

    /// The backend answered `status`; only 201 Created means it was stored.
    pub fn from_status(status: u16) -> Self {
        Self {
            ok: status == 201,
            http_code: i32::from(status),
        }
    }
}

/// Whether an upload is due at `now_ms`, given when the last one was tried.
/// `None` (after boot or a new setup) means as soon as there's something to send.
pub fn upload_due(last_try_ms: Option<u64>, now_ms: u64) -> bool {
    last_try_ms.is_none_or(|at| now_ms.saturating_sub(at) >= UPLOAD_INTERVAL_MS)
}

pub trait TelemetrySink {
    type Error;
    fn upload(
        &mut self,
        config: &DeviceConfig,
        readings: &SensorReadings,
    ) -> Result<UploadResult, Self::Error>;
}

#[cfg(target_os = "espidf")]
pub mod esp;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::readings;

    fn sample(pm25: u16, temp: f32) -> SensorReadings {
        readings(
            Some(PmReading {
                pm1_0: 5,
                pm2_5: pm25,
                pm10_0: 18,
                particles_0_3um: 900,
            }),
            Some(ClimateReading {
                temperature_c: temp,
                humidity: 50.0,
                heat_index_c: temp,
            }),
        )
    }

    #[test]
    fn upload_results_and_timing() {
        assert!(UploadResult::from_status(201).ok);
        assert_eq!(UploadResult::from_status(500).http_code, 500);
        assert!(!UploadResult::from_status(200).ok);
        assert_eq!(UploadResult::NOT_SENT, UploadResult::default());
        assert!(upload_due(None, 0));
        assert!(!upload_due(Some(1_000), 1_000 + UPLOAD_INTERVAL_MS - 1));
        assert!(upload_due(Some(1_000), 1_000 + UPLOAD_INTERVAL_MS));
    }

    #[test]
    fn averages_and_resets() {
        let mut aggregator = Aggregator::default();
        for readings in [sample(10, 20.0), sample(20, 30.0)] {
            aggregator.add_pm(readings.pm.as_ref().unwrap());
            aggregator.add_climate(readings.climate.as_ref().unwrap());
        }
        let mean = aggregator.mean().unwrap();
        assert_eq!(mean.pm.unwrap().pm2_5, 15);
        assert_eq!(mean.climate.unwrap().temperature_c, 25.0);
        aggregator.reset();
        assert!(!aggregator.complete());
    }

    #[test]
    fn averages_pm_and_climate_counted_separately() {
        let mut aggregator = Aggregator::default();
        let only = sample(0, 21.0);
        aggregator.add_climate(only.climate.as_ref().unwrap());
        assert!(!aggregator.complete(), "needs at least one PM frame");
        for pm25 in [10, 20, 30] {
            aggregator.add_pm(sample(pm25, 0.0).pm.as_ref().unwrap());
        }
        let mean = aggregator.mean().unwrap();
        assert_eq!(mean.pm.unwrap().pm2_5, 20);
        assert_eq!(mean.climate.unwrap().temperature_c, 21.0);
    }

    #[test]
    fn live_reading_has_backend_keys_and_nulls() {
        let json = live_reading_json(&sample(12, 25.04), 42);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["pm2_5"], 12);
        assert_eq!(value["temperature"], 25.0);
        assert_eq!(value["uptime_ms"], 42);
        assert!(value["aqi"].is_number());
        let empty = live_reading_json(&readings(None, None), 1);
        assert!(empty.contains("\"pm2_5\":null"));
        assert!(!empty.contains('\n'), "must fit on one BLE line");
    }

    /// The `READING:` keys the app reads (`ReadingKey` in
    /// `app/lib/ble/ble_wire.dart`). A missing value is sent as null, never
    /// left out. If this fails, the app needs the same change.
    #[test]
    fn live_reading_keys_are_unchanged() {
        let empty = live_reading_json(&readings(None, None), 1);
        let value: serde_json::Value = serde_json::from_str(&empty).unwrap();
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "aqi",
                "heat_index",
                "humidity",
                "pm10_0",
                "pm1_0",
                "pm2_5",
                "temperature",
                "uptime_ms"
            ]
        );
        for key in [
            "pm1_0",
            "pm2_5",
            "pm10_0",
            "aqi",
            "temperature",
            "humidity",
            "heat_index",
        ] {
            assert!(
                value[key].is_null(),
                "{key} is null when there's no reading"
            );
        }
    }

    #[test]
    fn payload_uses_sht30_and_has_no_location() {
        let json = build_payload(&sample(12, 25.0)).unwrap();
        assert!(json.contains("\"provider\":\"sht30\""));
        assert!(!json.contains("location"));
    }

    /// The backend's `devicelocation.LogRequest`, spelled out.
    #[test]
    fn location_payload_matches_the_backend() {
        let mut config = DeviceConfig {
            lat: 24.86,
            lon: 67.01,
            address: "1 Example Street".into(),
            location_ts: 1_793_700_000,
            ..Default::default()
        };
        assert_eq!(
            location_payload(&config).unwrap(),
            r#"{"lat":24.86,"lon":67.01,"address":"1 Example Street","ts":1793700000}"#
        );
        config.address.clear();
        assert_eq!(
            location_payload(&config).unwrap(),
            r#"{"lat":24.86,"lon":67.01,"ts":1793700000}"#
        );
    }
}
