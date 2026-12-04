//! What the platform gives the app: [`flush`], [`mode`] and [`seed`].
//!
//! The platform sets them when it builds the app, through [`Hosted::new`](crate::Hosted::new), and
//! they hold for the whole run. Before that, as in a test that builds an app without `Hosted`,
//! [`flush`] does nothing, the mode is [`Mode::Master`] and the seed 0.

use core::cell::Cell;

use critical_section::Mutex;

/// Whether the sequencer makes its own clock, or follows an external one: see [`mode`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The sequencer makes its own clock and transport.
    Master,
    /// The sequencer follows the clock and transport of its clock source: MIDI IN 1 on the board,
    /// the input marked `slave` on the desktop. The tempo is then the source's: see
    /// [`Context::get_bpm`](mseq_core::Context::get_bpm).
    Slave,
}

/// What a platform gives the app it runs, for [`Hosted::new`](crate::Hosted::new) to install before
/// it builds the app. The app reads it with [`flush`], [`mode`] and [`seed`].
#[derive(Clone, Copy, Debug)]
pub struct Platform {
    flush: fn(),
    mode: Mode,
    seed: u64,
}

impl Platform {
    /// - `flush`: has the store's changes written, in the background. Also objshelf's `on_full`.
    /// - `mode`: whether the sequencer makes its own clock.
    /// - `seed`: random.
    pub const fn new(flush: fn(), mode: Mode, seed: u64) -> Self {
        Self { flush, mode, seed }
    }

    /// Makes this the platform that [`flush`], [`mode`] and [`seed`] read.
    pub(crate) fn install(self) {
        critical_section::with(|cs| PLATFORM.borrow(cs).set(self));
    }
}

/// The platform of the app being run: one at a time, on the desktop as on the board.
static PLATFORM: Mutex<Cell<Platform>> =
    Mutex::new(Cell::new(Platform::new(no_flush, Mode::Master, 0)));

fn no_flush() {}

fn platform() -> Platform {
    critical_section::with(|cs| PLATFORM.borrow(cs).get())
}

/// Asks the platform to write the store's changes, later, in the background. Cheap, and callable
/// from any of the app's methods, `new` included. objshelf also asks for it when the changes not
/// written yet fill its cache.
pub fn flush() {
    (platform().flush)()
}

/// Whether the sequencer makes its own clock: on the board, switch SW3 (or `MODE` at build time);
/// on the desktop, whether an input is marked `slave`. Read once, at startup: it changes on the
/// next run only.
pub fn mode() -> Mode {
    platform().mode
}

/// A random number, the same for the whole run, for the app to seed its own generator: from the
/// hardware RNG on the board, from the operating system on the desktop.
pub fn seed() -> u64 {
    platform().seed
}
