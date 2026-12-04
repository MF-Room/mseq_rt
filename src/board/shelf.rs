//! The objshelf store on the NOR flash (W25Q16JV on SPI2).
//!
//! The kernel mounts it at boot and keeps it with the app, which gets it in each call and loads and
//! saves its objects whenever it likes: at boot, or at runtime, from RAM as long as they are
//! cached. The kernel writes the
//! changes to the flash from the `flush` task, of the lowest priority, which the app and objshelf
//! trigger with [`crate::board::app::request_flush`].

use core::ops::Range;

use embedded_hal_bus::spi::{ExclusiveDevice, NoDelay};
use log::{debug, error, info, warn};
use objshelf::{
    ObjShelf,
    backend::nor::{NorBackend, NorConfig},
};
use rtic::Mutex;
use stm32f4xx_hal::{
    gpio::{Output, PB12, PB13, PB14, PB15, PinState, Speed},
    hal::delay::DelayNs,
    pac::SPI2,
    prelude::*,
    rcc::Rcc,
    spi::{Mode, Phase, Polarity, Spi},
};

use crate::board::driver::w25q16jv::{self, W25q16jv};
use crate::board::hosting::BoardApp;
use crate::board::sequencer::Sequencer;
use crate::board::time;
use crate::{CACHE_BYTES, STORE_BYTES};

/// The board's NOR flash, a W25Q16JV on SPI2, that holds the store.
pub type Flash = W25q16jv<ExclusiveDevice<Spi<SPI2>, PB12<Output>, NoDelay>>;
/// The store's backend, which the app is generic over.
pub type Backend = NorBackend<Flash>;
/// The app's store, on the NOR flash.
pub type Shelf = ObjShelf<Backend>;

/// The part of the NOR the store takes: all of it, `STORE_BYTES`. Mounting reads the header of each
/// sector and every page of the sectors in use: 0.42 s with 64 in use, up to about 2.4 s once wear
/// leveling has used them all. mseq_pcb_tb's NOR test erases and rewrites the last sector: run on a
/// board, it loses what the store kept there.
const REGION: Range<u32> = 0..STORE_BYTES as u32;

/// The pins of SPI2 and of the NOR's chip select.
pub struct Pins {
    pub sck: PB13,
    pub miso: PB14,
    pub mosi: PB15,
    pub cs: PB12,
}

/// Mounts the store, blocking until done. `on_full` runs when the changes not flushed yet fill
/// the cache.
///
/// Panics if the flash does not answer, or if the region holds something objshelf can't mount:
/// the flash is soldered on, so either means broken hardware, or another firmware's data.
pub fn mount(
    spi2: SPI2,
    pins: Pins,
    rcc: &mut Rcc,
    delay: &mut impl DelayNs,
    on_full: fn(),
) -> Shelf {
    let sck = pins.sck.into_alternate::<5>().speed(Speed::High);
    let miso = pins.miso.into_alternate::<5>();
    let mosi = pins.mosi.into_alternate::<5>().speed(Speed::High);
    let cs = pins.cs.into_push_pull_output_in_state(PinState::High);
    let mode = Mode {
        polarity: Polarity::IdleLow,
        phase: Phase::CaptureOnFirstTransition,
    };
    // APB1 / 2, 24 MHz. The FRAM shares the bus: the pull-up on its chip select (PB10) keeps it
    // deselected.
    let spi = Spi::new(
        spi2,
        (Some(sck), Some(miso), Some(mosi)),
        mode,
        25.MHz(),
        rcc,
    );
    let Ok(spi) = ExclusiveDevice::new_no_delay(spi, cs);
    let start = time::uptime_us();
    let flash = W25q16jv::new(spi, delay).unwrap_or_else(|e| panic!("NOR flash: {e:?}"));
    let mut shelf = Shelf::mount(
        NorConfig {
            flash,
            range: REGION,
        },
        CACHE_BYTES,
        on_full,
    )
    .unwrap_or_else(|e| panic!("Store: {e:?}"));
    let usage = objshelf::usage(&mut shelf);
    let most_worn = objshelf::wear(&mut shelf).map_or(0, |wear| wear.most_worn);
    info!(
        target: "store",
        "Mounted in {} ms: {} objects, {} of {} bytes used, most worn sector at {} of {} erases",
        (time::uptime_us() - start) / 1000,
        usage.objects,
        usage.used,
        usage.capacity,
        most_worn,
        w25q16jv::ENDURANCE
    );
    shelf
}

/// Writes the store's changes to the flash, in the caller's task: about 3 ms per small object,
/// and up to 400 ms more when a sector must be erased.
///
/// objshelf takes the lock only for short steps, and writes outside of it, so the tasks sharing
/// `seq` keep running meanwhile. An object being written reads as busy (`Ok(None)`) to the app
/// until it is done.
pub fn flush(seq: &mut impl Mutex<T = Sequencer<BoardApp>>) {
    let start = time::uptime_us();
    match objshelf::flush(&mut ShelfLock(seq)) {
        Ok(Some(())) => debug!(
            target: "store",
            "Flushed in {} ms",
            (time::uptime_us() - start) / 1000
        ),
        // Every flush runs at the same priority, so none preempts another.
        Ok(None) => warn!(target: "store", "Flush preempted by another"),
        Err(e) => error!(target: "store", "Flush failed: {e:?}"),
    }
}

/// The app's store, locked through the resource that holds the app.
struct ShelfLock<'a, M>(&'a mut M);

impl<M: Mutex<T = Sequencer<BoardApp>>> Mutex for ShelfLock<'_, M> {
    type T = Shelf;

    fn lock<R>(&mut self, f: impl FnOnce(&mut Shelf) -> R) -> R {
        self.0.lock(|seq| f(seq.app_mut().store()))
    }
}
