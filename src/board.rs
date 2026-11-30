//! Wiring and hardware initialization for the ESP32-S3 AirMonitor board.

use std::sync::{Arc, Mutex};

use esp_idf_svc::hal::{
    gpio::{self, Pins},
    i2c::{I2cConfig, I2cDriver, I2C0},
    uart::{config::Config as UartConfig, UartDriver, UART1},
    units::{Hertz, KiloHertz},
};

use crate::{
    buttons::esp::EspButtons,
    led::esp::{self as led, LedHandle},
    sensors::esp::{Pms5003, SharedI2c},
};

pub struct Board {
    pub shared_i2c: SharedI2c,
    pub pms5003: Pms5003,
    /// Whether the boot-time wake command reached the PMS5003. If it didn't,
    /// the firmware carries on and the duty cycle tries again next burst.
    pub pms5003_woke: bool,
    pub buttons: EspButtons,
    pub led: LedHandle,
}

impl Board {
    pub fn new(pins: Pins, i2c0: I2C0<'static>, uart1: UART1<'static>) -> anyhow::Result<Self> {
        // WS2812 status LED: D1 on the SMT board and the onboard LED on
        // DevKitC-1 v1.0 use GPIO 48; DevKitC-1 v1.1 moved it to GPIO 38.
        // Both get the same frames, and neither pin is used for anything else.
        let led = led::start(pins.gpio48, pins.gpio38);

        let i2c_config = I2cConfig::new().baudrate(KiloHertz(400).into());
        // Proto2 pin map (rev B and later); it lets every trace fit on one copper layer.
        let i2c = I2cDriver::new(i2c0, pins.gpio5, pins.gpio4, &i2c_config)?;
        let shared_i2c = SharedI2c(Arc::new(Mutex::new(i2c)));

        let uart_config = UartConfig::new().baudrate(Hertz(9_600));
        let uart = UartDriver::new(
            uart1,
            pins.gpio18, // ESP TX -> PMS5003 RX
            pins.gpio17, // ESP RX <- PMS5003 TX
            Option::<gpio::Gpio0>::None,
            Option::<gpio::Gpio1>::None,
            &uart_config,
        )?;

        // The PMS5003 has a 4-wire cable (TX RX VCC GND), so SET and RESET
        // aren't wired. A floating SET keeps it running (manual, page 4), and
        // it sleeps and wakes by UART command. GPIO 8 and 16 are free.
        let mut pms5003 = Pms5003::new(uart);
        let pms5003_woke = match pms5003.wake() {
            Ok(()) => true,
            Err(error) => {
                log::warn!(target: "event::sensor", "PMS5003 wake at boot failed: {error:?}");
                false
            }
        };

        Ok(Self {
            shared_i2c,
            pms5003,
            pms5003_woke,
            // Right, left, pair.
            buttons: EspButtons::new(pins.gpio15, pins.gpio6, pins.gpio7)?,
            led,
        })
    }
}
