//! Runs the self-test on the board's hardware. The main loop is paused while
//! it runs; the LED thread keeps going.

use std::time::{Duration, Instant};

use crate::{
    buttons::esp::EspButtons,
    display::OledDisplay,
    led::{esp::LedHandle, Rgb},
    sensors::{
        esp::{Pms5003, SharedI2c},
        I2cBus, PmReading, SensorError, Sht30, OLED_ADDRESSES, SHT30_ADDRESSES,
    },
};

use super::{
    climate_plausible, pm_plausible, ButtonChange, ButtonWatch, Check, Report, BUTTON_NAMES,
    OLED_PATTERNS,
};

/// How long the PMS5003 gets to send its first frame after a wake. Awake,
/// it sends one at least every 2.3 s.
const PMS_FIRST_FRAME: Duration = Duration::from_secs(10);
/// How long frames are collected to check their checksums.
const PMS_STREAM: Duration = Duration::from_secs(5);
/// How long the PMS5003 must stay quiet after a sleep.
const PMS_QUIET: Duration = Duration::from_secs(5);
/// How long each OLED pattern and LED colour stays up.
const SHOW: Duration = Duration::from_millis(1_500);
/// How long the buttons are watched with nobody touching them.
const BUTTON_IDLE: Duration = Duration::from_secs(2);
/// How long to wait for each button.
const BUTTON_WAIT: Duration = Duration::from_secs(10);

/// The hardware the self-test borrows from the main loop.
pub struct Hardware<'a> {
    pub i2c: &'a SharedI2c,
    pub sht30: Option<&'a Sht30<SharedI2c>>,
    pub pms5003: &'a mut Pms5003,
    pub display: Option<&'a mut OledDisplay<SharedI2c>>,
    pub led: &'a LedHandle,
    pub buttons: &'a EspButtons,
}

/// Runs `check` and returns the report. Afterwards the PMS5003 is awake;
/// the caller puts it back where its duty cycle expects.
pub fn run(check: Check, hardware: &mut Hardware<'_>) -> Report {
    log::info!("SELFTEST start {check:?}");
    let mut report = Report::default();
    if check.includes(Check::I2c) {
        i2c(hardware.i2c, &mut report);
    }
    if check.includes(Check::Sht30) {
        sht30(hardware.sht30, &mut report);
    }
    if check.includes(Check::Pms) {
        pms5003(hardware.pms5003, &mut report);
    }
    if check.includes(Check::Oled) {
        oled(hardware.display.as_deref_mut(), &mut report);
    }
    if check.includes(Check::Led) {
        led(hardware.led, &mut report);
    }
    if check.includes(Check::Buttons) {
        buttons(hardware.buttons, &mut report);
    }
    let summary = report.summary();
    if report.count(super::Verdict::Fail) == 0 {
        log::info!("SELFTEST done: {summary}");
    } else {
        log::warn!("SELFTEST done: {summary}");
    }
    report
}

fn i2c(bus: &SharedI2c, report: &mut Report) {
    let found: Vec<u8> = (0x08..=0x77)
        .filter(|address| bus.probe(*address))
        .collect();
    let detail = format!("found {found:02x?}");
    for (name, candidates) in [("i2c sht30", SHT30_ADDRESSES), ("i2c oled", OLED_ADDRESSES)] {
        match candidates.iter().filter(|a| found.contains(a)).count() {
            1 => report.pass(name, &detail),
            0 => report.fail(name, &format!("not on the bus, {detail}")),
            _ => report.fail(name, &format!("more than one answers, {detail}")),
        }
    }
}

fn sht30(sensor: Option<&Sht30<SharedI2c>>, report: &mut Report) {
    let Some(sensor) = sensor else {
        report.fail("sht30 read", "not found at boot");
        return;
    };
    let mut good = 0;
    for attempt in 1..=3 {
        match sensor.read() {
            Ok(reading) => match climate_plausible(&reading) {
                Ok(()) => {
                    good += 1;
                    if attempt == 3 {
                        report.pass(
                            "sht30 read",
                            &format!(
                                "{good}/3 good, {:.1} °C {:.1} % RH",
                                reading.temperature_c, reading.humidity
                            ),
                        );
                        return;
                    }
                }
                Err(why) => {
                    report.fail("sht30 read", &why);
                    return;
                }
            },
            Err(error) => {
                report.fail("sht30 read", &format!("read {attempt} failed: {error:?}"));
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn pms5003(sensor: &mut Pms5003, report: &mut Report) {
    // Awake and streaming. The wake also clears anything received before.
    match first_frame(sensor, PMS_FIRST_FRAME) {
        Ok((ms, pm)) => {
            let detail = format!("first frame after {ms} ms, pm2.5={}", pm.pm2_5);
            match pm_plausible(&pm) {
                Ok(()) => report.pass("pms5003 wake", &detail),
                Err(why) => report.fail("pms5003 wake", &format!("{detail}, but {why}")),
            }
        }
        Err(why) => {
            report.fail(
                "pms5003 wake",
                &format!("{why}; check the PMS TX -> GPIO 17 line and 5 V"),
            );
            return;
        }
    }

    let (frames, errors) = stream(sensor, PMS_STREAM);
    if frames > 0 && errors == 0 {
        report.pass(
            "pms5003 frames",
            &format!("{frames} frames in 5 s, all good"),
        );
    } else {
        report.fail(
            "pms5003 frames",
            &format!("{frames} good frames and {errors} bad ones in 5 s"),
        );
    }

    if let Err(error) = sensor.sleep() {
        report.fail("pms5003 sleep", &format!("command failed: {error:?}"));
        return;
    }
    // A frame already on its way when the command went out may still arrive.
    let _ = stream(sensor, Duration::from_secs(1));
    let (frames, _) = stream(sensor, PMS_QUIET);
    if frames == 0 {
        report.pass(
            "pms5003 sleep",
            "quiet for 5 s; the fan should have stopped",
        );
    } else {
        report.fail(
            "pms5003 sleep",
            &format!("{frames} frames after sleep; check ESP TX GPIO 18 -> PMS RX"),
        );
    }

    match first_frame(sensor, PMS_FIRST_FRAME) {
        Ok((ms, _)) => report.pass("pms5003 wake again", &format!("first frame after {ms} ms")),
        Err(why) => report.fail("pms5003 wake again", &why),
    }
}

/// Waits for one good frame and says how long it took.
/// Wakes the sensor and waits for one good frame. The time includes the
/// wake itself, which takes 200 ms.
fn first_frame(sensor: &mut Pms5003, timeout: Duration) -> Result<(u128, PmReading), String> {
    let start = Instant::now();
    sensor
        .wake()
        .map_err(|error| format!("wake command failed: {error:?}"))?;
    let mut errors = 0;
    while start.elapsed() < timeout {
        match sensor.poll() {
            Ok(Some(pm)) => return Ok((start.elapsed().as_millis(), pm)),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => errors += 1,
        }
    }
    Err(format!(
        "no good frame in {} s ({errors} bad)",
        timeout.as_secs()
    ))
}

/// Counts good and bad frames for `duration`.
fn stream(sensor: &mut Pms5003, duration: Duration) -> (u32, u32) {
    let start = Instant::now();
    let (mut frames, mut errors) = (0, 0);
    while start.elapsed() < duration {
        match sensor.poll() {
            Ok(Some(_)) => frames += 1,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(SensorError::Bus) => {
                errors += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => errors += 1,
        }
    }
    (frames, errors)
}

fn oled(display: Option<&mut OledDisplay<SharedI2c>>, report: &mut Report) {
    let Some(display) = display else {
        report.fail("oled", "not found at boot");
        return;
    };
    if let Err(error) = display.init() {
        report.fail("oled", &format!("init failed: {error:?}"));
        return;
    }
    for pattern in OLED_PATTERNS {
        pattern.draw(display);
        if let Err(error) = display.flush() {
            report.fail("oled", &format!("{pattern:?} failed to draw: {error:?}"));
            return;
        }
        log::info!(
            "SELFTEST oled shows {pattern:?}: look for {}",
            pattern.expect()
        );
        std::thread::sleep(SHOW);
    }
    report.pass(
        "oled",
        "all patterns drawn; if any looked wrong, the panel or controller is the fault",
    );
}

fn led(led: &LedHandle, report: &mut Report) {
    for (name, rgb) in [
        ("red", Rgb::new(255, 0, 0)),
        ("green", Rgb::new(0, 255, 0)),
        ("blue", Rgb::new(0, 0, 255)),
        ("white", Rgb::new(255, 255, 255)),
    ] {
        log::info!("SELFTEST led shows {name}");
        led.update(|status| status.test_colour = Some(rgb));
        std::thread::sleep(SHOW);
    }
    led.update(|status| status.test_colour = None);
    report.pass(
        "led",
        "showed red, green, blue, white; a wrong or missing colour is a wiring or LED fault",
    );
}

fn buttons(buttons: &EspButtons, report: &mut Report) {
    let mut watch = ButtonWatch::default();
    let mut glitches = [0u32; 3];
    let mut longest = [0u64; 3];
    let start = Instant::now();
    let mut sample = |watch: &mut ButtonWatch| {
        let changes = watch.sample(start.elapsed().as_millis() as u64, buttons.pressed());
        for change in &changes {
            if let ButtonChange::Glitch(button, ms) = *change {
                log::warn!(
                    "SELFTEST {} button glitched ({ms} ms)",
                    BUTTON_NAMES[button]
                );
                glitches[button] += 1;
                longest[button] = longest[button].max(ms);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
        changes
    };

    // Nobody touching anything: nothing should read as pressed.
    let mut stuck = Vec::new();
    while start.elapsed() < BUTTON_IDLE {
        for change in sample(&mut watch) {
            if let ButtonChange::Pressed(button) = change {
                stuck.push(BUTTON_NAMES[button]);
            }
        }
    }
    if stuck.is_empty() {
        report.pass("buttons idle", "nothing pressed in 2 s");
    } else {
        report.fail(
            "buttons idle",
            &format!("{} read pressed with nobody touching", stuck.join(", ")),
        );
    }

    for (index, name) in BUTTON_NAMES.into_iter().enumerate() {
        let label = format!("button {name}");
        log::info!("SELFTEST press and release the {name} button (10 s)");
        let asked = Instant::now();
        let mut verdict = None;
        let mut was_pressed = false;
        while verdict.is_none() && asked.elapsed() < BUTTON_WAIT {
            for change in sample(&mut watch) {
                match change {
                    ButtonChange::Pressed(button) if button == index => was_pressed = true,
                    ButtonChange::Pressed(button) => {
                        verdict = Some((false, format!("read {} instead", BUTTON_NAMES[button])));
                    }
                    ButtonChange::Released(button) if button == index => {
                        verdict = Some((true, "pressed and released".to_string()));
                    }
                    _ => {}
                }
            }
        }
        match verdict {
            Some((true, detail)) => report.pass(&label, &detail),
            Some((false, detail)) => report.fail(&label, &detail),
            None if was_pressed => report.fail(&label, "pressed but never released"),
            None => report.skip(&label, "not pressed in 10 s"),
        }
        // Wait for everything to be let go before asking for the next one.
        let release = Instant::now();
        while buttons.pressed().iter().any(|down| *down) && release.elapsed() < BUTTON_WAIT {
            sample(&mut watch);
        }
    }

    let noisy: Vec<String> = (0..3)
        .filter(|&button| glitches[button] > 0)
        .map(|button| {
            format!(
                "{} {}x (longest {} ms)",
                BUTTON_NAMES[button], glitches[button], longest[button]
            )
        })
        .collect();
    if noisy.is_empty() {
        report.pass("button glitches", "none");
    } else {
        report.fail(
            "button glitches",
            &format!(
                "{}; the pin is picking up noise or the switch bounces",
                noisy.join(", ")
            ),
        );
    }
}
