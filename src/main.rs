use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{delay::FreeRtos, peripherals::Peripherals},
    nvs::EspDefaultNvsPartition,
    sntp::EspSntp,
    sys,
};

use device_rust::{
    ble::{
        esp::NimbleTransport,
        handler::{self, send, Context, Outcome},
        reply, BleEvent, PairingAction, PairingWindow,
    },
    board::Board,
    buttons::{esp::EspButtons, ButtonEvent, ButtonSource, CombinedButtons},
    config::{mock_provisioning, wipe_config_on_boot, DeviceConfig},
    devlog,
    display::{
        format_passkey, DisplayPort, OledDisplay, Overlay, Screen, ScreenModel, SELECTED_CONTROLLER,
    },
    event,
    led::{esp::LedHandle, Fault, Faults, Health, Pairing, PmsState},
    ota::{
        self, Cancelled, JobStatus, OtaDecision, OtaJob, OtaOutcome, ProgressThrottle,
        StatusReport, JOB_GONE, REPORT_STEP_PERCENT, VERIFY_DEADLINE_MS,
    },
    selftest,
    sensors::{
        esp::{Pms5003, SharedI2c},
        find_unique, readings, scan_i2c,
        schedule::{PmsAction, PmsDutyCycle, PmsHealth},
        DiscoveryError, PmReading, SensorReadings, Sht30, OLED_ADDRESSES, SHT30_ADDRESSES,
    },
    storage::{esp::NvsConfigStore, ConfigStore},
    telemetry::{
        esp::{send_location, EspTelemetrySink},
        live_reading_json, upload_due, Aggregator, TelemetrySink, UploadResult,
    },
    uptime_ms,
    wifi::{esp::EspWifiPort, WifiPort, WifiStatus},
    CLIMATE_INTERVAL_MS, FIRMWARE_VERSION,
};

/// Pause between passes of the main loop.
const LOOP_DELAY_MS: u32 = 50;
/// How often the pairing countdown on screen is redrawn.
const COUNTDOWN_REFRESH_MS: u64 = 1_000;

type Display = Option<OledDisplay<SharedI2c>>;
type Buttons = CombinedButtons<EspButtons, Box<dyn ButtonSource>>;

/// What the screen and the BLE handler show.
struct State {
    screen: Screen,
    latest: Option<SensorReadings>,
    last_upload: Option<(UploadResult, u64)>,
    pairing: PairingWindow,
    live: bool,
    ota_progress: Option<u8>,
    /// The PMS5003 is silent or failing (LED fault code 1).
    pm_fault: bool,
}

/// Everything the main loop owns. Each pass runs the steps in [`Firmware::pass`].
struct Firmware {
    state: State,
    config: DeviceConfig,
    store: NvsConfigStore,
    wifi: EspWifiPort<'static>,
    /// Read once per pass, and again after anything that can change it.
    wifi_status: WifiStatus,
    ble: NimbleTransport,
    mac: String,
    display: Display,
    led: LedHandle,
    buttons: Buttons,
    i2c: SharedI2c,
    sht30: Option<Sht30<SharedI2c>>,
    sht30_failed: bool,
    pms5003: Pms5003,
    pms_duty: PmsDutyCycle,
    pms_health: PmsHealth,
    /// PM from the latest burst; it stays on screen while the sensor rests.
    latest_pm: Option<PmReading>,
    aggregator: Aggregator,
    telemetry: EspTelemetrySink,
    /// `None` until the first read, which happens on the first pass.
    last_climate_ms: Option<u64>,
    /// `None` until the first try, and again after a new setup.
    last_upload_try_ms: Option<u64>,
    /// `None` until the first try, and again after a new setup.
    last_location_try_ms: Option<u64>,
    last_render_ms: u64,
    boot_logs_sent: bool,
    ota_check_requested: bool,
    /// The running image was just installed and hasn't uploaded yet.
    pending_verify: bool,
    /// Something on screen changed this pass.
    dirty: bool,
    /// Keeps the clock syncing; dropping it stops SNTP.
    _sntp: Option<EspSntp<'static>>,
}

fn main() -> anyhow::Result<()> {
    let mut firmware = setup()?;
    loop {
        firmware.pass(uptime_ms());
        FreeRtos::delay_ms(LOOP_DELAY_MS);
    }
}

/// Boots the monitor. Separate from `main`, which never returns, so the
/// stack used here is free again before the first upload. The state lives
/// on the heap for the same reason.
#[inline(never)]
fn setup() -> anyhow::Result<Box<Firmware>> {
    esp_idf_svc::sys::link_patches();
    devlog::esp::init();
    log::info!("Open AIQ firmware {FIRMWARE_VERSION} booting");

    let peripherals = Peripherals::take()?;
    let event_loop = EspSystemEventLoop::take()?;
    let nvs_partition = EspDefaultNvsPartition::take()?;
    devlog::esp::record_boot(&nvs_partition, FIRMWARE_VERSION);
    let pending_verify = ota::esp::running_image_pending_verify();
    if pending_verify {
        event!("ota", "image {FIRMWARE_VERSION} pending verification");
    }

    // Storage trouble never stops the boot: without a saved config the
    // monitor starts unprovisioned, and can be paired and set up again.
    let store = NvsConfigStore::open(nvs_partition.clone());
    let config = load_config(&store);

    let Board {
        shared_i2c,
        pms5003,
        pms5003_woke,
        buttons: gpio_buttons,
        led,
    } = Board::new(peripherals.pins, peripherals.i2c0, peripherals.uart1)?;
    // Board::new left the PMS5003 running, which is how every cycle starts.
    let pms_duty = PmsDutyCycle::new_awake(uptime_ms());
    let buttons = CombinedButtons {
        first: gpio_buttons,
        second: serial_buttons(),
    };
    let addresses = scan_i2c(&shared_i2c);
    log::info!("I2C devices: {:02x?}", addresses);
    let sht30 = unique_candidate(&addresses, &SHT30_ADDRESSES, "SHT30")
        .map(|address| Sht30::new(shared_i2c.clone(), address));
    let mut display = start_display(&shared_i2c, &addresses);

    // Faults found at boot show on the LED while WiFi connects.
    led.update(|status| {
        status.provisioned = config.has_wifi() && config.has_device_credentials();
        status.faults.set(Fault::Sht30, sht30.is_none());
        status.faults.set(Fault::Oled, display.is_none());
    });

    let mut wifi = EspWifiPort::new(peripherals.modem, event_loop, nvs_partition)?;
    match wifi.connect(&config) {
        Ok(true) => event!(
            "wifi",
            "connected ip={}",
            wifi.status().ip.unwrap_or_default()
        ),
        Ok(false) => log::info!("WiFi not provisioned"),
        Err(error) => log::warn!(target: "event::wifi", "initial connection failed: {error:#}"),
    }
    let sntp = match EspSntp::new_default() {
        Ok(sntp) => Some(sntp),
        Err(error) => {
            log::warn!("SNTP unavailable: {error:?}");
            None
        }
    };
    let mac = efuse_mac();
    let ble = NimbleTransport::start(&format!("AirMonitor-{}", &mac[8..]))?;

    let wifi_status = wifi.status();
    let state = State {
        screen: Screen::Aqi,
        latest: None,
        last_upload: None,
        pairing: PairingWindow::default(),
        live: false,
        ota_progress: None,
        pm_fault: !pms5003_woke,
    };
    render(&mut display, &state, &wifi_status, &config, uptime_ms());

    Ok(Box::new(Firmware {
        state,
        config,
        store,
        wifi,
        wifi_status,
        ble,
        mac,
        display,
        led,
        buttons,
        i2c: shared_i2c,
        sht30_failed: sht30.is_none(),
        sht30,
        pms5003,
        pms_duty,
        pms_health: PmsHealth::new(pms5003_woke),
        latest_pm: None,
        aggregator: Aggregator::default(),
        telemetry: EspTelemetrySink,
        last_climate_ms: None,
        last_upload_try_ms: None,
        last_location_try_ms: None,
        last_render_ms: 0,
        boot_logs_sent: false,
        ota_check_requested: false,
        pending_verify,
        dirty: false,
        _sntp: sntp,
    }))
}

/// Logs how close the main task's stack and the heap have come to running
/// out since boot. HTTPS runs on this stack, so call it after a request.
fn log_memory(after: &str) {
    // ESP-IDF counts the stack in bytes; null means the current task.
    let (stack, heap, heap_low) = unsafe {
        (
            sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()),
            sys::esp_get_free_heap_size(),
            sys::esp_get_minimum_free_heap_size(),
        )
    };
    log::info!(
        "Memory after {after}: main stack lowest free {stack} B, \
         heap free {heap} B, heap lowest free {heap_low} B"
    );
}

/// The saved config, after the development wipe and mock seeding. Errors
/// are logged and give an empty config.
fn load_config(store: &NvsConfigStore) -> DeviceConfig {
    if wipe_config_on_boot() {
        log::warn!("WIPE_CONFIG_ON_BOOT=1; clearing saved provisioning");
        if let Err(error) = store.clear() {
            log::error!("Config wipe failed: {error:?}");
        }
    }
    let mut config = store.load().unwrap_or_else(|error| {
        log::error!(target: "event::config", "config not loaded: {error:?}");
        DeviceConfig::default()
    });
    if !config.has_wifi() {
        if let Some(mock) = mock_provisioning() {
            log::warn!("Seeding empty NVS from development mock provisioning");
            if let Err(error) = store.save(&mock) {
                log::error!("Mock provisioning not saved: {error:?}");
            }
            config = mock;
        }
    }
    log::info!("Loaded config: {}", config.redacted_summary());
    config
}

/// Finds and starts the OLED, and shows `starting...` while WiFi connects.
fn start_display(i2c: &SharedI2c, addresses: &[u8]) -> Display {
    let address = unique_candidate(addresses, &OLED_ADDRESSES, "OLED")?;
    let mut oled = OledDisplay::new(i2c.clone(), address, SELECTED_CONTROLLER);
    if let Err(error) = oled.init() {
        log::error!("OLED initialization failed: {error:?}");
        return None;
    }
    let starting = ScreenModel {
        screen: Screen::Aqi,
        readings: None,
        wifi: &WifiStatus::default(),
        ssid: "",
        version: FIRMWARE_VERSION,
        last_upload: None,
        now_ms: 0,
        overlay: Some(Overlay::Starting),
        provisioned: false,
        pm_fault: false,
    };
    if let Err(error) = oled.show(&starting) {
        log::error!("OLED update failed: {error:?}");
    }
    Some(oled)
}

/// The larger steps are `#[inline(never)]`: inlined, they'd all reserve
/// their stack in `main` for good, leaving too little for HTTPS.
impl Firmware {
    /// One pass of the main loop.
    fn pass(&mut self, now_ms: u64) {
        self.dirty = false;
        self.refresh_wifi();
        self.ble_events(now_ms);
        self.pairing_timeout(now_ms);
        self.buttons(now_ms);
        self.self_test();
        self.pms(now_ms);
        self.climate(now_ms);
        // Before the upload, so a new setup's first reading has a place.
        self.location(now_ms);
        self.upload(now_ms);
        self.boot_logs();
        self.ota(now_ms);
        self.verify_deadline(now_ms);
        self.show(now_ms);
        self.update_led(now_ms);
    }

    fn refresh_wifi(&mut self) {
        self.wifi_status = self.wifi.status();
    }

    #[inline(never)]
    fn ble_events(&mut self, now_ms: u64) {
        while let Some(ble_event) = self.ble.poll_event() {
            self.dirty = true;
            match ble_event {
                BleEvent::Command(command) => {
                    self.state.pairing.on_activity(now_ms);
                    let context = Context {
                        latest: self.state.latest.as_ref(),
                        last_upload: self.state.last_upload,
                        mac: &self.mac,
                        now_ms,
                    };
                    let outcome = handler::handle(
                        command,
                        &mut self.ble,
                        &self.store,
                        &mut self.wifi,
                        &mut self.config,
                        &context,
                    );
                    self.refresh_wifi();
                    self.ble_outcome(outcome);
                }
                BleEvent::Connected => {
                    self.state.live = false;
                    apply_pairing(&mut self.ble, self.state.pairing.on_connected(now_ms));
                    event!("ble", "phone connected");
                }
                BleEvent::Disconnected => {
                    self.state.live = false;
                    apply_pairing(&mut self.ble, self.state.pairing.on_disconnected(now_ms));
                }
                BleEvent::PasskeyDisplayed(passkey) => {
                    self.state.pairing.on_passkey(passkey);
                    // Console only: the passkey must never be uploaded with device logs.
                    println!("BLE PAIRING PASSKEY: {}", format_passkey(passkey));
                    event!("ble", "pairing started");
                }
                BleEvent::PairingFinished { ok } => {
                    self.state.pairing.on_pairing_finished();
                    self.led.pairing_finished(ok);
                    if ok {
                        event!("ble", "pairing succeeded");
                    } else {
                        log::warn!(target: "event::ble", "pairing failed");
                    }
                }
            }
        }
    }

    fn ble_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Nothing => {}
            Outcome::Saved => {
                event!(
                    "config",
                    "provisioning saved (wifi={})",
                    self.wifi_status.connected
                );
                // Upload (and confirm the backend sees the device) as soon as a sample exists.
                self.last_upload_try_ms = None;
                self.last_location_try_ms = None;
                self.boot_logs_sent = false;
            }
            Outcome::Cleared => {
                event!("config", "factory reset over BLE");
                if let Err(error) = self.ble.delete_bonds() {
                    log::warn!("BLE bonds not cleared: {error:#}");
                }
            }
            Outcome::Live(enabled) => self.state.live = enabled,
            Outcome::OtaCheck => {
                // A check needs WiFi, and waits while a new image is being
                // verified. Answer now if it can't run; the next good upload
                // checks anyway.
                if self.pending_verify {
                    send(&mut self.ble, reply::OTA_NONE);
                } else if !self.wifi_status.connected {
                    send(&mut self.ble, reply::OTA_FAILED);
                } else {
                    self.ota_check_requested = true;
                }
            }
        }
    }

    fn pairing_timeout(&mut self, now_ms: u64) {
        if let Some(action) = self.state.pairing.tick(now_ms) {
            apply_pairing(&mut self.ble, Some(action));
            self.state.live = false;
            event!("ble", "pairing window closed");
            self.dirty = true;
        }
    }

    fn buttons(&mut self, now_ms: u64) {
        let Some(button) = self.buttons.poll(now_ms) else {
            return;
        };
        match button {
            ButtonEvent::Right => self.state.screen = self.state.screen.next(),
            ButtonEvent::Left => self.state.screen = self.state.screen.previous(),
            ButtonEvent::PairHold => {
                apply_pairing(&mut self.ble, self.state.pairing.open(now_ms));
                event!("ble", "pairing window opened");
            }
        }
        self.dirty = true;
    }

    #[inline(never)]
    fn self_test(&mut self) {
        let Some(check) = selftest::take_request() else {
            return;
        };
        selftest::esp::run(
            check,
            &mut selftest::esp::Hardware {
                i2c: &self.i2c,
                sht30: self.sht30.as_ref(),
                pms5003: &mut self.pms5003,
                display: self.display.as_mut(),
                led: &self.led,
                buttons: &self.buttons.first,
            },
        );
        // The test leaves the PMS5003 awake. Put it back where the duty
        // cycle has it; frames from the test never reach the average.
        if !self.pms_duty.is_awake() {
            if let Err(error) = self.pms5003.sleep() {
                log::warn!("PMS5003 sleep failed: {error:?}");
            }
        }
        self.dirty = true;
    }

    /// Rests the PMS5003 between bursts and averages only settled frames.
    #[inline(never)]
    fn pms(&mut self, now_ms: u64) {
        match self.pms_duty.tick(now_ms) {
            PmsAction::Wake => {
                if let Err(error) = self.pms5003.wake() {
                    log::warn!("PMS5003 wake failed: {error:?}");
                }
                log::info!("PMS5003 awake, warming up");
            }
            PmsAction::Rewake => {
                if let Err(error) = self.pms5003.wake() {
                    log::warn!("PMS5003 wake failed: {error:?}");
                }
                log::warn!("PMS5003 silent after wake; waking it again");
            }
            PmsAction::Sleep => {
                if let Err(error) = self.pms5003.sleep() {
                    log::warn!("PMS5003 sleep failed: {error:?}");
                }
                let empty = self.pms_health.empty_frames();
                let frames = self.pms_health.burst_ended();
                log::info!("PMS5003 asleep after {frames} frames");
                if empty > 0 {
                    // Fan or laser not running: zeros that aren't clean air.
                    log::warn!(
                        target: "event::sensor",
                        "PMS5003 sent {empty} frames that counted nothing; left out"
                    );
                }
                if frames == 0 {
                    // Don't keep showing a reading from an earlier burst.
                    self.latest_pm = None;
                    // There's no reset command, and no RESET wire on the
                    // 4-pin cable; the next wake re-sends wake and active mode.
                    log::warn!(target: "event::sensor", "PMS5003 sent no frames in a burst");
                }
            }
            PmsAction::Nothing => {}
        }
        if !self.pms_duty.is_awake() {
            return;
        }
        let polled = self.pms5003.poll();
        if !matches!(polled, Ok(None)) {
            self.pms_duty.heard();
        }
        match polled {
            Ok(Some(pm)) if pm.measured_nothing() && self.pms_duty.counts_frames(now_ms) => {
                self.pms_health.empty_frame();
            }
            Ok(Some(pm)) if self.pms_duty.counts_frames(now_ms) => {
                self.aggregator.add_pm(&pm);
                self.latest_pm = Some(pm);
                self.pms_health.counted_frame();
                self.led.frame();
            }
            // The fan is still settling.
            Ok(Some(_)) => self.pms_health.settling_frame(),
            // Nothing yet.
            Ok(None) => {}
            Err(error) => {
                self.pms_health.read_failed();
                log::warn!("PMS5003 read failed: {error:?}");
            }
        }
    }

    /// Reads the SHT30 and refreshes the screen and the BLE live view.
    #[inline(never)]
    fn climate(&mut self, now_ms: u64) {
        let due = self
            .last_climate_ms
            .is_none_or(|at| now_ms.saturating_sub(at) >= CLIMATE_INTERVAL_MS);
        if !due {
            return;
        }
        self.last_climate_ms = Some(now_ms);
        let climate = self.sht30.as_ref().and_then(|sensor| match sensor.read() {
            Ok(value) => {
                self.sht30_failed = false;
                Some(value)
            }
            Err(error) => {
                self.sht30_failed = true;
                log::warn!("SHT30 read failed: {error:?}");
                None
            }
        });
        if let Some(climate) = &climate {
            self.aggregator.add_climate(climate);
        }
        let current = readings(self.latest_pm.clone(), climate);
        if self.state.live && self.state.pairing.is_connected() {
            send(
                &mut self.ble,
                &reply::field(reply::READING, live_reading_json(&current, now_ms)),
            );
        }
        self.state.latest = Some(current);
        self.dirty = true;
    }

    /// Sends a new location to the backend once. A failure is tried again
    /// every upload interval, and after a restart.
    #[inline(never)]
    fn location(&mut self, now_ms: u64) {
        let due = self.config.location_pending()
            && self.config.has_device_credentials()
            && self.wifi_status.connected
            && upload_due(self.last_location_try_ms, now_ms);
        if !due {
            return;
        }
        // Work from the saved config: the one in RAM can hold setters the
        // phone hasn't saved, and those must not be sent or stored here.
        let mut saved = match self.store.load() {
            Ok(saved) if saved.location_pending() => saved,
            _ => return,
        };
        self.last_location_try_ms = Some(now_ms);
        match send_location(&saved) {
            Ok(result) if result.ok => {
                saved.location_sent = true;
                // If this fails, the next boot sends it again, which the
                // backend ignores.
                if let Err(error) = self.store.save(&saved) {
                    log::warn!(target: "event::config", "location not marked sent: {error:?}");
                }
                if self.config.location_ts == saved.location_ts {
                    self.config.location_sent = true;
                }
                event!("location", "sent to the backend");
            }
            Ok(result) => {
                log::warn!(target: "event::location", "not sent http={}", result.http_code);
            }
            Err(error) => log::warn!(target: "event::location", "not sent: {error:#}"),
        }
        log_memory("location");
    }

    /// Sends the average. Only while the sensor rests, so a burst is never
    /// split across uploads.
    #[inline(never)]
    fn upload(&mut self, now_ms: u64) {
        let due = !self.pms_duty.is_awake()
            && self.aggregator.complete()
            && upload_due(self.last_upload_try_ms, now_ms);
        if !due {
            return;
        }
        self.last_upload_try_ms = Some(now_ms);
        if !self.wifi_status.connected && self.config.has_wifi() {
            match self.wifi.connect(&self.config) {
                Ok(true) => event!("wifi", "reconnected"),
                Ok(false) => {}
                Err(error) => log::warn!(target: "event::wifi", "reconnect failed: {error:#}"),
            }
            self.refresh_wifi();
        }
        let result = match self.aggregator.mean() {
            Some(mean) if self.wifi_status.connected => {
                match self.telemetry.upload(&self.config, &mean) {
                    Ok(result) => result,
                    Err(error) => {
                        log::error!("Upload failed: {error:#}");
                        UploadResult::NO_ANSWER
                    }
                }
            }
            _ => UploadResult::NOT_SENT,
        };
        log::info!("Upload result: {result:?}");
        if !result.ok && self.config.has_device_credentials() && self.wifi_status.connected {
            log::warn!(target: "event::upload", "upload failed http={}", result.http_code);
        }
        self.state.last_upload = Some((result, now_ms));
        self.aggregator.reset();
        if result.ok {
            if self.pending_verify {
                match ota::esp::mark_running_valid() {
                    Ok(()) => {
                        self.pending_verify = false;
                        event!("ota", "image {FIRMWARE_VERSION} verified");
                    }
                    Err(error) => log::error!("OTA mark valid failed: {error:#}"),
                }
            }
            devlog::esp::flush(&self.config);
            self.boot_logs_sent = true;
            self.ota_check_requested = true;
        }
        log_memory("upload");
        self.dirty = true;
    }

    /// Sends the boot's log events once WiFi is up, and again after a new setup.
    fn boot_logs(&mut self) {
        if !self.boot_logs_sent
            && self.wifi_status.connected
            && self.config.has_device_credentials()
        {
            self.boot_logs_sent = true;
            devlog::esp::flush(&self.config);
        }
    }

    fn ota(&mut self, now_ms: u64) {
        if !self.ota_check_requested || self.pending_verify || !self.wifi_status.connected {
            return;
        }
        self.ota_check_requested = false;
        let outcome = self.ota_cycle(now_ms);
        log_memory("update check");
        if self.state.pairing.is_connected() {
            send(&mut self.ble, outcome.reply());
        }
        self.dirty = true;
    }

    /// Asks the backend for an approved update and acts on the answer. A
    /// good install doesn't return: the board reboots into it.
    #[inline(never)]
    fn ota_cycle(&mut self, now_ms: u64) -> OtaOutcome {
        let job = match ota::esp::check(&self.config) {
            Ok(job) => job,
            Err(error) => {
                log::warn!("OTA check failed: {error:#}");
                return OtaOutcome::Failed;
            }
        };
        match ota::decide(job, FIRMWARE_VERSION) {
            OtaDecision::Nothing => OtaOutcome::Nothing,
            OtaDecision::ReportSucceeded(job) => {
                event!("ota", "update to {} succeeded", job.version);
                ota::esp::report(
                    &self.config,
                    &report(&job.job_id, JobStatus::Succeeded, Some(100), None),
                );
                OtaOutcome::Nothing
            }
            OtaDecision::ReportRolledBack(job) => {
                log::error!(target: "event::ota", "update to {} rolled back", job.version);
                let error = ota::report_error(&format!("rolled back to {FIRMWARE_VERSION}"));
                ota::esp::report(
                    &self.config,
                    &report(&job.job_id, JobStatus::Failed, None, Some(error)),
                );
                OtaOutcome::Nothing
            }
            OtaDecision::Install(job) => self.install(&job, now_ms),
        }
    }

    #[inline(never)]
    fn install(&mut self, job: &OtaJob, now_ms: u64) -> OtaOutcome {
        event!("ota", "installing {} ({} bytes)", job.version, job.size);
        if self.state.pairing.is_connected() {
            send(&mut self.ble, &reply::ota_starting(&job.version));
        }
        let first = ota::esp::report(
            &self.config,
            &report(&job.job_id, JobStatus::Downloading, Some(0), None),
        );
        if first == Some(JOB_GONE) {
            log::warn!(target: "event::ota", "update to {} was cancelled", job.version);
            devlog::esp::flush(&self.config);
            return OtaOutcome::Cancelled;
        }
        self.state.ota_progress = Some(0);
        // The main loop blocks during the download; the LED thread keeps breathing.
        self.led.update(|status| status.ota = true);
        render(
            &mut self.display,
            &self.state,
            &self.wifi_status,
            &self.config,
            now_ms,
        );
        let mut reports = ProgressThrottle::every(REPORT_STEP_PERCENT);
        reports.should_report(0);
        let (state, display, wifi_status, config) = (
            &mut self.state,
            &mut self.display,
            &self.wifi_status,
            &self.config,
        );
        let result = ota::esp::install(job, &mut |percent| {
            state.ota_progress = Some(percent);
            render(display, state, wifi_status, config, now_ms);
            // The backend only cancels approved jobs, so once the first report
            // above went through, a 409 here shouldn't happen. Stop if it does.
            !reports.should_report(percent)
                || ota::esp::report(
                    config,
                    &report(&job.job_id, JobStatus::Downloading, Some(percent), None),
                ) != Some(JOB_GONE)
        });
        match result {
            Ok(()) => {
                event!("ota", "image {} activated; rebooting", job.version);
                ota::esp::report(
                    &self.config,
                    &report(&job.job_id, JobStatus::Installing, Some(100), None),
                );
                devlog::esp::flush(&self.config);
                log_memory("install");
                ota::esp::restart();
            }
            Err(error) => {
                self.state.ota_progress = None;
                self.led.update(|status| status.ota = false);
                if error.is::<Cancelled>() {
                    log::warn!(target: "event::ota", "update to {} was cancelled", job.version);
                    devlog::esp::flush(&self.config);
                    return OtaOutcome::Cancelled;
                }
                log::error!(target: "event::ota", "update to {} failed: {error:#}", job.version);
                let message = ota::report_error(&format!("{error:#}"));
                ota::esp::report(
                    &self.config,
                    &report(&job.job_id, JobStatus::Failed, None, Some(message)),
                );
                devlog::esp::flush(&self.config);
                OtaOutcome::Failed
            }
        }
    }

    /// A new image that hasn't uploaded in time gives way to the old one.
    #[inline(never)]
    fn verify_deadline(&mut self, now_ms: u64) {
        if !self.pending_verify || now_ms < VERIFY_DEADLINE_MS {
            return;
        }
        log::error!(target: "event::ota", "image {FIRMWARE_VERSION} not verified in time; rolling back");
        devlog::esp::flush(&self.config);
        let error = ota::esp::rollback_and_reboot();
        log::error!("OTA rollback failed: {error:#}");
        self.pending_verify = false;
    }

    #[inline(never)]
    fn show(&mut self, now_ms: u64) {
        let pm_fault = self.pms_health.faulted();
        if pm_fault != self.state.pm_fault {
            self.state.pm_fault = pm_fault;
            self.dirty = true;
        }
        // Keep the pairing countdown ticking on screen.
        if self.state.pairing.is_open()
            && now_ms.saturating_sub(self.last_render_ms) >= COUNTDOWN_REFRESH_MS
        {
            self.dirty = true;
        }
        if self.dirty {
            self.last_render_ms = now_ms;
            render(
                &mut self.display,
                &self.state,
                &self.wifi_status,
                &self.config,
                now_ms,
            );
        }
    }

    #[inline(never)]
    fn update_led(&self, now_ms: u64) {
        let health = Health {
            pms_fault: self.state.pm_fault,
            sht30_fault: self.sht30_failed,
            oled_missing: self.display.is_none(),
            wifi_provisioned: self.config.has_wifi(),
            wifi_connected: self.wifi_status.connected,
            has_credentials: self.config.has_device_credentials(),
            last_upload_failed: self.state.last_upload.is_some_and(|(result, _)| !result.ok),
            ota_unverified: self.pending_verify,
        };
        self.led.update(|status| {
            status.ota = self.state.ota_progress.is_some();
            status.pairing = Pairing::of(
                self.state.pairing.is_open(),
                self.state.pairing.is_connected(),
            );
            status.provisioned = self.config.has_wifi() && self.config.has_device_credentials();
            status.aqi = self
                .state
                .latest
                .as_ref()
                .and_then(|readings| readings.aqi)
                .map(|aqi| aqi.category);
            status.pms = PmsState::of(
                self.pms_duty.is_awake(),
                self.pms_duty.counts_frames(now_ms),
            );
            status.faults = Faults::from_health(health);
        });
    }
}

#[cfg(feature = "serial-buttons")]
fn serial_buttons() -> Box<dyn ButtonSource> {
    match device_rust::buttons::serial::SerialButtons::start() {
        Ok(source) => Box::new(source),
        Err(error) => {
            log::warn!("serial buttons unavailable: {error:#}");
            Box::new(device_rust::buttons::NoButtons)
        }
    }
}

#[cfg(not(feature = "serial-buttons"))]
fn serial_buttons() -> Box<dyn ButtonSource> {
    Box::new(device_rust::buttons::NoButtons)
}

fn apply_pairing(ble: &mut NimbleTransport, action: Option<PairingAction>) {
    match action {
        Some(PairingAction::StartAdvertising) => match ble.start_advertising() {
            Ok(_) => log::info!("BLE advertising started (pairing mode)"),
            Err(error) => log::error!("BLE advertising failed: {error:#}"),
        },
        Some(PairingAction::StopAdvertising) => ble.stop_advertising(),
        Some(PairingAction::Close) => {
            ble.stop_advertising();
            ble.disconnect();
        }
        None => {}
    }
}

fn report(
    job_id: &str,
    status: JobStatus,
    progress: Option<u8>,
    error: Option<String>,
) -> StatusReport<'_> {
    StatusReport {
        job_id,
        status,
        progress,
        error,
        version: FIRMWARE_VERSION,
    }
}

fn unique_candidate(addresses: &[u8], candidates: &[u8], name: &str) -> Option<u8> {
    match find_unique(addresses, candidates) {
        Ok(address) => {
            log::info!("Discovered {name} at 0x{address:02x}");
            Some(address)
        }
        Err(DiscoveryError::Missing) => {
            log::error!("{name} was not found");
            None
        }
        Err(DiscoveryError::Ambiguous) => {
            log::error!("Multiple {name} candidates found: {addresses:02x?}");
            None
        }
    }
}

/// Factory MAC as 12 uppercase hex digits; the BLE name uses the last four.
fn efuse_mac() -> String {
    let mut mac = [0u8; 6];
    let _ = unsafe { esp_idf_svc::sys::esp_efuse_mac_get_default(mac.as_mut_ptr()) };
    mac.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn render(
    display: &mut Display,
    state: &State,
    wifi: &WifiStatus,
    config: &DeviceConfig,
    now_ms: u64,
) {
    let Some(display) = display else {
        return;
    };
    let overlay = match (state.ota_progress, state.pairing.is_open()) {
        (Some(percent), _) => Some(Overlay::Updating { percent }),
        (None, true) => Some(Overlay::Pairing {
            remaining_s: state.pairing.remaining_ms(now_ms) / 1_000,
            passkey: state.pairing.passkey(),
            connected: state.pairing.is_connected(),
        }),
        (None, false) => None,
    };
    if let Err(error) = display.show(&ScreenModel {
        screen: state.screen,
        readings: state.latest.as_ref(),
        wifi,
        ssid: &config.ssid,
        version: FIRMWARE_VERSION,
        last_upload: state.last_upload,
        now_ms,
        overlay,
        provisioned: config.has_wifi() && config.has_device_credentials(),
        pm_fault: state.pm_fault,
    }) {
        log::error!("OLED update failed: {error:?}");
    }
}
