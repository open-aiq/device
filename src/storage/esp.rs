use esp_idf_svc::{
    nvs::{EspDefaultNvs, EspDefaultNvsPartition, EspNvs},
    sys::{EspError, ESP_FAIL},
};

use crate::storage::{keys::CONFIG_NAMESPACE, KeyValue, RecordStore};

/// Provisioning in NVS namespace `config`, as one record (see [`crate::storage`]).
pub type NvsConfigStore = RecordStore<NvsNamespace>;

impl NvsConfigStore {
    /// If the namespace can't be opened, the store still exists: loading
    /// gives an empty config, so the monitor starts unprovisioned and can be
    /// paired, and saving reports the failure.
    pub fn open(partition: EspDefaultNvsPartition) -> Self {
        let nvs = match EspNvs::new(partition, CONFIG_NAMESPACE, true) {
            Ok(nvs) => Some(nvs),
            Err(error) => {
                log::error!(target: "event::config", "config storage unavailable: {error:?}");
                None
            }
        };
        RecordStore::new(NvsNamespace(nvs))
    }
}

/// One NVS namespace, or `None` if it couldn't be opened.
pub struct NvsNamespace(Option<EspDefaultNvs>);

impl NvsNamespace {
    fn nvs(&self) -> Result<&EspDefaultNvs, EspError> {
        self.0
            .as_ref()
            .ok_or_else(EspError::from_infallible::<ESP_FAIL>)
    }
}

impl KeyValue for NvsNamespace {
    type Error = EspError;

    fn get(&self, key: &str) -> Result<Option<String>, Self::Error> {
        let nvs = self.nvs()?;
        let Some(length) = nvs.str_len(key)? else {
            return Ok(None);
        };
        let mut buffer = vec![0u8; length.max(1)];
        Ok(nvs.get_str(key, &mut buffer)?.map(str::to_owned))
    }

    fn set(&self, key: &str, value: &str) -> Result<(), Self::Error> {
        self.nvs()?.set_str(key, value)
    }

    fn erase_all(&self) -> Result<(), Self::Error> {
        self.nvs()?.erase_all()
    }
}
