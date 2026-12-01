use esp_idf_svc::nvs::{EspDefaultNvs, EspDefaultNvsPartition, EspNvs};

use crate::{config::DeviceConfig, storage::ConfigStore};

/// Provisioning in NVS namespace `config`.
///
/// If the namespace can't be opened, the store still exists: loading gives
/// an empty config, so the monitor starts unprovisioned and can be paired,
/// and saving reports the failure.
pub struct NvsConfigStore {
    nvs: Option<EspDefaultNvs>,
}

impl NvsConfigStore {
    pub fn new(partition: EspDefaultNvsPartition) -> Self {
        let nvs = match EspNvs::new(partition, "config", true) {
            Ok(nvs) => Some(nvs),
            Err(error) => {
                log::error!(target: "event::config", "config storage unavailable: {error:?}");
                None
            }
        };
        Self { nvs }
    }

    fn nvs(&self) -> anyhow::Result<&EspDefaultNvs> {
        self.nvs
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("config storage unavailable"))
    }

    /// One saved value, or empty if it can't be read. A bad key costs only
    /// that setting, never the whole config.
    fn string(nvs: &EspDefaultNvs, key: &str) -> String {
        let read = || -> Result<String, esp_idf_svc::sys::EspError> {
            let length = nvs.str_len(key)?.unwrap_or(1);
            let mut buffer = vec![0u8; length];
            Ok(nvs.get_str(key, &mut buffer)?.unwrap_or("").to_owned())
        };
        read().unwrap_or_else(|error| {
            log::warn!(target: "event::config", "couldn't read saved {key}: {error:?}");
            String::new()
        })
    }
}

impl ConfigStore for NvsConfigStore {
    type Error = anyhow::Error;

    fn load(&self) -> Result<DeviceConfig, Self::Error> {
        let nvs = self.nvs()?;
        Ok(DeviceConfig {
            ssid: Self::string(nvs, "ssid"),
            password: Self::string(nvs, "pass"),
            lat: Self::string(nvs, "lat").parse().unwrap_or_default(),
            lon: Self::string(nvs, "lon").parse().unwrap_or_default(),
            device_id: Self::string(nvs, "devid"),
            device_key: Self::string(nvs, "devkey"),
        })
    }

    fn save(&self, config: &DeviceConfig) -> Result<(), Self::Error> {
        config
            .validate()
            .map_err(|error| anyhow::anyhow!("invalid device config: {error:?}"))?;
        let nvs = self.nvs()?;
        nvs.set_str("ssid", &config.ssid)?;
        nvs.set_str("pass", &config.password)?;
        nvs.set_str("lat", &format!("{:.8}", config.lat))?;
        nvs.set_str("lon", &format!("{:.8}", config.lon))?;
        nvs.set_str("devid", &config.device_id)?;
        nvs.set_str("devkey", &config.device_key)?;
        Ok(())
    }

    fn clear(&self) -> Result<(), Self::Error> {
        self.nvs()?.erase_all()?;
        Ok(())
    }
}
