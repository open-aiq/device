//! Every NVS namespace and key the firmware uses, in one place.
//! docs.air-iq.net reads this file from each shipped release, so keep each
//! entry as a `///` doc followed by its `pub const`.

/// Namespace holding the provisioning. `CLEAR` erases all of it.
pub const CONFIG_NAMESPACE: &str = "config";

/// Key in [`CONFIG_NAMESPACE`] holding the whole config as one JSON record.
pub const CONFIG_KEY: &str = "cfg";

/// Keys in [`CONFIG_NAMESPACE`] from firmware 0.4.5 and earlier, one per
/// setting: SSID, password, latitude, longitude, device ID and device key.
/// Still written on every save, so a rollback to old firmware finds them.
pub const LEGACY_KEYS: [&str; 6] = ["ssid", "pass", "lat", "lon", "devid", "devkey"];

/// Namespace for system counters. Separate from [`CONFIG_NAMESPACE`], so
/// `CLEAR` doesn't reset it.
pub const SYS_NAMESPACE: &str = "sys";

/// Key in [`SYS_NAMESPACE`]: a `u32` boot counter, sent with every device log
/// entry as `boot_count`.
pub const BOOT_COUNT_KEY: &str = "boots";

#[cfg(test)]
mod tests {
    use super::*;

    /// Renaming any of these strands what a monitor already saved, and a
    /// rollback to older firmware would lose its settings.
    #[test]
    fn layout_is_unchanged() {
        assert_eq!(CONFIG_NAMESPACE, "config");
        assert_eq!(CONFIG_KEY, "cfg");
        assert_eq!(
            LEGACY_KEYS,
            ["ssid", "pass", "lat", "lon", "devid", "devkey"]
        );
        assert_eq!(SYS_NAMESPACE, "sys");
        assert_eq!(BOOT_COUNT_KEY, "boots");
    }
}
