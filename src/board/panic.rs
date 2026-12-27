//! The panic handler: logs the panic, turns off the notes on MIDI OUT, shows the panic on the
//! OLED, and halts. RESET starts the app again.
//!
//! ```text
//! Panicked at
//! app/lib.rs:42
//! called
//! `Option::unwrap()` on
//! a `None` value
//! ```
//!
//! The screen shows the place's folder, file and line, then the message, word-wrapped, in the 4
//! lines below. A longer message moves up: its first lines stay [`HOLD_MS`], then it moves a
//! line every [`STEP_MS`], its last lines stay [`HOLD_MS`], and it starts again. The screen shows
//! up to 512 bytes of the message, and the log all of it, with the place in full. It is logged
//! first, as any record: on RTT, which never blocks.
//!
//! The `screen` task owns the OLED, and the panic may have cut one of its transfers, or one of the
//! boot animation's. So the handler takes the peripherals back and sets the screen up again as
//! `init` does: `oled::bus` ends a cut transfer and resets I2C1, then `oled::connect` initializes
//! the module. That takes the clocks `init` set, which [`screen_ready`] keeps once the module has
//! answered: before that, or without a module, the panic is only logged.
//!
//! The notes the app played would hang on the synths: the handler sends All Notes Off (CC 123) on
//! the 16 channels, about 15 ms of MIDI, which ends a message that the panic cut too. The USART1
//! interrupt, which sends MIDI OUT's queue, never runs again, so the handler writes USART1 itself,
//! once `init` has set it up.
//!
//! The handler also turns off USB MIDI's power and its LED, as a reset does.

use core::cell::Cell;
use core::fmt::{self, Write};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m::interrupt::{self, Mutex};
use heapless::String;
use log::{error, trace, warn};
use mseq_drivers::canvas::Canvas;
use stm32f4xx_hal::{
    dwt::{Delay, DwtExt},
    gpio::GpioExt,
    hal::delay::DelayNs,
    pac,
    rcc::{Clocks, RccExt},
};

use crate::TEXT_LINES;
use crate::board::midi::CC;
use crate::board::oled::{self, Panel};
use crate::board::usb;
use crate::text::{short_path, wrap};

/// How long a long message's first lines, and its last, stay up, in ms.
const HOLD_MS: u32 = 3000;

/// How long each of its other positions stays up, a line apart, in ms.
const STEP_MS: u32 = 1000;

/// The screen's lines for the message, under the title and the place.
const MESSAGE_LINES: usize = TEXT_LINES - 2;

/// The MIDI controller All Notes Off.
const ALL_NOTES_OFF: u8 = 123;

/// The clocks `init` set, once the OLED answered.
static CLOCKS: Mutex<Cell<Option<Clocks>>> = Mutex::new(Cell::new(None));

/// Set by the first panic: a panic in the handler, while it shows the first, only halts.
static PANICKED: AtomicBool = AtomicBool::new(false);

/// Lets the handler show a panic on the OLED, which answered with these `clocks` set.
pub fn screen_ready(clocks: Clocks) {
    interrupt::free(|cs| CLOCKS.borrow(cs).set(Some(clocks)));
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    interrupt::disable();
    if !PANICKED.swap(true, Ordering::Relaxed) {
        match info.location() {
            Some(at) => error!(target: "kernel", "Panicked at {at}: {}", info.message()),
            None => error!(target: "kernel", "Panicked: {}", info.message()),
        }
        notes_off();
        usb::off();
        if let Some(screen) = interrupt::free(|cs| CLOCKS.borrow(cs).get()).and_then(screen) {
            show(info, screen);
        }
    }
    halt()
}

/// Sends All Notes Off on MIDI OUT's 16 channels, if `init` set USART1 up.
fn notes_off() {
    // SAFETY: the interrupts are off and the handler never returns: the USART1 interrupt, which
    // writes USART1 otherwise, never runs again.
    let usart = unsafe { &*pac::USART1::ptr() };
    let cr1 = usart.cr1().read();
    if cr1.ue().bit_is_clear() || cr1.te().bit_is_clear() {
        return;
    }
    for channel in 0..16 {
        for byte in [CC | channel, ALL_NOTES_OFF, 0] {
            while usart.sr().read().txe().bit_is_clear() {}
            usart.dr().write(|w| w.dr().set(byte.into()));
        }
    }
    while usart.sr().read().tc().bit_is_clear() {}
}

/// The OLED, set up again from its peripherals, and a delay that runs with the interrupts off.
fn screen(clocks: Clocks) -> Option<(Panel, Delay)> {
    // SAFETY: the interrupts are off and the handler never returns: nothing else uses the
    // peripherals again. Splitting GPIOB resets its pins, as a reset would.
    let (dp, cp) = unsafe { (pac::Peripherals::steal(), cortex_m::Peripherals::steal()) };
    let mut rcc = dp.RCC.constrain();
    rcc.clocks = clocks;
    let gpiob = dp.GPIOB.split(&mut rcc);
    let mut delay = cp.DWT.constrain(cp.DCB, &clocks).delay();
    let panel =
        oled::bus(dp.I2C1, gpiob.pb6, gpiob.pb7, &mut rcc, &mut delay).and_then(oled::connect)?;
    Some((panel, delay))
}

/// Shows the panic on `panel` until a reset. A message longer than the screen's lines for it moves
/// up, then starts again, over and over.
fn show(info: &PanicInfo, (mut panel, mut delay): (Panel, Delay)) -> ! {
    let mut place = String::<64>::new();
    let mut message = String::<512>::new();
    if let Some(at) = info.location() {
        write!(Cut(&mut place), "{}:{}", short_path(at.file()), at.line()).ok();
    }
    write!(Cut(&mut message), "{}", info.message()).ok();
    // The message's first line on the screen, from the first to `last`, then the first again.
    let last = wrap(&message).count().saturating_sub(MESSAGE_LINES);
    let mut first = 0;
    let mut canvas = Canvas::new();
    let mut failing = false;
    loop {
        canvas.draw_lines(
            ["Panicked at", place.as_str()]
                .into_iter()
                .chain(wrap(&message).skip(first)),
        );
        match panel.show(canvas.frame()) {
            Ok(bytes) => {
                trace!(target: "screen", "Sent {bytes} bytes");
                failing = false;
            }
            Err(e) => {
                if !failing {
                    warn!(target: "screen", "Send failed: {e:?}, trying again");
                }
                failing = true;
            }
        }
        // A message that fits stays, once sent.
        if last == 0 && !failing {
            halt();
        }
        delay.delay_ms(if first == 0 || first == last {
            HOLD_MS
        } else {
            STEP_MS
        });
        first = if first == last { 0 } else { first + 1 };
    }
}

/// Halts for good: a busy loop, as `idle`'s, keeps RTT readable.
fn halt() -> ! {
    loop {
        cortex_m::asm::nop();
    }
}

/// Writes what fits of the text into its string, then fails: the panic's text, without the heap.
struct Cut<'a, const N: usize>(&'a mut String<N>);

impl<const N: usize> Write for Cut<'_, N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        text.chars()
            .try_for_each(|c| self.0.push(c))
            .map_err(|_| fmt::Error)
    }
}
