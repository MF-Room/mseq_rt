//! Runs an app without MIDI ports or real time, for its tests: [`Sim`].
//!
//! A [`Sim`] runs the app as the board's kernel does, the same steps of mseq_core in the same order,
//! but on the test's thread: each [`tick`](Sim::tick) is a clock, each [`input`](Sim::input) a
//! message on one of the board's MIDI inputs, at once. What the app sends is recorded with the step
//! it goes out on ([`Sent`]), and its screen reads as the board draws it
//! ([`screen`](Sim::screen)). A bar takes microseconds, so a test can sweep every pattern and
//! every control of an app.
//!
//! The store is on a [`RamFlash`], the board's flash kept in RAM, with the board's NOR backend. The
//! flash outlives the store on it, as the board's chip outlives a reset. A test fills it before the
//! app boots, and reads what the app saved after [`finish`](Sim::finish), or boots the app on it
//! again, as the board's next boot does.
//!
//! What the app reads from the platform, [`flush`](crate::flush), [`mode`](crate::mode) and
//! [`seed`](crate::seed), is each sim's own, so tests run side by side.
//!
//! [`HeapMeter`], made the test program's allocator, measures the heap the app takes while it
//! runs in a sim, for a test that it fits the board's [`HEAP_SIZE`](crate::HEAP_SIZE).
//!
//! # Example
//!
//! An app that plays C4 (MIDI note 48) on each beat, transposed by CC 1:
//!
//! ```
//! use mseq_rt::mseq_core::{Context, Instruction, MidiMessage, MidiNote, Note, TICKS_PER_BEAT};
//! use mseq_rt::objshelf::{ObjShelf, backend::Backend};
//! use mseq_rt::sim::{Options, RamFlash, Sent, Sim};
//! use mseq_rt::App;
//!
//! struct Beat {
//!     note: MidiNote,
//! }
//!
//! impl<B: Backend> App<B> for Beat {
//!     fn new(_: &mut ObjShelf<B>) -> Self {
//!         Beat { note: MidiNote::new(Note::C, 4, 100) }
//!     }
//!
//!     fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
//!         context.start();
//!         vec![]
//!     }
//!
//!     fn update(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
//!         if !context.get_step().is_multiple_of(TICKS_PER_BEAT) {
//!             return vec![];
//!         }
//!         vec![Instruction::PlayNote { midi_note: self.note, len: TICKS_PER_BEAT / 2, channel_id: 1 }]
//!     }
//!
//!     fn handle_input(
//!         &mut self,
//!         _: usize,
//!         input: MidiMessage,
//!         _: &Context,
//!         _: &mut ObjShelf<B>,
//!     ) -> Vec<Instruction> {
//!         if let MidiMessage::CC { controller: 1, value, .. } = input {
//!             self.note = MidiNote::new(Note::C, 4, 100).transpose(value as i8);
//!         }
//!         vec![]
//!     }
//!
//!     fn screen(&self, context: &Context) -> String {
//!         format!("Beat {}", context.get_step() / TICKS_PER_BEAT)
//!     }
//! }
//!
//! let flash = RamFlash::new();
//! let mut sim = Sim::<Beat>::boot(&flash, Options::default()).unwrap();
//! // Steps 0 to 29, then CC 1 on MIDI IN, between steps 29 and 30.
//! sim.ticks(30);
//! sim.input(mseq_rt::input::MIDI_IN, MidiMessage::CC { channel: 1, controller: 1, value: 2 });
//! sim.ticks(20);
//! assert_eq!(sim.screen(), ["Beat 2"]);
//!
//! // The notes played, and the steps they went out on.
//! let note_ons: Vec<(u32, u8)> = sim
//!     .take_sent()
//!     .into_iter()
//!     .filter_map(|Sent { step, message }| match message {
//!         MidiMessage::NoteOn { note, .. } => Some((step, note.midi_value())),
//!         _ => None,
//!     })
//!     .collect();
//! assert_eq!(note_ons, [(0, 48), (24, 48), (48, 50)]);
//! sim.finish().unwrap();
//! ```

mod meter;
#[cfg(test)]
mod tests;

pub use meter::HeapMeter;

use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::fmt::{self, Debug};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use embedded_storage::nor_flash::{
    ErrorType, NorFlash, NorFlashErrorKind, ReadNorFlash, check_erase, check_read, check_write,
};
use mseq_core::{Context, InputQueue, MidiController, MidiMessage, MidiNote, MidiOut};
use objshelf::ObjShelf;
use objshelf::backend::Backend;
use objshelf::backend::nor::{NorBackend, NorConfig, NorError};

use crate::host::{Hosted, Platform};
use crate::{App, CACHE_BYTES, Mode, STORE_BYTES, text_lines};

/// How a [`Sim`] runs the app: [`Options::default`] is master mode, with seed 0.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// What [`mode`](crate::mode) gives the app. In [`Mode::Slave`], the sequencer follows the
    /// clock and transport of the clock source: the first input that sends transport to
    /// [`Sim::input`].
    pub mode: Mode,
    /// What [`seed`](crate::seed) gives the app.
    pub seed: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Master,
            seed: 0,
        }
    }
}

/// A message the app's MIDI output sent, and the step it went out on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sent {
    /// The step it went out on: for a Clock and the notes it plays, the step that Clock plays; for
    /// a message sent between two clocks, by an input or the transport, the next step to play.
    /// The step stays while the sequencer is paused, and a Start takes it back to 0.
    pub step: u32,
    /// The message: all of them, Clocks included, in the order they went out. Keep those of the
    /// app with `!message.is_transport()`.
    pub message: MidiMessage,
}

/// An app run without MIDI ports or real time, step by step: see the [module](self).
///
/// It runs as on the board, master or slave as [`Options::mode`] says:
///
/// 1. [`boot`](Self::boot) mounts the store on the flash and builds the app on it, then calls
///    `init`, and in master mode prepares step 0.
/// 2. Each [`tick`](Self::tick) is a clock. Each [`input`](Self::input) is a message from one of
///    the board's MIDI inputs, handed over between two clocks.
/// 3. [`finish`](Self::finish) ends the run: it sends what the app's end sends, and writes the
///    store.
///
/// The store's changes are written when the app calls [`flush`](crate::flush), or when they fill
/// objshelf's cache, as on the board, but at once, right after the call to the app that asked: an
/// object never reads as busy. After the app has quit ([`Context::quit`]), nothing happens.
///
/// # Panics
///
/// When the store fails to write, with the error: a full store, or a failing backend.
pub struct Sim<A, B: Backend = RamBackend> {
    hosted: Hosted<A, B>,
    context: Context,
    controller: MidiController<Wire>,
    wire: Wire,
    platform: Platform,
    sent: Vec<Sent>,
    flushes: usize,
    /// In slave mode, the input that the sequencer follows, once one sent transport.
    source: Option<usize>,
    finished: bool,
}

impl<A: App<B>, B: Backend> Sim<A, B>
where
    B::Error: Debug,
{
    /// [`boot`](Sim::boot), on the store of any objshelf backend: mounts it from `config`.
    ///
    /// Hidden, and to go at the next breaking release. Tests boot on a [`RamFlash`], with `boot`.
    #[doc(hidden)]
    pub fn new(config: B::Config, options: Options) -> Result<Self, objshelf::Error<B::Error>> {
        let store = ObjShelf::mount(config, CACHE_BYTES, ask_flush)?;
        let platform = Platform::new(ask_flush, options.mode, options.seed);
        let wire = Wire::default();
        let mut sim = Self {
            hosted: platform.scoped(|| Hosted::build(store)),
            context: Context::default(),
            controller: MidiController::new(wire.clone()),
            wire,
            platform,
            sent: Vec::new(),
            flushes: 0,
            source: None,
            finished: false,
        };
        sim.serve_flush();
        sim.call(|context, hosted, controller| match options.mode {
            Mode::Master => {
                context.init(hosted, controller);
                context.process_pre_tick(hosted, controller);
            }
            Mode::Slave => context.init_slave(hosted, controller),
        });
        sim.record(sim.context.get_step());
        Ok(sim)
    }

    /// A clock: in master mode, the clock of the sequencer, which plays the step prepared, then
    /// prepares the next one with the app's `update`. In slave mode, a Clock of the clock source,
    /// as [`input`](Self::input) takes it, whether an input is the source yet or not.
    pub fn tick(&mut self) {
        if self.finished {
            return;
        }
        if self.platform.mode == Mode::Slave {
            self.clock_source(MidiMessage::Clock);
            return;
        }
        let step = self.context.get_step();
        self.context.process_post_tick(&mut self.controller);
        self.record(step);
        if self.quit() {
            return;
        }
        self.call(|context, hosted, controller| context.process_pre_tick(hosted, controller));
        self.record(self.context.get_step());
    }

    /// `count` clocks: see [`tick`](Self::tick). A beat is
    /// [`TICKS_PER_BEAT`](mseq_core::TICKS_PER_BEAT), 24.
    pub fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.tick();
        }
    }

    /// A message on the board's MIDI input `input_id`, one of [`input`](crate::input):
    /// [`MIDI_IN`](crate::input::MIDI_IN), [`MIDI_SYNC`](crate::input::MIDI_SYNC) or
    /// [`USB_MIDI`](crate::input::USB_MIDI).
    ///
    /// As on the board, a channel message goes to the app's `handle_input`. In slave mode, the
    /// transport of the clock source drives the sequencer instead: a Clock plays a step, as a
    /// [`tick`](Self::tick) does, and a Start, Stop or Continue applies at once. The clock source is
    /// the first input to send transport. On the board, another input can take over 500 ms after
    /// the source's last Clock. The sim has no time, so its source stays for the whole run. The
    /// transport of the other inputs is dropped, and all of it in master mode.
    ///
    /// In master mode, the next step is prepared already, as on the board: what the input changes
    /// in the app's `update` plays from the step after it. In slave mode, the step is prepared on
    /// its Clock, after the input.
    pub fn input(&mut self, input_id: usize, message: MidiMessage) {
        if self.finished {
            return;
        }
        if message.is_transport() {
            if self.platform.mode == Mode::Slave && *self.source.get_or_insert(input_id) == input_id
            {
                self.clock_source(message);
            }
            return;
        }
        self.call(|context, hosted, controller| {
            context.handle_input(input_id, hosted, controller, InputQueue::from([message]));
        });
        self.record(self.context.get_step());
    }

    /// What the app has sent since the last call, from the start for the first one.
    pub fn take_sent(&mut self) -> Vec<Sent> {
        std::mem::take(&mut self.sent)
    }

    /// The lines that the board's screen shows now: those of the app's
    /// [`screen`](App::screen), cut to [`TEXT_LINES`](crate::TEXT_LINES) lines of
    /// [`TEXT_COLUMNS`](crate::TEXT_COLUMNS) characters, with `?` for each character that is not
    /// in the board's font, which has the printable ASCII characters only.
    pub fn screen(&self) -> Vec<String> {
        let text = self.platform.scoped(|| self.hosted.screen(&self.context));
        text_lines(&text)
            .map(|line| {
                line.chars()
                    .map(|c| {
                        if c == ' ' || c.is_ascii_graphic() {
                            c
                        } else {
                            '?'
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// The app, to read its state.
    pub fn app(&self) -> &A {
        self.hosted.app()
    }

    /// The sequencer's context: its step, whether it is paused, its tempo.
    pub fn context(&self) -> &Context {
        &self.context
    }

    /// The store, between two calls to the app: to read what the app keeps there, or change it.
    pub fn store(&mut self) -> &mut ObjShelf<B> {
        self.hosted.store()
    }

    /// How many times the store was written because the app asked: with [`flush`](crate::flush),
    /// or by filling objshelf's cache with changes. Changes made through [`store`](Self::store)
    /// that fill the cache count too: the store is written after the next call to the app.
    pub fn flushes(&self) -> usize {
        self.flushes
    }

    /// Whether the app has quit ([`Context::quit`]): nothing happens any more.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Ends the run, as the board halts, and returns what was sent since the last
    /// [`take_sent`](Self::take_sent). Unless the app has quit, which did it already, the notes
    /// still playing are turned off, and a Stop is sent. The store is written, and unmounted: its
    /// backend can be mounted again, as a new [`Sim`] does.
    ///
    /// Dropping a sim instead leaves the changes that the app has not flushed unwritten, as a
    /// reset does.
    pub fn finish(mut self) -> Result<Vec<Sent>, objshelf::Error<B::Error>> {
        if !self.finished {
            self.controller.finish();
            self.record(self.context.get_step());
        }
        self.hosted.into_store().unmount()?;
        Ok(self.sent)
    }

    /// The transport of the clock source, in slave mode, as the board's kernel applies it.
    fn clock_source(&mut self, message: MidiMessage) {
        // A Clock goes out with the step it plays, the rest with the step they lead to.
        let step = self.context.get_step();
        self.call(|context, hosted, controller| {
            context.process_transport(hosted, controller, message);
        });
        if message == MidiMessage::Clock {
            self.record(step);
            self.quit();
        } else {
            self.record(self.context.get_step());
        }
    }

    /// Once the app quit, turns off its notes, sends a Stop, and finishes the run, as the board's
    /// kernel does after the clock on which the app quit. Whether it did.
    fn quit(&mut self) -> bool {
        if self.context.is_running() {
            return false;
        }
        self.controller.finish();
        self.finished = true;
        self.record(self.context.get_step());
        true
    }

    /// Calls the app through `f`, with this sim's platform, then writes the store if the app asked.
    fn call(&mut self, f: impl FnOnce(&mut Context, &mut Hosted<A, B>, &mut MidiController<Wire>)) {
        let Self {
            hosted,
            context,
            controller,
            platform,
            ..
        } = self;
        platform.scoped(|| f(context, hosted, controller));
        self.serve_flush();
    }

    /// Writes the store, if the app or objshelf asked for it since the last time.
    fn serve_flush(&mut self) {
        if !FLUSH_ASKED.take() {
            return;
        }
        match objshelf::flush(self.hosted.store()) {
            Ok(Some(())) => self.flushes += 1,
            Ok(None) => unreachable!("the store has no other flush to preempt"),
            Err(e) => panic!("Store: {e:?}"),
        }
    }

    /// Records what the wire got since the last time, as sent on `step`.
    fn record(&mut self, step: u32) {
        let sent = self.wire.take().into_iter();
        self.sent.extend(sent.map(|message| Sent { step, message }));
    }
}

std::thread_local! {
    /// Whether the app or objshelf asked for a flush on this thread, since the sim calling the app
    /// last wrote the store.
    static FLUSH_ASKED: Cell<bool> = const { Cell::new(false) };
}

/// The sim's [`flush`](crate::flush), and objshelf's `on_full`: the store is written once the call
/// to the app returns.
fn ask_flush() {
    FLUSH_ASKED.set(true);
}

/// A MIDI output that keeps what it is sent, for the sim to take.
#[derive(Clone, Default)]
pub(crate) struct Wire(Rc<RefCell<Vec<MidiMessage>>>);

impl Wire {
    /// The messages sent since the last call.
    pub(crate) fn take(&self) -> Vec<MidiMessage> {
        std::mem::take(&mut self.0.borrow_mut())
    }

    fn push(&self, message: MidiMessage) -> Result<(), Infallible> {
        self.0.borrow_mut().push(message);
        Ok(())
    }
}

impl MidiOut for Wire {
    type Error = Infallible;

    fn send_start(&mut self) -> Result<(), Infallible> {
        self.push(MidiMessage::Start)
    }

    fn send_continue(&mut self) -> Result<(), Infallible> {
        self.push(MidiMessage::Continue)
    }

    fn send_stop(&mut self) -> Result<(), Infallible> {
        self.push(MidiMessage::Stop)
    }

    fn send_clock(&mut self) -> Result<(), Infallible> {
        self.push(MidiMessage::Clock)
    }

    fn send_note_on(&mut self, channel: u8, note: u8, velocity: u8) -> Result<(), Infallible> {
        let note = MidiNote::from_midi_value(note, velocity);
        self.push(MidiMessage::NoteOn { channel, note })
    }

    fn send_note_off(&mut self, channel: u8, note: u8) -> Result<(), Infallible> {
        let note = MidiNote::from_midi_value(note, 0);
        self.push(MidiMessage::NoteOff { channel, note })
    }

    fn send_cc(&mut self, channel: u8, controller: u8, value: u8) -> Result<(), Infallible> {
        self.push(MidiMessage::CC {
            channel,
            controller,
            value,
        })
    }

    fn send_pc(&mut self, channel: u8, value: u8) -> Result<(), Infallible> {
        self.push(MidiMessage::PC { channel, value })
    }

    fn send_pitch_bend(&mut self, channel: u8, value: u16) -> Result<(), Infallible> {
        self.push(MidiMessage::PitchBend { channel, value })
    }
}

/// The store's backend on a [`RamFlash`]: the board's.
pub type RamBackend = NorBackend<RamFlash>;

/// The board's NOR flash, in RAM: [`STORE_BYTES`], in sectors of 4 KiB, erased to `0xFF`, and a
/// write only clears bits, as on the chip.
///
/// A clone is the same flash. Once the store is unmounted, the flash keeps what it wrote, to mount
/// it again. Mount it once at a time, as the board does.
#[derive(Clone)]
pub struct RamFlash(Arc<Mutex<Vec<u8>>>);

impl<A: App<RamBackend>> Sim<A> {
    /// Boots the app with its store on `flash`, as the board boots. It mounts the store on all of
    /// the flash, with the board's size of cache ([`CACHE_BYTES`]), builds the app on it, and calls
    /// the app's `init`. In master mode, it also prepares step 0, so the app's first `update` runs.
    /// In slave mode, the app waits paused for a Start from the clock source.
    ///
    /// Booting again on the same `flash`, once the last sim has finished, is the board's next boot.
    /// The app finds what was written.
    pub fn boot(
        flash: &RamFlash,
        options: Options,
    ) -> Result<Self, objshelf::Error<NorError<NorFlashErrorKind>>> {
        Self::new(flash.config(), options)
    }
}

impl RamFlash {
    /// A blank flash, as a new board's.
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(vec![0xFF; STORE_BYTES])))
    }

    /// The configuration of the store on this flash, all of it, as on the board.
    ///
    /// Hidden, and to go at the next breaking release. [`Sim::boot`] takes the flash itself.
    #[doc(hidden)]
    pub fn config(&self) -> NorConfig<Self> {
        NorConfig {
            flash: self.clone(),
            range: 0..STORE_BYTES as u32,
        }
    }

    /// The store on this flash, mounted as the board mounts it, but with no flush asked for when
    /// the cache fills: to fill it before a run, or read it after. Unmount it before a [`Sim`]
    /// mounts the flash.
    pub fn mount(
        &self,
    ) -> Result<ObjShelf<RamBackend>, objshelf::Error<NorError<NorFlashErrorKind>>> {
        ObjShelf::mount(self.config(), CACHE_BYTES, || {})
    }

    fn bytes(&self) -> MutexGuard<'_, Vec<u8>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for RamFlash {
    fn default() -> Self {
        Self::new()
    }
}

impl Debug for RamFlash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RamFlash")
            .field("bytes", &self.bytes().len())
            .finish()
    }
}

impl ErrorType for RamFlash {
    type Error = NorFlashErrorKind;
}

impl ReadNorFlash for RamFlash {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), NorFlashErrorKind> {
        check_read(self, offset, bytes.len())?;
        let start = offset as usize;
        bytes.copy_from_slice(&self.bytes()[start..start + bytes.len()]);
        Ok(())
    }

    fn capacity(&self) -> usize {
        STORE_BYTES
    }
}

impl NorFlash for RamFlash {
    const WRITE_SIZE: usize = 1;
    const ERASE_SIZE: usize = 4096;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), NorFlashErrorKind> {
        check_erase(self, from, to)?;
        self.bytes()[from as usize..to as usize].fill(0xFF);
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), NorFlashErrorKind> {
        check_write(self, offset, bytes.len())?;
        let start = offset as usize;
        let mut flash = self.bytes();
        for (cell, byte) in flash[start..start + bytes.len()].iter_mut().zip(bytes) {
            *cell &= byte;
        }
        Ok(())
    }
}
