//! The OLED, on the I2C header J1 (I2C1: PB6 SCL, PB7 SDA): an HS242L03B2C01 module, on whose
//! SSD1309 the `screen` task shows the canvas.
//!
//! The module carries the bus's pull-ups, and the HAL's I2C waits on the bus without a timeout:
//! without the module, the first transfer would hang, and with it every task of priority 1, the
//! store's flush included. So the kernel checks the lines first, and runs without a screen if they
//! are not idle. A module unplugged while the board runs would still hang them.

use log::{info, warn};
use stm32f4xx_hal::{
    gpio::{PB6, PB7, Pull},
    hal::delay::DelayNs,
    i2c::I2c,
    pac::I2C1,
    prelude::*,
    rcc::Rcc,
};

use crate::board::driver::ssd1309::{self, Ssd1309};

pub type Bus = I2c<I2C1>;
pub type Panel = Ssd1309<Bus>;

/// The SSD1309's maximum, I2C's fast mode.
const FREQUENCY_KHZ: u32 = 400;

/// I2C1, if both lines are idle high, as the module's pull-ups hold them: `None`, with a warning,
/// if no module is there.
pub fn bus(i2c1: I2C1, scl: PB6, sda: PB7, rcc: &mut Rcc, delay: &mut impl DelayNs) -> Option<Bus> {
    // Against the internal pull-downs, which only the module's pull-ups overcome.
    let scl = scl.into_pull_down_input();
    let sda = sda.into_pull_down_input();
    delay.delay_us(10);
    let (scl_high, sda_high) = (scl.is_high(), sda.is_high());
    if !(scl_high && sda_high) {
        warn!(
            target: "screen",
            "I2C lines not idle (SCL {}, SDA {}): running without a screen",
            level(scl_high),
            level(sda_high)
        );
        return None;
    }
    // A change of mode keeps the pull-downs, which would weaken the high level.
    let scl = scl
        .into_alternate::<4>()
        .set_open_drain()
        .internal_resistor(Pull::None);
    let sda = sda
        .into_alternate::<4>()
        .set_open_drain()
        .internal_resistor(Pull::None);
    Some(I2c::new(i2c1, (scl, sda), FREQUENCY_KHZ.kHz(), rcc))
}

/// Initializes the module on `bus`: `None`, with a warning, if it does not answer.
pub fn connect(bus: Bus) -> Option<Panel> {
    match Ssd1309::new(bus) {
        Ok(panel) => {
            info!(
                target: "screen",
                "SSD1309 at {:#04x}, I2C at {FREQUENCY_KHZ} kHz",
                panel.address()
            );
            Some(panel)
        }
        Err(ssd1309::Error::NotFound) => {
            warn!(
                target: "screen",
                "No SSD1309 answered at 0x3c or 0x3d: running without a screen"
            );
            None
        }
        Err(ssd1309::Error::I2c(e)) => {
            warn!(target: "screen", "SSD1309: {e:?}, running without a screen");
            None
        }
    }
}

fn level(high: bool) -> &'static str {
    if high { "high" } else { "low" }
}
