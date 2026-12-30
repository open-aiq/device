//! Answers one BLE command. The replies are the wire format the app reads
//! (`app/lib/ble/ble_wire.dart` and `protocol.dart`), so the tests here spell
//! them out.

use crate::{
    ble::{command, reply, BleTransport, Command, ErrorCode, FrameError},
    config::DeviceConfig,
    sensors::SensorReadings,
    storage::ConfigStore,
    telemetry::{live_reading_json, UploadResult},
    wifi::WifiPort,
    FIRMWARE_VERSION,
};

/// What the handler reads from the main loop.
pub struct Context<'a> {
    pub latest: Option<&'a SensorReadings>,
    pub last_upload: Option<(UploadResult, u64)>,
    /// Factory MAC as 12 hex digits.
    pub mac: &'a str,
    pub now_ms: u64,
}

/// Side effects the main loop carries out after a command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Nothing,
    /// The config was saved (WiFi may or may not have connected).
    Saved,
    /// Provisioning was wiped; the bonds go next.
    Cleared,
    Live(bool),
    /// `OK: ota check` went out; the main loop answers the rest.
    OtaCheck,
}

/// Sends one line, logging rather than failing: a dropped phone is no reason
/// to stop.
pub fn send<B>(ble: &mut B, message: &str)
where
    B: BleTransport,
    B::Error: core::fmt::Debug,
{
    if let Err(error) = ble.send_line(message) {
        log::warn!("BLE send failed: {error:?}");
    }
}

/// Answers `command`. Setters change `config` in RAM; `SAVE` persists it.
pub fn handle<B, S, W>(
    command: Command,
    ble: &mut B,
    store: &S,
    wifi: &mut W,
    config: &mut DeviceConfig,
    context: &Context<'_>,
) -> Outcome
where
    B: BleTransport,
    B::Error: core::fmt::Debug,
    S: ConfigStore,
    S::Error: core::fmt::Debug,
    W: WifiPort,
    W::Error: core::fmt::Debug,
{
    let mut send = |message: &str| send(ble, message);
    match command {
        Command::Ping => send(reply::PONG),
        Command::Status => {
            let status = wifi.status();
            send(&reply::status(status.connected, status.ip.as_deref()));
        }
        Command::Info => {
            let status = wifi.status();
            send(reply::INFO_BEGIN);
            send(&reply::field(reply::FW, FIRMWARE_VERSION));
            send(&reply::field(reply::MAC, context.mac));
            send(&reply::field(reply::DEVID, &config.device_id));
            send(&reply::flag(
                reply::DEVKEY_SET,
                !config.device_key.is_empty(),
            ));
            send(&reply::field(reply::WIFI, reply::wifi(status.connected)));
            send(&reply::field(reply::SSID, &config.ssid));
            send(&reply::field(
                reply::IP,
                status.ip.as_deref().unwrap_or(reply::NO_IP),
            ));
            match context.last_upload {
                Some((result, at)) => send(&reply::list(
                    reply::LAST_UPLOAD,
                    &[
                        &result.http_code,
                        &(context.now_ms.saturating_sub(at) / 1_000),
                    ],
                )),
                None => send(&reply::field(reply::LAST_UPLOAD, reply::NONE)),
            }
            send(reply::INFO_END);
        }
        Command::Scan => {
            send(reply::SCAN_BEGIN);
            match wifi.scan() {
                Ok(networks) => {
                    for network in networks {
                        send(&network.ble_line());
                    }
                }
                Err(error) => {
                    log::warn!("WiFi scan failed: {error:?}");
                    send(&reply::error(ErrorCode::Scan));
                }
            }
            send(reply::SCAN_END);
        }
        Command::Read => match context.latest {
            Some(latest) => send(&reply::field(
                reply::READING,
                live_reading_json(latest, context.now_ms),
            )),
            None => send(&reply::error(ErrorCode::NoReading)),
        },
        Command::Live(enabled) => {
            send(if enabled {
                reply::OK_LIVE_ON
            } else {
                reply::OK_LIVE_OFF
            });
            return Outcome::Live(enabled);
        }
        Command::OtaCheck => {
            send(reply::OK_OTA_CHECK);
            return Outcome::OtaCheck;
        }
        Command::SetSsid(value) => {
            config.ssid = value;
            send(&reply::ok_set(command::SSID, &config.ssid));
        }
        Command::SetPassword(value) => {
            config.password = value;
            send(reply::OK_PASSWORD_SET);
        }
        Command::SetLatitude(value) => {
            config.lat = value;
            config.location_moved();
            send(&reply::ok_set(command::LAT, format!("{:.6}", config.lat)));
        }
        Command::SetLongitude(value) => {
            config.lon = value;
            config.location_moved();
            send(&reply::ok_set(command::LON, format!("{:.6}", config.lon)));
        }
        Command::SetAddress(value) => {
            config.address = value;
            send(reply::OK_ADDRESS_SET);
        }
        Command::SetLocationTime(value) => {
            config.location_ts = value;
            config.location_sent = false;
            send(&reply::ok_set(command::LOCTIME, config.location_ts));
        }
        Command::SetDeviceId(value) => {
            config.device_id = value;
            send(&reply::ok_set(command::DEVID, &config.device_id));
        }
        Command::SetDeviceKey(value) => {
            config.device_key = value;
            send(reply::OK_DEVICE_KEY_SET);
        }
        Command::Save => {
            send(reply::SAVE_BEGIN);
            let saved = match store.save(config) {
                Ok(()) => {
                    send(reply::WIFI_CONNECTING);
                    match wifi.connect(config) {
                        Ok(true) => {
                            send(reply::SAVE_OK);
                            send(&reply::field(
                                reply::IP,
                                wifi.status().ip.as_deref().unwrap_or(reply::NO_IP),
                            ));
                        }
                        _ => send(&reply::field(reply::SAVE_FAILED, reply::FAILED_WIFI)),
                    }
                    true
                }
                Err(error) => {
                    log::error!("Config save failed: {error:?}");
                    send(&reply::field(reply::SAVE_FAILED, reply::FAILED_STORAGE));
                    false
                }
            };
            send(reply::SAVE_END);
            if saved {
                return Outcome::Saved;
            }
        }
        Command::Load => {
            send(reply::LOAD_BEGIN);
            send(&reply::field(reply::SSID, &config.ssid));
            send(&reply::flag(reply::PASS_SET, !config.password.is_empty()));
            send(&reply::field(reply::LAT, format!("{:.6}", config.lat)));
            send(&reply::field(reply::LON, format!("{:.6}", config.lon)));
            send(&reply::field(reply::DEVID, &config.device_id));
            send(&reply::flag(
                reply::DEVKEY_SET,
                !config.device_key.is_empty(),
            ));
            send(reply::LOAD_END);
        }
        Command::Clear => match store.clear() {
            Ok(()) => {
                *config = DeviceConfig::default();
                send(reply::CLEARED);
                return Outcome::Cleared;
            }
            Err(error) => {
                log::error!("Config clear failed: {error:?}");
                send(&reply::error(ErrorCode::Storage));
            }
        },
        Command::ProtocolError(FrameError::TooLong) => {
            send(&reply::error(ErrorCode::CommandTooLong))
        }
        Command::ProtocolError(FrameError::Utf8) => send(&reply::error(ErrorCode::InvalidUtf8)),
        Command::Invalid(code) => send(&reply::error(code)),
        Command::Unknown => send(&reply::error(ErrorCode::UnknownCommand)),
    }
    Outcome::Nothing
}

#[cfg(test)]
mod tests {
    use core::cell::RefCell;

    use super::*;
    use crate::{
        ble::parse_command,
        wifi::{WifiNetwork, WifiStatus},
    };

    #[derive(Default)]
    struct Phone(Vec<String>);

    impl BleTransport for Phone {
        type Error = ();
        fn send_line(&mut self, message: &str) -> Result<(), ()> {
            self.0.push(message.to_owned());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Store {
        saved: RefCell<Option<DeviceConfig>>,
        broken: bool,
    }

    impl ConfigStore for Store {
        type Error = &'static str;
        fn load(&self) -> Result<DeviceConfig, Self::Error> {
            Ok(self.saved.borrow().clone().unwrap_or_default())
        }
        fn save(&self, config: &DeviceConfig) -> Result<(), Self::Error> {
            if self.broken {
                return Err("broken");
            }
            *self.saved.borrow_mut() = Some(config.clone());
            Ok(())
        }
        fn clear(&self) -> Result<(), Self::Error> {
            if self.broken {
                return Err("broken");
            }
            *self.saved.borrow_mut() = None;
            Ok(())
        }
    }

    #[derive(Default)]
    struct Wifi {
        status: WifiStatus,
        joins: bool,
        scan_fails: bool,
    }

    impl WifiPort for Wifi {
        type Error = &'static str;
        fn connect(&mut self, _: &DeviceConfig) -> Result<bool, Self::Error> {
            if self.joins {
                self.status = WifiStatus {
                    connected: true,
                    ip: Some("10.0.0.7".into()),
                    rssi: Some(-60),
                };
            }
            Ok(self.joins)
        }
        fn status(&self) -> WifiStatus {
            self.status.clone()
        }
        fn scan(&mut self) -> Result<Vec<WifiNetwork>, Self::Error> {
            if self.scan_fails {
                return Err("radio busy");
            }
            Ok(vec![WifiNetwork {
                ssid: "Home".into(),
                rssi: -50,
                secured: true,
            }])
        }
    }

    const CONTEXT: Context<'static> = Context {
        latest: None,
        last_upload: None,
        mac: "AABBCCDDEEFF",
        now_ms: 10_000,
    };

    /// Runs each line as a command and returns the replies and the last outcome.
    fn run(lines: &[&str], store: &Store, wifi: &mut Wifi) -> (Vec<String>, Outcome) {
        let mut phone = Phone::default();
        let mut config = DeviceConfig::default();
        let mut outcome = Outcome::Nothing;
        for line in lines {
            outcome = handle(
                parse_command(line),
                &mut phone,
                store,
                wifi,
                &mut config,
                &CONTEXT,
            );
        }
        (phone.0, outcome)
    }

    #[test]
    fn info_lists_every_field_in_order() {
        let (replies, _) = run(
            &["DEVID:dev_1", "INFO"],
            &Store::default(),
            &mut Wifi::default(),
        );
        assert_eq!(
            replies[1..],
            [
                "INFO_BEGIN",
                &format!("FW:{FIRMWARE_VERSION}"),
                "MAC:AABBCCDDEEFF",
                "DEVID:dev_1",
                "DEVKEY_SET:0",
                "WIFI:disconnected",
                "SSID:",
                "IP:0.0.0.0",
                "LAST_UPLOAD:none",
                "INFO_END",
            ]
        );
    }

    #[test]
    fn save_persists_then_joins_wifi() {
        let store = Store::default();
        let mut wifi = Wifi {
            joins: true,
            ..Wifi::default()
        };
        let (replies, outcome) = run(&["SSID:Home", "PASS:secret", "SAVE"], &store, &mut wifi);
        assert_eq!(
            replies,
            [
                "OK: SSID set to Home",
                "OK: password set",
                "SAVE_BEGIN",
                "WIFI_CONNECTING",
                "SAVE_OK",
                "IP:10.0.0.7",
                "SAVE_END",
            ]
        );
        assert_eq!(outcome, Outcome::Saved);
        assert_eq!(store.saved.borrow().as_ref().unwrap().password, "secret");
    }

    #[test]
    fn a_new_location_is_saved_ready_to_send() {
        let store = Store::default();
        let (replies, _) = run(
            &[
                "LAT:24.8607",
                "LON:67.0011",
                "ADDR:1 Example Street",
                "LOCTIME:1793700000",
                "SAVE",
            ],
            &store,
            &mut Wifi::default(),
        );
        assert_eq!(
            replies[..4],
            [
                "OK: LAT set to 24.860700",
                "OK: LON set to 67.001100",
                "OK: address set",
                "OK: LOCTIME set to 1793700000",
            ]
        );
        let saved = store.saved.borrow().clone().unwrap();
        assert_eq!(saved.address, "1 Example Street");
        assert!(saved.location_pending());
    }

    #[test]
    fn moving_drops_the_old_address_and_time() {
        let store = Store::default();
        run(
            &[
                "LAT:24.8607",
                "ADDR:1 Example Street",
                "LOCTIME:1793700000",
                "LON:67.0011",
                "SAVE",
            ],
            &store,
            &mut Wifi::default(),
        );
        let saved = store.saved.borrow().clone().unwrap();
        assert_eq!(saved.address, "");
        assert!(!saved.location_pending());
    }

    #[test]
    fn save_reports_wifi_and_storage_failures() {
        let (replies, outcome) = run(&["SAVE"], &Store::default(), &mut Wifi::default());
        assert_eq!(
            replies,
            [
                "SAVE_BEGIN",
                "WIFI_CONNECTING",
                "SAVE_FAILED:WIFI",
                "SAVE_END"
            ]
        );
        assert_eq!(outcome, Outcome::Saved, "credentials are kept anyway");

        let broken = Store {
            broken: true,
            ..Store::default()
        };
        let (replies, outcome) = run(&["SAVE"], &broken, &mut Wifi::default());
        assert_eq!(replies, ["SAVE_BEGIN", "SAVE_FAILED:STORAGE", "SAVE_END"]);
        assert_eq!(outcome, Outcome::Nothing);
    }

    #[test]
    fn clear_and_its_failure() {
        let (replies, outcome) = run(&["CLEAR"], &Store::default(), &mut Wifi::default());
        assert_eq!(replies, ["CLEARED all stored config"]);
        assert_eq!(outcome, Outcome::Cleared);
        let broken = Store {
            broken: true,
            ..Store::default()
        };
        let (replies, outcome) = run(&["CLEAR"], &broken, &mut Wifi::default());
        assert_eq!(replies, ["ERROR:STORAGE"]);
        assert_eq!(outcome, Outcome::Nothing);
    }

    #[test]
    fn scan_is_framed_even_when_it_fails() {
        let (replies, _) = run(&["SCAN"], &Store::default(), &mut Wifi::default());
        assert_eq!(replies, ["SCAN_BEGIN", "NET:-50,secured,Home", "SCAN_END"]);
        let mut busy = Wifi {
            scan_fails: true,
            ..Wifi::default()
        };
        let (replies, _) = run(&["SCAN"], &Store::default(), &mut busy);
        assert_eq!(replies, ["SCAN_BEGIN", "ERROR:SCAN", "SCAN_END"]);
    }

    #[test]
    fn small_commands_and_errors() {
        let (replies, outcome) = run(
            &[
                "ping",
                "STATUS",
                "READ",
                "LOAD",
                "LAT:91",
                "hello",
                "OTA:CHECK",
            ],
            &Store::default(),
            &mut Wifi::default(),
        );
        assert_eq!(
            replies,
            [
                "PONG",
                "WiFi: disconnected IP: 0.0.0.0",
                "ERROR:NO_READING",
                "LOAD_BEGIN",
                "SSID:",
                "PASS_SET:0",
                "LAT:0.000000",
                "LON:0.000000",
                "DEVID:",
                "DEVKEY_SET:0",
                "LOAD_END",
                "ERROR:INVALID_LAT",
                "ERROR:UNKNOWN_COMMAND",
                "OK: ota check",
            ]
        );
        assert_eq!(outcome, Outcome::OtaCheck);
    }

    #[test]
    fn protocol_errors_have_their_own_codes() {
        let mut phone = Phone::default();
        for error in [FrameError::TooLong, FrameError::Utf8] {
            handle(
                Command::ProtocolError(error),
                &mut phone,
                &Store::default(),
                &mut Wifi::default(),
                &mut DeviceConfig::default(),
                &CONTEXT,
            );
        }
        assert_eq!(phone.0, ["ERROR:COMMAND_TOO_LONG", "ERROR:INVALID_UTF8"]);
    }
}
