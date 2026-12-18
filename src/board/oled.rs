//! The OLED, on the I2C header J1 (I2C1: PB6 SCL, PB7 SDA): an HS242L03B2C01 module, with an
//! SSD1309. The kernel's `init` sets it up and plays the boot animation on it, whose last frame
//! stays up while the store mounts. Then the `screen` task takes it, to show the app's screen.
//!
//! The module carries the bus's pull-ups, and the HAL's I2C waits on the bus without a timeout:
//! without the module, the first transfer would hang, and with it every task of priority 1, the
//! store's flush included. So the kernel checks the lines first, and runs without a screen if they
//! are not idle. A module unplugged while the board runs would still hang them.
//!
//! A reset does not reset the module: one that lands while the kernel draws, as the RESET button's
//! may, leaves it holding SDA low. The check first ends that transfer, with mseq_drivers'
//! `free_bus`. A panic does the same: the panic handler sets the screen up again with `bus` and
//! `connect`, to show it.

use core::hint;

use log::{debug, info, trace, warn};
use mseq_drivers::canvas::{self, Canvas};
use mseq_drivers::i2c::{NotIdle, free_bus};
use mseq_drivers::ssd1309::{self, Ssd1309};
use stm32f4xx_hal::{
    gpio::{PB6, PB7, PinState, Pull},
    hal::delay::DelayNs,
    i2c::I2c,
    pac::I2C1,
    prelude::*,
    rcc::Rcc,
};

use crate::board::splash::{self, Splash};
use crate::board::time;

pub type Bus = I2c<I2C1>;
pub type Panel = Ssd1309<Bus>;

// The text both platforms show is what the board's canvas draws.
const _: () = assert!(crate::TEXT_COLUMNS == canvas::COLUMNS && crate::TEXT_LINES == canvas::LINES);

/// The SSD1309's maximum, I2C's fast mode.
const FREQUENCY_KHZ: u32 = 400;

/// How long the module takes to settle after power-up, its boost converter and its reset, in µs:
/// what the test bench waits. Counted on the uptime clock, which starts a little after the reset.
const POWER_UP_US: u64 = 100_000;

/// I2C1, if both lines are idle high, as the module's pull-ups hold them, once a transfer that a
/// reset cut is ended: `None`, with a warning, if no module is there.
pub fn bus(i2c1: I2C1, scl: PB6, sda: PB7, rcc: &mut Rcc, delay: &mut impl DelayNs) -> Option<Bus> {
    // Released, against the internal pull-downs, which only the module's pull-ups overcome.
    let mut scl = scl
        .into_open_drain_output_in_state(PinState::High)
        .internal_resistor(Pull::Down);
    let mut sda = sda
        .into_open_drain_output_in_state(PinState::High)
        .internal_resistor(Pull::Down);
    match free_bus(&mut scl, &mut sda, delay) {
        Ok(0) => {}
        Ok(clocks) => info!(
            target: "screen",
            "Freed the I2C bus with {clocks} clock pulse(s): a reset had cut a transfer"
        ),
        Err(NotIdle { scl_high, sda_high }) => {
            warn!(
                target: "screen",
                "I2C lines not idle (SCL {}, SDA {}): running without a screen",
                level(scl_high),
                level(sda_high)
            );
            return None;
        }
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

/// Initializes the module on `bus`, once it has settled after power-up: `None`, with a warning, if
/// it does not answer.
pub fn connect(bus: Bus) -> Option<Panel> {
    while time::uptime_us() < POWER_UP_US {
        hint::spin_loop();
    }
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

/// Plays the boot animation on `panel`, a frame every [`splash::FRAME_US`], blocking: it is timed
/// on the uptime clock, which runs with interrupts disabled, as they are in `init`. The last frame
/// stays up until the `screen` task sends the app's screen. A failed send stops the animation,
/// with a warning: the panel then takes the whole of the next frame.
pub fn play(panel: &mut Panel, mut splash: Splash) {
    let mut canvas = Canvas::new();
    let start = time::uptime_us();
    let mut frames = 0;
    while splash.draw_next(&mut canvas) {
        let due = start + frames * splash::FRAME_US;
        while time::uptime_us() < due {
            hint::spin_loop();
        }
        match panel.show(canvas.frame()) {
            Ok(bytes) => trace!(target: "screen", "Sent {bytes} bytes"),
            Err(e) => {
                warn!(target: "screen", "Send failed: {e:?}, boot animation stopped");
                return;
            }
        }
        frames += 1;
    }
    debug!(
        target: "screen",
        "Boot animation: {frames} frames in {} ms",
        (time::uptime_us() - start) / 1000
    );
}

fn level(high: bool) -> &'static str {
    if high { "high" } else { "low" }
}
