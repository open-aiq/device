//! Where the provisioning lives.
//!
//! NVS layout (every name is in [`keys`]):
//!
//! | Namespace | Key | Holds |
//! | --- | --- | --- |
//! | `config` | `cfg` | The whole config as one JSON record |
//! | `config` | `ssid`, `pass`, `lat`, `lon`, `devid`, `devkey` | The same, one key per setting (0.4.5 and earlier) |
//! | `sys` | `boots` | Boot counter; `CLEAR` doesn't touch it |
//!
//! The config is saved as one JSON record under [`CONFIG_KEY`], so a save
//! can't leave half a config behind if power drops partway. Firmware up to
//! 0.4.5 kept one key per setting ([`LEGACY_KEYS`]). On the first boot with
//! this layout, those keys are copied into the record. They're kept, and
//! every save refreshes them, so an update that rolls back to older firmware
//! still finds its settings.
//!
//! If a value can't be read, the monitor starts without it and logs a
//! `config` event; the owner can set it again over BLE.

use core::fmt::Debug;

use crate::config::{ConfigError, DeviceConfig};

pub trait ConfigStore {
    type Error;
    fn load(&self) -> Result<DeviceConfig, Self::Error>;
    fn save(&self, config: &DeviceConfig) -> Result<(), Self::Error>;
    fn clear(&self) -> Result<(), Self::Error>;
}

/// String values in one storage namespace: NVS on the device, a map in tests.
pub trait KeyValue {
    type Error: Debug;
    fn get(&self, key: &str) -> Result<Option<String>, Self::Error>;
    fn set(&self, key: &str, value: &str) -> Result<(), Self::Error>;
    fn erase_all(&self) -> Result<(), Self::Error>;
}

pub mod keys;

pub use keys::{CONFIG_KEY, LEGACY_KEYS};

#[derive(Debug, PartialEq)]
pub enum StoreError<E> {
    Invalid(ConfigError),
    Storage(E),
}

/// A [`ConfigStore`] that keeps the config as one record, over any [`KeyValue`].
pub struct RecordStore<K> {
    kv: K,
}

impl<K: KeyValue> RecordStore<K> {
    pub fn new(kv: K) -> Self {
        Self { kv }
    }

    /// One legacy value, or empty if it can't be read: a bad key costs only
    /// that setting.
    fn legacy_value(&self, key: &str) -> String {
        self.kv
            .get(key)
            .map(Option::unwrap_or_default)
            .unwrap_or_else(|error| {
                log::warn!(target: "event::config", "couldn't read saved {key}: {error:?}");
                String::new()
            })
    }

    fn legacy(&self) -> DeviceConfig {
        let [ssid, pass, lat, lon, devid, devkey] = LEGACY_KEYS.map(|key| self.legacy_value(key));
        DeviceConfig {
            ssid,
            password: pass,
            lat: lat.parse().unwrap_or_default(),
            lon: lon.parse().unwrap_or_default(),
            device_id: devid,
            device_key: devkey,
            ..Default::default()
        }
    }

    fn write_record(&self, config: &DeviceConfig) -> Result<(), K::Error> {
        // A plain struct of strings and numbers always serializes.
        let json = serde_json::to_string(config).unwrap_or_default();
        self.kv.set(CONFIG_KEY, &json)
    }

    fn write_legacy(&self, config: &DeviceConfig) -> Result<(), K::Error> {
        let values = [
            config.ssid.clone(),
            config.password.clone(),
            format!("{:.8}", config.lat),
            format!("{:.8}", config.lon),
            config.device_id.clone(),
            config.device_key.clone(),
        ];
        for (key, value) in LEGACY_KEYS.iter().zip(values) {
            self.kv.set(key, &value)?;
        }
        Ok(())
    }

    /// Reads the legacy keys and, if they hold anything, saves them as a record.
    fn migrate(&self) -> DeviceConfig {
        let config = self.legacy();
        if config != DeviceConfig::default() {
            match self.write_record(&config) {
                Ok(()) => crate::event!("config", "moved saved settings to one record"),
                // Next boot tries again; the legacy keys are still there.
                Err(error) => {
                    log::warn!(target: "event::config", "config record not written: {error:?}")
                }
            }
        }
        config
    }
}

impl<K: KeyValue> ConfigStore for RecordStore<K> {
    type Error = StoreError<K::Error>;

    /// Never fails for a bad or missing value: what can't be read comes back
    /// empty, so the monitor can still be paired and set up.
    fn load(&self) -> Result<DeviceConfig, Self::Error> {
        match self.kv.get(CONFIG_KEY) {
            Ok(Some(json)) => match serde_json::from_str(&json) {
                Ok(config) => Ok(config),
                Err(error) => {
                    log::warn!(target: "event::config", "config record unreadable: {error}");
                    Ok(self.legacy())
                }
            },
            Ok(None) => Ok(self.migrate()),
            Err(error) => {
                log::warn!(target: "event::config", "config record not read: {error:?}");
                Ok(self.legacy())
            }
        }
    }

    fn save(&self, config: &DeviceConfig) -> Result<(), Self::Error> {
        config.validate().map_err(StoreError::Invalid)?;
        self.write_record(config).map_err(StoreError::Storage)?;
        // Only for a rollback to older firmware; the record is what counts.
        if let Err(error) = self.write_legacy(config) {
            log::warn!("legacy config keys not updated: {error:?}");
        }
        Ok(())
    }

    fn clear(&self) -> Result<(), Self::Error> {
        self.kv.erase_all().map_err(StoreError::Storage)
    }
}

#[cfg(target_os = "espidf")]
pub mod esp;

#[cfg(test)]
mod tests {
    use core::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    /// A namespace in memory. Keys in `broken` fail to read; `read_only`
    /// fails every write.
    #[derive(Default)]
    struct Map {
        values: RefCell<BTreeMap<String, String>>,
        broken: Vec<&'static str>,
        read_only: bool,
    }

    impl Map {
        fn with(pairs: &[(&str, &str)]) -> Self {
            let map = Self::default();
            for (key, value) in pairs {
                map.values
                    .borrow_mut()
                    .insert((*key).into(), (*value).into());
            }
            map
        }

        fn value(&self, key: &str) -> Option<String> {
            self.values.borrow().get(key).cloned()
        }
    }

    impl KeyValue for &Map {
        type Error = &'static str;
        fn get(&self, key: &str) -> Result<Option<String>, Self::Error> {
            if self.broken.contains(&key) {
                return Err("corrupt entry");
            }
            Ok(self.value(key))
        }
        fn set(&self, key: &str, value: &str) -> Result<(), Self::Error> {
            if self.read_only {
                return Err("flash full");
            }
            self.values.borrow_mut().insert(key.into(), value.into());
            Ok(())
        }
        fn erase_all(&self) -> Result<(), Self::Error> {
            self.values.borrow_mut().clear();
            Ok(())
        }
    }

    /// What firmware 0.4.5 saved.
    const LEGACY: [(&str, &str); 6] = [
        ("ssid", "Home"),
        ("pass", "secret"),
        ("lat", "24.86070000"),
        ("lon", "67.00110000"),
        ("devid", "dev_1"),
        ("devkey", "sk_1"),
    ];

    fn home() -> DeviceConfig {
        DeviceConfig {
            ssid: "Home".into(),
            password: "secret".into(),
            lat: 24.8607,
            lon: 67.0011,
            device_id: "dev_1".into(),
            device_key: "sk_1".into(),
            ..Default::default()
        }
    }

    #[test]
    fn first_boot_moves_legacy_keys_into_a_record_and_keeps_them() {
        let map = Map::with(&LEGACY);
        let store = RecordStore::new(&map);
        assert_eq!(store.load().unwrap(), home());
        let record: DeviceConfig = serde_json::from_str(&map.value(CONFIG_KEY).unwrap()).unwrap();
        assert_eq!(record, home());
        for (key, value) in LEGACY {
            assert_eq!(
                map.value(key).as_deref(),
                Some(value),
                "{key} kept for a rollback"
            );
        }
        // Later boots read the record.
        map.values.borrow_mut().insert("ssid".into(), "Old".into());
        assert_eq!(store.load().unwrap(), home());
    }

    #[test]
    fn an_empty_device_stays_empty_and_writes_nothing() {
        let map = Map::default();
        assert_eq!(
            RecordStore::new(&map).load().unwrap(),
            DeviceConfig::default()
        );
        assert!(map.values.borrow().is_empty());
    }

    #[test]
    fn a_failed_migration_still_loads_and_retries_next_boot() {
        let map = Map {
            read_only: true,
            ..Map::with(&LEGACY)
        };
        assert_eq!(RecordStore::new(&map).load().unwrap(), home());
        assert_eq!(map.value(CONFIG_KEY), None);
    }

    #[test]
    fn an_unreadable_legacy_key_costs_only_that_setting() {
        let map = Map {
            broken: vec!["pass"],
            ..Map::with(&LEGACY)
        };
        let loaded = RecordStore::new(&map).load().unwrap();
        assert_eq!(
            loaded,
            DeviceConfig {
                password: String::new(),
                ..home()
            }
        );
    }

    #[test]
    fn a_bad_record_falls_back_to_the_legacy_keys() {
        let mut pairs = LEGACY.to_vec();
        pairs.push((CONFIG_KEY, "{not json"));
        let map = Map::with(&pairs);
        assert_eq!(RecordStore::new(&map).load().unwrap(), home());
        let unreadable = Map {
            broken: vec![CONFIG_KEY],
            ..Map::with(&LEGACY)
        };
        assert_eq!(RecordStore::new(&unreadable).load().unwrap(), home());
    }

    #[test]
    fn save_writes_the_record_and_mirrors_the_legacy_keys() {
        let map = Map::default();
        let store = RecordStore::new(&map);
        store.save(&home()).unwrap();
        assert_eq!(store.load().unwrap(), home());
        for (key, value) in LEGACY {
            assert_eq!(map.value(key).as_deref(), Some(value));
        }
    }

    #[test]
    fn save_rejects_bad_coordinates_and_storage_errors() {
        let map = Map::default();
        let bad = DeviceConfig {
            lat: 91.0,
            ..home()
        };
        assert_eq!(
            RecordStore::new(&map).save(&bad),
            Err(StoreError::Invalid(ConfigError::Latitude))
        );
        let full = Map {
            read_only: true,
            ..Map::default()
        };
        assert_eq!(
            RecordStore::new(&full).save(&home()),
            Err(StoreError::Storage("flash full"))
        );
    }

    #[test]
    fn clear_forgets_everything() {
        let map = Map::with(&LEGACY);
        let store = RecordStore::new(&map);
        store.save(&home()).unwrap();
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), DeviceConfig::default());
    }

    #[test]
    fn a_record_missing_newer_fields_still_loads() {
        let map = Map::with(&[(CONFIG_KEY, r#"{"ssid":"Home"}"#)]);
        let loaded = RecordStore::new(&map).load().unwrap();
        assert_eq!(loaded.ssid, "Home");
        assert_eq!(loaded.device_key, "");
    }

    #[test]
    fn a_sent_location_stays_sent_after_a_restart() {
        let map = Map::default();
        let store = RecordStore::new(&map);
        let sent = DeviceConfig {
            address: "1 Example Street".into(),
            location_ts: 1_793_700_000,
            location_sent: true,
            ..home()
        };
        store.save(&sent).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded, sent);
        assert!(!loaded.location_pending());
    }

    /// An update from firmware that sent the location with every reading
    /// must not send it again as if it were new.
    #[test]
    fn a_location_saved_by_older_firmware_is_not_sent() {
        let map = Map::with(&[(CONFIG_KEY, r#"{"lat":24.86,"lon":67.0}"#)]);
        assert!(!RecordStore::new(&map).load().unwrap().location_pending());
    }
}
