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

    /// The platform the app reads: on the desktop target, the one of the `Sim` calling the app on
    /// this thread, if any, else the one installed.
    pub(crate) fn current() -> Self {
        #[cfg(not(target_os = "none"))]
        if let Some(platform) = SCOPED.get() {
            return platform;
        }
        critical_section::with(|cs| PLATFORM.borrow(cs).get())
    }

    /// Runs `f` with this the platform the app reads, on this thread only: what a
    /// [`Sim`](crate::sim::Sim) gives the app it runs, without touching the platform installed, so
    /// that tests run side by side, each with its own.
    #[cfg(not(target_os = "none"))]
    pub(crate) fn scoped<R>(self, f: impl FnOnce() -> R) -> R {
        /// Puts the previous platform back, even if `f` panics.
        struct Restore(Option<Platform>);

        impl Drop for Restore {
            fn drop(&mut self) {
                SCOPED.set(self.0);
            }
        }

        let _restore = Restore(SCOPED.replace(Some(self)));
        f()
    }
}

#[cfg(not(target_os = "none"))]
std::thread_local! {
    /// The platform of the [`Sim`](crate::sim::Sim) calling the app on this thread: see
    /// [`Platform::scoped`].
    static SCOPED: Cell<Option<Platform>> = const { Cell::new(None) };
}

/// The platform of the app being run: one at a time, on the desktop as on the board. Until a
/// platform builds an app, no flush, master mode and seed 0.
static PLATFORM: Mutex<Cell<Platform>> =
    Mutex::new(Cell::new(Platform::new(no_flush, Mode::Master, 0)));

fn no_flush() {}
