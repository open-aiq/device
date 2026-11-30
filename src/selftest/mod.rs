//! On-device self-test, started from the serial console with `TEST:<CHECK>`.
//!
//! It checks the hardware on a real board: the PMS5003 (frames, sleep, wake),
//! the SHT30, the I2C bus, the OLED, the status LED and the buttons. Checks a
//! board can't judge on its own (does the screen light up, did the LED turn
//! red) show a pattern and say what you should see. Each result prints as one
//! `SELFTEST` line, then a summary. Normal running resumes afterwards.
//!
//! This file holds the portable parts, tested on the host; `esp.rs` drives the
//! hardware.

use std::sync::Mutex;

use embedded_graphics::{
    mono_font::{ascii::FONT_6X10, MonoTextStyle},
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use crate::sensors::{ClimateReading, PmReading};

#[cfg(target_os = "espidf")]
pub mod esp;

/// Which part of the board to test.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Check {
    /// Everything below, in this order, with the buttons last because they
    /// wait for you.
    All,
    I2c,
    Sht30,
    Pms,
    Oled,
    Led,
    Buttons,
}

impl Check {
    /// Parses the part after `TEST:`, case-insensitively.
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_uppercase().as_str() {
            "ALL" => Some(Self::All),
            "I2C" => Some(Self::I2c),
            "SHT30" | "SHT" | "CLIMATE" => Some(Self::Sht30),
            "PMS" | "PMS5003" | "PM" => Some(Self::Pms),
            "OLED" | "SCREEN" | "DISPLAY" => Some(Self::Oled),
            "LED" => Some(Self::Led),
            "BUTTONS" | "BTN" => Some(Self::Buttons),
            _ => None,
        }
    }

    /// Whether running `self` includes `part`.
    pub fn includes(self, part: Check) -> bool {
        self == Check::All || self == part
    }
}

pub const TEST_HELP: &str =
    "Self-test: TEST:ALL | TEST:I2C | TEST:SHT30 | TEST:PMS | TEST:OLED | TEST:LED | TEST:BUTTONS";

/// A test waiting for the main loop, set by the serial console thread.
static REQUEST: Mutex<Option<Check>> = Mutex::new(None);

/// Asks the main loop to run `check` on its next pass.
pub fn request(check: Check) {
    if let Ok(mut slot) = REQUEST.lock() {
        *slot = Some(check);
    }
}

/// Takes the waiting test, if any.
pub fn take_request() -> Option<Check> {
    REQUEST.lock().ok().and_then(|mut slot| slot.take())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Pass,
    Fail,
    /// Couldn't be judged, such as a button nobody pressed.
    Skip,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Skip => "SKIP",
        }
    }
}

/// The results of one run, printed as they come in.
#[derive(Debug, Default)]
pub struct Report {
    results: Vec<(String, Verdict)>,
}

impl Report {
    pub fn record(&mut self, name: &str, verdict: Verdict, detail: &str) {
        log::info!("SELFTEST {name:<18} {} {detail}", verdict.label());
        self.results.push((name.to_string(), verdict));
    }

    pub fn pass(&mut self, name: &str, detail: &str) {
        self.record(name, Verdict::Pass, detail);
    }

    pub fn fail(&mut self, name: &str, detail: &str) {
        self.record(name, Verdict::Fail, detail);
    }

    pub fn skip(&mut self, name: &str, detail: &str) {
        self.record(name, Verdict::Skip, detail);
    }

    pub fn count(&self, verdict: Verdict) -> usize {
        self.results.iter().filter(|(_, v)| *v == verdict).count()
    }

    /// One line, with the failed checks named.
    pub fn summary(&self) -> String {
        let failed: Vec<&str> = self
            .results
            .iter()
            .filter(|(_, verdict)| *verdict == Verdict::Fail)
            .map(|(name, _)| name.as_str())
            .collect();
        let mut line = format!(
            "{} pass, {} fail, {} skip",
            self.count(Verdict::Pass),
            failed.len(),
            self.count(Verdict::Skip)
        );
        if !failed.is_empty() {
            line.push_str(&format!(" (failed: {})", failed.join(", ")));
        }
        line
    }
}

/// Checks an SHT30 reading is something a room could actually be.
pub fn climate_plausible(reading: &ClimateReading) -> Result<(), String> {
    if !(-20.0..=70.0).contains(&reading.temperature_c) {
        return Err(format!("{:.1} °C is out of range", reading.temperature_c));
    }
    if !(0.0..=100.0).contains(&reading.humidity) {
        return Err(format!("{:.1} % RH is out of range", reading.humidity));
    }
    Ok(())
}

/// Checks a PMS5003 frame makes sense: the size bins nest (PM1 ≤ PM2.5 ≤
/// PM10) and PM2.5 is within the sensor's 0–1000 µg/m³ range.
pub fn pm_plausible(pm: &PmReading) -> Result<(), String> {
    if pm.pm1_0 > pm.pm2_5 || pm.pm2_5 > pm.pm10_0 {
        return Err(format!(
            "sizes don't nest: pm1={} pm2.5={} pm10={}",
            pm.pm1_0, pm.pm2_5, pm.pm10_0
        ));
    }
    if pm.pm2_5 > 1_000 {
        return Err(format!("pm2.5={} is past the sensor's range", pm.pm2_5));
    }
    Ok(())
}

/// How long a button must read pressed to count as a press. Anything
/// shorter is a glitch: noise or a bad contact, not a finger.
pub const PRESS_MIN_MS: u64 = 30;

/// Button names, in the order [`ButtonWatch`] takes them.
pub const BUTTON_NAMES: [&str; 3] = ["right", "left", "pair"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonChange {
    /// Held for at least [`PRESS_MIN_MS`].
    Pressed(usize),
    /// Let go after a press.
    Released(usize),
    /// Read pressed for less than [`PRESS_MIN_MS`], this many ms.
    Glitch(usize, u64),
}

/// Turns raw button samples into presses, releases and glitches.
#[derive(Debug, Default)]
pub struct ButtonWatch {
    down_since: [Option<u64>; 3],
    pressed: [bool; 3],
}

impl ButtonWatch {
    /// Takes which buttons read as down at `now_ms` (right, left, pair).
    pub fn sample(&mut self, now_ms: u64, down: [bool; 3]) -> Vec<ButtonChange> {
        let mut changes = Vec::new();
        for (button, is_down) in down.into_iter().enumerate() {
            if is_down {
                let since = *self.down_since[button].get_or_insert(now_ms);
                if !self.pressed[button] && now_ms.saturating_sub(since) >= PRESS_MIN_MS {
                    self.pressed[button] = true;
                    changes.push(ButtonChange::Pressed(button));
                }
            } else if let Some(since) = self.down_since[button].take() {
                changes.push(if self.pressed[button] {
                    ButtonChange::Released(button)
                } else {
                    ButtonChange::Glitch(button, now_ms.saturating_sub(since))
                });
                self.pressed[button] = false;
            }
        }
        changes
    }
}

/// The OLED test screens, shown in order. Each shows something different
/// going wrong: dead pixels, stuck rows or columns, and a shifted or
/// mirrored image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OledPattern {
    /// Every pixel on.
    AllOn,
    /// A 4-pixel checkerboard.
    Checker,
    /// The same checkerboard, inverted.
    CheckerInverted,
    /// A one-pixel border with the words "TOP LEFT" in that corner.
    Frame,
}

pub const OLED_PATTERNS: [OledPattern; 4] = [
    OledPattern::AllOn,
    OledPattern::Checker,
    OledPattern::CheckerInverted,
    OledPattern::Frame,
];

impl OledPattern {
    /// What you should see, for the log.
    pub fn expect(self) -> &'static str {
        match self {
            Self::AllOn => "every pixel lit",
            Self::Checker => "an even checkerboard",
            Self::CheckerInverted => "the checkerboard swapped",
            Self::Frame => "a border on all four edges, TOP LEFT upright in that corner",
        }
    }

    pub fn draw<D: DrawTarget<Color = BinaryColor> + OriginDimensions>(self, target: &mut D) {
        let size = target.size();
        let _ = target.clear(BinaryColor::Off);
        match self {
            Self::AllOn => {
                let _ = target.clear(BinaryColor::On);
            }
            Self::Checker | Self::CheckerInverted => {
                let invert = self == Self::CheckerInverted;
                let pixels = (0..size.height as i32).flat_map(|y| {
                    (0..size.width as i32).map(move |x| {
                        let on = ((x / 4 + y / 4) % 2 == 0) != invert;
                        Pixel(Point::new(x, y), BinaryColor::from(on))
                    })
                });
                let _ = target.draw_iter(pixels);
            }
            Self::Frame => {
                let _ = Rectangle::new(Point::zero(), size)
                    .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
                    .draw(target);
                let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
                let _ = Text::with_baseline("TOP LEFT", Point::new(3, 3), style, Baseline::Top)
                    .draw(target);
                let centre = TextStyleBuilder::new()
                    .alignment(Alignment::Center)
                    .baseline(Baseline::Middle)
                    .build();
                let middle = Point::new(size.width as i32 / 2, size.height as i32 / 2);
                let _ = Text::with_text_style("Self-test", middle, style, centre).draw(target);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::{HEIGHT, WIDTH};

    #[test]
    fn parses_checks() {
        assert_eq!(Check::parse("all"), Some(Check::All));
        assert_eq!(Check::parse(" PMS "), Some(Check::Pms));
        assert_eq!(Check::parse("Oled"), Some(Check::Oled));
        assert_eq!(Check::parse("buttons"), Some(Check::Buttons));
        assert_eq!(Check::parse("toaster"), None);
        assert!(Check::All.includes(Check::Led));
        assert!(Check::Led.includes(Check::Led));
        assert!(!Check::Led.includes(Check::Pms));
    }

    #[test]
    fn a_request_is_taken_once() {
        request(Check::Sht30);
        assert_eq!(take_request(), Some(Check::Sht30));
        assert_eq!(take_request(), None);
    }

    #[test]
    fn summary_names_the_failures() {
        let mut report = Report::default();
        report.pass("sht30 read", "");
        report.fail("pms5003 wake", "");
        report.skip("button left", "");
        assert_eq!(
            report.summary(),
            "1 pass, 1 fail, 1 skip (failed: pms5003 wake)"
        );
    }

    #[test]
    fn climate_outside_a_room_fails() {
        let reading = |temperature_c, humidity| ClimateReading {
            temperature_c,
            humidity,
            heat_index_c: temperature_c,
        };
        assert!(climate_plausible(&reading(22.5, 45.0)).is_ok());
        assert!(climate_plausible(&reading(-45.0, 45.0)).is_err());
        assert!(climate_plausible(&reading(22.5, 101.0)).is_err());
    }

    #[test]
    fn pm_sizes_must_nest() {
        let pm = |pm1_0, pm2_5, pm10_0| PmReading {
            pm1_0,
            pm2_5,
            pm10_0,
            number_0_3: 0,
            number_0_5: 0,
            number_1_0: 0,
            number_2_5: 0,
            number_5_0: 0,
            number_10_0: 0,
        };
        assert!(pm_plausible(&pm(5, 8, 10)).is_ok());
        assert!(pm_plausible(&pm(0, 0, 0)).is_ok());
        assert!(pm_plausible(&pm(9, 8, 10)).is_err());
        assert!(pm_plausible(&pm(5, 1_200, 1_300)).is_err());
    }

    #[test]
    fn a_held_button_is_a_press_and_a_blip_is_a_glitch() {
        let mut watch = ButtonWatch::default();
        let left = [false, true, false];
        let none = [false; 3];
        assert_eq!(watch.sample(0, left), vec![]);
        assert_eq!(watch.sample(10, none), vec![ButtonChange::Glitch(1, 10)]);
        assert_eq!(watch.sample(100, left), vec![]);
        assert_eq!(
            watch.sample(100 + PRESS_MIN_MS, left),
            vec![ButtonChange::Pressed(1)]
        );
        assert_eq!(watch.sample(500, left), vec![], "a press fires once");
        assert_eq!(watch.sample(510, none), vec![ButtonChange::Released(1)]);
        assert_eq!(watch.sample(520, none), vec![]);
    }

    /// A 128x64 one-bit frame that counts lit pixels and anything off-screen.
    struct Frame {
        lit: Vec<bool>,
        off_screen: usize,
    }

    impl OriginDimensions for Frame {
        fn size(&self) -> Size {
            Size::new(WIDTH, HEIGHT)
        }
    }

    impl DrawTarget for Frame {
        type Color = BinaryColor;
        type Error = core::convert::Infallible;
        fn draw_iter<I: IntoIterator<Item = Pixel<BinaryColor>>>(
            &mut self,
            pixels: I,
        ) -> Result<(), Self::Error> {
            for Pixel(point, colour) in pixels {
                if point.x < 0 || point.y < 0 || point.x >= WIDTH as i32 || point.y >= HEIGHT as i32
                {
                    self.off_screen += 1;
                    continue;
                }
                self.lit[(point.y as u32 * WIDTH + point.x as u32) as usize] = colour.is_on();
            }
            Ok(())
        }
    }

    fn lit(pattern: OledPattern) -> usize {
        let mut frame = Frame {
            lit: vec![false; (WIDTH * HEIGHT) as usize],
            off_screen: 0,
        };
        pattern.draw(&mut frame);
        assert_eq!(frame.off_screen, 0, "{pattern:?} draws off the screen");
        frame.lit.iter().filter(|on| **on).count()
    }

    #[test]
    fn oled_patterns_fit_and_cover_the_screen() {
        let all = (WIDTH * HEIGHT) as usize;
        assert_eq!(lit(OledPattern::AllOn), all);
        assert_eq!(lit(OledPattern::Checker), all / 2);
        assert_eq!(lit(OledPattern::CheckerInverted), all / 2);
        let frame = lit(OledPattern::Frame);
        assert!(
            frame > 2 * (WIDTH + HEIGHT) as usize - 4,
            "the border is drawn"
        );
    }
}
