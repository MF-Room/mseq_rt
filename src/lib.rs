//! # MSeq Runtime
//!
//! Write a MIDI sequencer once, and run it on the desktop or on the
//! [MSeq board](https://github.com/MF-Room/mseq_pcb): an STM32F413 with two MIDI inputs, a MIDI
//! output, an OLED screen and a NOR flash.
//!
//! An app implements one trait, [`App`]: what plays, on the steps of
//! [mseq_core](https://crates.io/crates/mseq_core), as a `Conductor` of
//! [mseq](https://crates.io/crates/mseq) does on the desktop ("desktop mseq" below), plus what its
//! screen shows, as text. Its store, an
//! [objshelf](https://crates.io/crates/objshelf) store, belongs to the platform, which passes it to
//! each call and writes its changes in the background when the app asks, with [`flush`]. The app
//! also reads the mode, master or slave, with [`mode`], and a random seed with [`seed`].
//!
//! Both platforms run the app the same way: the same steps of mseq_core in the same order, the same
//! store size, its changes written in the background, the same screen.
//!
//! - **On the desktop,** `desktop::run` runs the app on desktop mseq, with its store in a directory
//!   and its screen printed in the terminal.
//! - **On the MSeq board,** the kernel, `board`, runs it, with its store on the NOR flash and its
//!   screen on the OLED.
//!
//! Both run it through [`host::Hosted`], the app with its store. The crate builds the platform of its
//! target: the kernel for the board's, `thumbv7em-none-eabihf` (`target_os = "none"`), where the
//! crate is `no_std` (with `alloc`), and the desktop runner for any other. It re-exports
//! [`mseq_core`] and [`objshelf`], so that the app and the platforms use the same versions of the
//! types they share.
//!
//! **In a test,** on the desktop target, `sim::Sim` runs the app as the board does, but with no MIDI
//! port and no clock: step by step, inputs given at any step, what it sends recorded with its step,
//! and its store on the board's flash, kept in RAM. A bar takes microseconds. `sim::HeapMeter`
//! measures the heap the app takes, to compare with the board's [`HEAP_SIZE`].
//!
//! The [README](https://github.com/MF-Room/mseq_rt#readme) has a schematic of what an app gets the
//! same on both platforms, and of how each provides it.
//!
//! **New to mseq_rt?** The [guide] shows how to write an app, chapter by chapter.
//!
//! **To start an app,** use [mseq_app_template](https://github.com/MF-Room/mseq_app_template): its
//! `cargo run` plays the app on the desktop, and its `cargo load` writes the app and its data to the
//! board through the board's USB-C port, with no debug probe; `cargo dump` reads back into its
//! files what the app made. The commands are this crate's, in `project`, with the feature
//! `project`: `cargo update` brings their fixes to every app.
//!
//! The board's side of the crate is documented for its target, on docs.rs's
//! [`thumbv7em-none-eabihf` page](https://docs.rs/mseq_rt/latest/thumbv7em-none-eabihf/mseq_rt/):
//! the kernel, [`board`](https://docs.rs/mseq_rt/latest/thumbv7em-none-eabihf/mseq_rt/board/), and
//! the macro that runs an app on it,
//! [`run!`](https://docs.rs/mseq_rt/latest/thumbv7em-none-eabihf/mseq_rt/macro.run.html).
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
//!
//!
//! ## An app
//!
//! An app is one crate, for both targets: its library implements [`App`], and its `main.rs` runs it
//! on either. The library is built without std for the board: `#![no_std]`, with
//! `extern crate alloc;` for `String`, `Vec` and `format!`.
//!
//! ```ignore
//! #![cfg_attr(target_os = "none", no_std, no_main)]
//!
//! #[cfg(target_os = "none")]
//! mseq_rt::run!(my_seq::MySeq);
//!
//! #[cfg(not(target_os = "none"))]
//! fn main() -> Result<(), mseq_rt::desktop::Error> {
//!     use mseq_rt::desktop::{self, Config, Ignore, MidiInParam};
//!     let input = MidiInParam { ignore: Ignore::Time, port: None, slave: false };
//!     let config = Config::new("store");
//!     desktop::run::<my_seq::MySeq>(config, None, vec![input])
//! }
//! ```
//!
//! `cargo run` runs it on the desktop. For the board, its `.cargo/config.toml` links the firmware
//! with flip-link and `-Tlink.x` (this crate provides `memory.x`), and a profile of its own builds
//! it with LTO: cargo takes neither from a dependency. mseq_app_template has both, and writes the
//! firmware to the board with [mseq_link](https://crates.io/crates/mseq_link), through its USB-C
//! port; with an STLink, probe-rs flashes it and shows its log. The repository's
//! [`demo/`](https://github.com/MF-Room/mseq_rt/tree/main/demo) is such an app, with a value kept in
//! the store.

#![cfg_attr(target_os = "none", no_std)]
#![warn(missing_docs)]

extern crate alloc;

#[cfg(target_os = "none")]
pub mod board;
#[cfg(not(target_os = "none"))]
pub mod desktop;
pub mod guide;
pub mod host;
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
    /// The sequencer follows the clock and transport of its clock source: MIDI IN 1 on the board,
    /// the input marked `slave` on the desktop. The tempo is then the source's: see
    /// [`Context::get_bpm`].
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
/// The methods that play are those of desktop mseq's `Conductor`, and are called the same way (see
/// [`mseq_core::Conductor`]), with the app's store added. `B` is the store's backend: the NOR flash
/// on the board, a directory on the desktop. Implement `App` for any `B`, so that the same app runs
/// on both.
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
/// 2. [`init`](Self::init), once, then the other methods that play, as desktop mseq calls them.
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
/// - On the board, 0 is MIDI IN 1 and 1 is MIDI IN 2. In [`Mode::Slave`], MIDI IN 1 is the clock
///   source, and its transport drives the sequencer instead of reaching the app.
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

    /// Called when the platform changes the context between two steps, such as when the clock
    /// source stops: see [`mseq_core::Conductor::context_changed`]. Does nothing by default.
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
