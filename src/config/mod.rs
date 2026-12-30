use serde::{Deserialize, Serialize};

/// The provisioning. Saved as JSON (see [`crate::storage`]); a field missing
/// from a saved record loads as its default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    pub ssid: String,
    pub password: String,
    pub lat: f64,
    pub lon: f64,
    pub device_id: String,
    pub device_key: String,
    /// The address that goes with `lat` and `lon`; empty if unknown.
    pub address: String,
    /// When the app took the location, in Unix seconds. 0 means the location
    /// was saved before firmware sent it on its own, so it's never sent.
    pub location_ts: i64,
    /// The backend has confirmed this location.
    pub location_sent: bool,
}

/// The longest address the backend takes, in characters.
pub const ADDRESS_LIMIT: usize = 200;

impl DeviceConfig {
    pub fn has_wifi(&self) -> bool {
        !self.ssid.is_empty()
    }

    pub fn has_device_credentials(&self) -> bool {
        !self.device_id.is_empty() && !self.device_key.is_empty()
    }

    pub fn has_location(&self) -> bool {
        self.lat != 0.0 || self.lon != 0.0
    }

    /// There's a location the backend hasn't confirmed yet.
    pub fn location_pending(&self) -> bool {
        self.has_location() && self.location_ts > 0 && !self.location_sent
    }

    /// Forgets what described the old coordinates. Called when they change,
    /// so an old address or time never goes out with a new place.
    pub fn location_moved(&mut self) {
        self.address.clear();
        self.location_ts = 0;
        self.location_sent = false;
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if !(-90.0..=90.0).contains(&self.lat) {
            return Err(ConfigError::Latitude);
        }
        if !(-180.0..=180.0).contains(&self.lon) {
            return Err(ConfigError::Longitude);
        }
        Ok(())
    }

    pub fn redacted_summary(&self) -> String {
        format!(
            "ssid={} password={} lat={:.6} lon={:.6} device_id={} device_key={}",
            if self.ssid.is_empty() {
                "(none)"
            } else {
                &self.ssid
            },
            if self.password.is_empty() {
                "(none)"
            } else {
                "(set)"
            },
            self.lat,
            self.lon,
            if self.device_id.is_empty() {
                "(none)"
            } else {
                &self.device_id
            },
            if self.device_key.is_empty() {
                "(none)"
            } else {
                "(set)"
            },
        )
    }
}

pub fn wipe_config_on_boot() -> bool {
    option_env!("WIPE_CONFIG_ON_BOOT") == Some("1")
}

pub fn mock_provisioning() -> Option<DeviceConfig> {
    let ssid = option_env!("MOCK_WIFI_SSID")?;
    Some(DeviceConfig {
        ssid: ssid.to_owned(),
        password: option_env!("MOCK_WIFI_PASSWORD")
            .unwrap_or_default()
            .to_owned(),
        lat: option_env!("MOCK_LAT")
            .and_then(|value| value.parse().ok())
            .unwrap_or_default(),
        lon: option_env!("MOCK_LON")
            .and_then(|value| value.parse().ok())
            .unwrap_or_default(),
        device_id: option_env!("MOCK_DEVICE_ID").unwrap_or_default().to_owned(),
        device_key: option_env!("MOCK_DEVICE_KEY")
            .unwrap_or_default()
            .to_owned(),
        ..Default::default()
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    Latitude,
    Longitude,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_coordinates_and_redacts_secrets() {
        let config = DeviceConfig {
            ssid: "office".into(),
            password: "secret".into(),
            lat: 24.86,
            lon: 67.01,
            device_id: "dev_1".into(),
            device_key: "sk_private".into(),
            address: "1 Example Street".into(),
            ..Default::default()
        };
        assert_eq!(config.validate(), Ok(()));
        let summary = config.redacted_summary();
        assert!(!summary.contains("secret"));
        assert!(!summary.contains("sk_private"));
        assert!(summary.contains("password=(set)"));
        assert!(!summary.contains("Example"), "the address stays private");
    }

    #[test]
    fn a_location_is_pending_until_it_is_sent() {
        let mut config = DeviceConfig {
            lat: 24.86,
            lon: 67.01,
            ..Default::default()
        };
        assert!(!config.location_pending(), "saved by older firmware");
        config.location_ts = 1_793_700_000;
        assert!(config.location_pending());
        config.location_sent = true;
        assert!(!config.location_pending());
        config.address = "1 Example Street".into();
        config.location_moved();
        assert_eq!((config.address.as_str(), config.location_ts), ("", 0));
        assert!(!config.location_sent);
    }

    #[test]
    fn rejects_invalid_coordinates() {
        let mut config = DeviceConfig {
            lat: 91.0,
            ..Default::default()
        };
        assert_eq!(config.validate(), Err(ConfigError::Latitude));
        config.lat = 0.0;
        config.lon = -181.0;
        assert_eq!(config.validate(), Err(ConfigError::Longitude));
    }
}
