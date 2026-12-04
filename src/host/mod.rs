//! What the platforms use to host an app: an app needs none of this.
//!
//! The crate has two platforms, the board's kernel and the desktop runner. Each:
//!
//! 1. mounts the app's store, of [`STORE_BYTES`](crate::STORE_BYTES) with a cache of
//!    [`CACHE_BYTES`](crate::CACHE_BYTES);
//! 2. builds a [`Platform`], what it gives the app, and hands both to [`Hosted::new`], which builds
//!    the app;
//! 3. drives the [`Hosted`], a `Conductor`, through mseq_core's steps;
//! 4. writes the store's changes when the app asks, and shows its screen.
//!
//! The repository's tester also uses it: its desktop side runs the demo on desktop mseq without
//! `desktop::run`, so that it knows when mseq has opened its MIDI ports.

mod hosted;

pub use hosted::Hosted;

use core::cell::Cell;

use critical_section::Mutex;

use crate::Mode;

/// What a platform gives the app it runs, for [`Hosted::new`] to install before it builds the app.
/// The app reads it with [`flush`](crate::flush), [`mode`](crate::mode) and
/// [`seed`](crate::seed).
#[derive(Clone, Copy, Debug)]
pub struct Platform {
    pub(crate) flush: fn(),
    pub(crate) mode: Mode,
    pub(crate) seed: u64,
}

impl Platform {
    /// - `flush`: has the store's changes written, in the background. Also objshelf's `on_full`.
    /// - `mode`: whether the sequencer makes its own clock.
    /// - `seed`: random.
    pub const fn new(flush: fn(), mode: Mode, seed: u64) -> Self {
        Self { flush, mode, seed }
    }

    /// Makes this the platform that the app reads.
    fn install(self) {
        critical_section::with(|cs| PLATFORM.borrow(cs).set(self));
    }

    /// The platform the app reads.
    pub(crate) fn current() -> Self {
        critical_section::with(|cs| PLATFORM.borrow(cs).get())
    }
}

/// The platform of the app being run: one at a time, on the desktop as on the board. Until a
/// platform builds an app, no flush, master mode and seed 0.
static PLATFORM: Mutex<Cell<Platform>> =
    Mutex::new(Cell::new(Platform::new(no_flush, Mode::Master, 0)));

fn no_flush() {}
