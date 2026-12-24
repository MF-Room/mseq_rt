//! # MSeq Runtime
//!
//! Runtime for MIDI sequencers written in Rust: write a sequencer once, and run it on your computer
//! or on the [MSeq board](https://github.com/MF-Room/mseq_pcb). Your app is built on the
//! [mseq_core](https://crates.io/crates/mseq_core) framework. It implements a single trait,
//! [`App`], which says what the app plays and what its screen shows.
//!
//! mseq_rt provides the rest, the same way on both platforms: the MIDI ports, the clock in master
//! or slave mode, a store for the app's data, and the screen.
//!
//! - **To start an app,** use [mseq_app_template](https://github.com/MF-Room/mseq_app_template).
//! - **To write it,** read the [guide].
//! - **The board's side,** the kernel and its `run!` macro, is documented for the board's target,
//!   [`thumbv7em-none-eabihf`](https://docs.rs/mseq_rt/latest/thumbv7em-none-eabihf/mseq_rt/).
//!
//! ## Example
//!
//! A note on every beat, and the beat on the screen:
//!
//! ```
//! use mseq_rt::mseq_core::{Context, Instruction, MidiNote, Note, TICKS_PER_BEAT};
//! use mseq_rt::objshelf::{ObjShelf, backend::Backend};
//! use mseq_rt::App;
//!
//! pub struct Beat;
//!
//! impl<B: Backend> App<B> for Beat {
//!     fn new(_store: &mut ObjShelf<B>) -> Self {
//!         Beat
//!     }
//!
//!     fn init(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
//!         context.start();
//!         vec![]
//!     }
//!
//!     fn update(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
//!         if !context.get_step().is_multiple_of(TICKS_PER_BEAT) {
//!             return vec![];
//!         }
//!         let midi_note = MidiNote::new(Note::C, 4, 100);
//!         vec![Instruction::PlayNote { midi_note, len: TICKS_PER_BEAT / 2, channel_id: 1 }]
//!     }
//!
//!     fn screen(&self, context: &Context) -> String {
//!         format!("Beat {}", context.get_step() / TICKS_PER_BEAT)
//!     }
//! }
//! ```

#![cfg_attr(target_os = "none", no_std)]
#![warn(missing_docs)]

extern crate alloc;

#[cfg(target_os = "none")]
pub mod board;
#[cfg(not(target_os = "none"))]
pub mod desktop;
pub mod guide;
pub mod host;
pub mod input;
#[cfg(all(not(target_os = "none"), feature = "project"))]
pub mod project;
mod seed;
#[cfg(not(target_os = "none"))]
pub mod sim;
mod text;

pub use mseq_core;
pub use objshelf;

pub use text::{TEXT_COLUMNS, TEXT_LINES, text_lines};

use alloc::{string::String, vec, vec::Vec};

use mseq_core::{Context, Instruction, MidiMessage};
use objshelf::{ObjShelf, backend::Backend};

use host::Platform;

/// Bytes of the app's store: on the board, the whole NOR flash, its 512 sectors of 4 KiB. The
/// desktop runner gives its store the same size, so that an app that fits on the desktop fits on the
/// board.
pub const STORE_BYTES: usize = 512 * 4096;

/// About how many bytes of RAM the store's cached objects take: objshelf's RAM budget, the same on
/// both platforms.
pub const CACHE_BYTES: usize = 32 * 1024;

/// Bytes of the board's heap. It holds what the app loads from the store (its objects in
/// objshelf's cache, of up to [`CACHE_BYTES`], and its own copies), the instructions of each tick
/// and the input batches, with room to spare. The heap is reserved whole, out of the STM32F413's
/// 320 KiB of SRAM, and most of the rest goes to the stack. In a test, on the desktop,
/// `sim::HeapMeter` measures how much of it the app takes.
pub const HEAP_SIZE: usize = 128 * 1024;

/// Whether the sequencer makes its own clock, or follows an external one: see [`mode`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The sequencer makes its own clock and transport.
    Master,
    /// The sequencer follows the clock and transport of its clock source: on the board, the first
    /// input that sends transport (see [`input`]), on the desktop the input marked `slave`. The
    /// tempo is then the source's: see [`Context::get_bpm`].
    Slave,
}

/// Asks the platform to write the store's changes, later, in the background. Cheap, and callable
/// from any of the app's methods, `new` included. objshelf also asks for it when the changes not
/// written yet fill its cache.
///
/// `flush`, [`mode`] and [`seed`] give what the platform set when it built the app, for the whole
/// run. A `sim::Sim` gives its own, to the app it runs only, so that tests run side by side. Before
/// a platform builds an app, as in a test that builds one itself, `flush` does nothing, the mode is
/// [`Mode::Master`] and the seed 0.
pub fn flush() {
    (Platform::current().flush)()
}

/// Whether the sequencer makes its own clock: on the board, switch SW3 (or `MSEQ_MODE` at build
/// time); on the desktop, whether an input is marked `slave`. Read once, at startup: it changes on
/// the next run only.
pub fn mode() -> Mode {
    Platform::current().mode
}

/// A random number, the same for the whole run, for the app to seed its own generator: from the
/// hardware RNG on the board, from the operating system on the desktop. The log gives it, and
/// `MSEQ_SEED` sets it to replay a run: at build time on the board, at run time on the desktop.
pub fn seed() -> u64 {
    Platform::current().seed
}

/// An app: what plays, and what its screen shows.
///
/// The methods that play are those of [`mseq_core::Conductor`], called the same way, with the app's
/// store added. `B` is the store's backend: the NOR flash on the board, a directory on the desktop.
/// Implement `App` for any `B`, so that the same app runs on both.
///
/// # The store
///
/// The platform owns the store, mounted, and passes it to each call: the app reads and writes its
/// objects whenever it likes, with objshelf's functions (`objshelf::with(store, &handle, …)`).
/// Changes stay in RAM until the platform writes them: call [`flush`] to have that done, in the
/// background. Meanwhile, an object being written reads as busy, `Ok(None)`, as
/// [`objshelf::with`] tells: on both platforms, so handle it.
///
/// # The calls
///
/// The platform keeps the app and its store behind one lock, with the [`Context`] and the MIDI
/// output, and calls, each under the lock:
///
/// 1. [`new`](Self::new), once.
/// 2. [`init`](Self::init), once, then the other methods that play, as a `Conductor`'s are called.
/// 3. [`screen`](Self::screen): on the desktop after each of the calls above, on the board every
///    50 ms, once its boot animation has played.
///
/// The platforms also need the app to be `Send` and `'static`, which it is unless it holds
/// something like an `Rc`.
///
/// # Inputs
///
/// [`handle_input`](Self::handle_input) gets the input's id:
///
/// - On the board, the ids are those of [`input`]: [`MIDI_IN`](input::MIDI_IN),
///   [`MIDI_SYNC`](input::MIDI_SYNC) and [`USB_MIDI`](input::USB_MIDI), in both modes. In
///   [`Mode::Slave`], the transport of the clock source drives the sequencer instead of reaching
///   the app, and that of the other inputs is dropped.
/// - On the desktop, the ids are the order of the inputs given to `desktop::run`.
pub trait App<B: Backend>: Sized {
    /// Builds the app, before [`init`](Self::init). It can read its store already, and what the
    /// platform gives it: [`flush`], [`mode`] and [`seed`].
    fn new(store: &mut ObjShelf<B>) -> Self;

    /// Called once, before the first step: see [`mseq_core::Conductor::init`]. The sequencer starts
    /// paused: call [`Context::start`] to play.
    fn init(&mut self, context: &mut Context, store: &mut ObjShelf<B>) -> Vec<Instruction>;

    /// Called on each step, [`TICKS_PER_BEAT`](mseq_core::TICKS_PER_BEAT) a beat: what plays on it.
    /// See [`mseq_core::Conductor::update`].
    fn update(&mut self, context: &mut Context, store: &mut ObjShelf<B>) -> Vec<Instruction>;

    /// Called on each message from an input, but the clock source's transport: see
    /// [`mseq_core::Conductor::handle_input`]. Does nothing by default.
    fn handle_input(
        &mut self,
        _input_id: usize,
        _input: MidiMessage,
        _context: &Context,
        _store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        vec![]
    }

    /// Called only in slave mode, after `init` and each time the clock source starts, stops or
    /// continues, or its clock stops. See [`mseq_core::Conductor::context_changed`]. Does nothing
    /// by default.
    fn context_changed(&mut self, _context: &Context, _store: &mut ObjShelf<B>) {}

    /// What the screen shows now, as text: one line of the screen per line of text, at most
    /// [`TEXT_LINES`] lines of [`TEXT_COLUMNS`] characters, the rest cut off (see [`text_lines`]).
    /// The board draws it in a 6 × 10 font that has the ASCII characters only: others show as `?`.
    /// The desktop prints it in the terminal.
    ///
    /// Called under the lock, which the clock waits on: only format the few values the screen
    /// shows. The platform shows it again only when it changes. Blank by default.
    fn screen(&self, _context: &Context) -> String {
        String::new()
    }
}
