# MSeq Runtime

[![crates.io](https://img.shields.io/crates/v/mseq_rt.svg)](https://crates.io/crates/mseq_rt)
[![docs.rs](https://img.shields.io/docsrs/mseq_rt)](https://docs.rs/mseq_rt)
[![CI](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml/badge.svg)](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml)
[![License: LGPL v2.1](https://img.shields.io/badge/License-LGPL_v2.1-blue.svg)](LICENSE)

Runtime for MIDI sequencers written in Rust: write a sequencer once, and run it on your computer or
on the [MSeq board](https://github.com/MF-Room/mseq_pcb). Your app is built on the
[mseq_core](https://crates.io/crates/mseq_core) framework. It implements a single trait, `App`,
which says what the app plays and what its screen shows.

mseq_rt provides the rest, the same way on both platforms: the MIDI ports, the clock in master or
slave mode, a store for the app's data, and the screen.

<p align="center">
  <img src="docs/architecture.svg"
       alt="mseq_rt: what an app gets the same on both platforms, and how the desktop and the MSeq board provide it" width="100%">
</p>

## Getting started

Start from [mseq_app_template](https://github.com/MF-Room/mseq_app_template): on GitHub, **Use this
template**. It is an app ready to change, with the data it keeps in its store:

- `cargo run` plays it on the desktop, its screen in the terminal;
- `cargo load` writes it and its data to the board, through the board's USB-C port, with no debug
  probe ([mseq_link](https://github.com/MF-Room/mseq_link) does it);
- `cargo dump` reads back into its data's files what the app made on the board.

The commands are mseq_rt's, in `project`, with the feature `project`: `cargo update` brings their
fixes to every app made from the template. Its README lists what to install.

Then **[the guide](https://mfroom.org/mseq/guide.html)** shows how to write the app, chapter by
chapter: time and notes, tracks, inputs, the store, the screen, testing and the board. Its source
is [`guide/`](guide), and docs.rs shows it too, as the module `guide`.

## The contract

```rust
pub trait App<B: Backend> {
    /// Builds the app, before `init`. It can read its store already.
    fn new(store: &mut ObjShelf<B>) -> Self;

    // What plays: mseq_core's `Conductor` methods, with the store.
    fn init(&mut self, context: &mut Context, store: &mut ObjShelf<B>) -> Vec<Instruction>;
    fn update(&mut self, context: &mut Context, store: &mut ObjShelf<B>) -> Vec<Instruction>;
    fn handle_input(&mut self, input_id: usize, input: MidiMessage, context: &Context,
                    store: &mut ObjShelf<B>) -> Vec<Instruction> { vec![] }
    fn context_changed(&mut self, context: &Context, store: &mut ObjShelf<B>) {}

    /// What the screen shows: 6 lines of 21 characters, the rest cut off.
    fn screen(&self, context: &Context) -> String { String::new() }
}

// What the platform gives the app, for the whole run:
pub fn flush();          // has the store's changes written, in the background
pub fn mode() -> Mode;   // Master or Slave
pub fn seed() -> u64;    // random, to seed the app's own generator
```

* **The backend:** `B` is the store's: the NOR flash on the board, a directory on the desktop.
  Implement `App` for any `B`, and the same app runs on both. The app must be `Send` and `'static`.
* **The store:** the app reads and writes its objects whenever it likes, with objshelf's functions.
  While a flush writes an object, it reads as busy, `Ok(None)`, on both platforms: handle it.
* **The screen:** called while the clock waits for it, so only format a few values. The board draws
  ASCII only, in a 6 × 10 font.
* **Tests:** the sim runs the app with no board and no MIDI port (see
  [Testing an app](#testing-an-app)). An app built without a platform, as in a unit test, gets no
  flush, master mode and seed 0.

The crate re-exports mseq_core and objshelf, so that the app and the platforms agree on their
versions.

## The platforms

| | Desktop | MSeq board |
|---|---|---|
| Inputs (`input_id`) | the order of `desktop::run`'s inputs | 0: MIDI IN, 1: MIDI SYNC, 2: USB MIDI, as `input` names them |
| Mode | slave if an input is marked `slave`, which is then the clock source | `MSEQ_MODE=master` or `slave` at build time, else switch SW3; the clock source is the first input to send transport, until 500 ms after its last Clock |
| Store | the directory of `Config::new`, 2 MiB | the whole NOR flash, 2 MiB, mounted in 0.4 s (up to 2.4 s once worn evenly) |
| Screen | printed in the terminal, with `config.show_screen` | the OLED, after a boot animation with the app's name and version; checked every 50 ms |
| Seed | `config.seed`, else `MSEQ_SEED` at run time, else the OS | `MSEQ_SEED` at build time, else the RNG |
| Logs | through `log`, to the logger `main` sets up | RTT, at `MSEQ_LOG_LEVEL` (built in, `info` by default) |

Both keep up to 32 KiB of the store's objects in RAM, and log the seed and the mode: building or
running with a run's `MSEQ_SEED` replays its random choices, given the same input. The board's log
needs an STLink: without one, debug the app on the desktop, which runs it the same way. A panic
turns the notes off, and shows its file, line and message on the board's screen.

The board plays as the desktop does, tick for tick, with these differences:

* **Master tempo:** the board ticks on the RTC, in 61 µs steps: 120 BPM plays as 120.12 BPM,
  without drift.
* **MIDI OUT:** its queue holds 511 bytes, 160 ms of wire time. A message that doesn't fit is
  dropped whole, and logged.
* **Quitting:** the board flushes the store, sends the closing messages, and halts, as after a
  panic: press RESET to start the app again. Under probe-rs, the run then ends with success. On the
  desktop, quit through the `Context` too: Ctrl-C stops the process without writing the store's
  last changes.
* **No screen:** without the OLED module, the board runs without a screen. Don't unplug it while
  the board runs: the I2C bus would hang the store's flush.

## Testing an app

`sim::Sim` runs an app as the board does, on the test's thread, with no MIDI port and no clock:
each `tick` is a clock, each `input` a message on one of the board's inputs, and what the app sends
comes back with the step it went out on. Its store is the board's: the NOR backend on a `RamFlash`,
2 MiB of RAM, which keeps what the app wrote for the next sim, as the board's flash keeps it across
a reset. A bar takes microseconds.

```rust
use mseq_rt::sim::{Options, RamFlash, Sim};

let flash = RamFlash::new();
let mut sim = Sim::<MyApp>::boot(&flash, Options::default())?;
sim.ticks(96);                          // a bar, in master mode
sim.input(0, cc);                       // a message on MIDI IN, after step 95
let sent = sim.take_sent();             // every message, with the step it went out on
assert_eq!(sim.screen()[0], "My app");  // the lines the OLED shows, ASCII only
sim.finish()?;                          // the closing messages, and the store written
```

* **Steps:** as on the board, the next step is prepared before an input comes in, in master mode:
  what the input changes in `update` plays from the step after.
* **Slave mode** (`Options { mode: Mode::Slave, .. }`): the first input to send Start, Stop or
  Continue drives the sequencer, and each `tick` is a Clock from it. The tempo stays unknown.
* **The store** is written at once when the app calls `flush`, so an object never reads as busy.
  `RamFlash::mount` fills the store before a run, or reads it after.
* **Side by side:** each sim gives its app its own mode and seed, so tests run in parallel.

[`demo/tests/sim.rs`](demo/tests/sim.rs) tests the demo this way.

## The demo

[`demo/`](demo) plays a track from its store, in a key also kept there. CC 20 moves the key up a
semitone, CC 22 to a random key, both saved; CC 21 reads both from the store again, and CC 108
quits. The notes it receives are sent on, a minor third up. Its screen shows the mode, the tempo,
the beat and the key.

* On the desktop: `cd demo && cargo run -- [<out port> <in port>]`.
* In the sim: `cd demo && cargo test`.
* On the board: `make program`, through the USB-C port (see below), or `cd demo && cargo board`
  with an STLink.

## Development

```bash
make lint     # rustfmt and clippy: mseq_rt and the demo on both targets, the tester
make test     # the desktop runner's and the sim's tests, then the demo's, in the sim
make rtt      # flash the demo, then show its log
make program  # write the demo through the USB-C port alone, with mseq_link
make hil      # hardware-in-the-loop tests
```

`make hil` plays the demo on the board against the demo on the desktop, through
[`tester/`](tester), and checks that both play the same, tick for tick: in master mode, in slave
mode, and with the store across reboots. It needs an STLink on the board, and a host MIDI output
and input wired to the board's MIDI SYNC and MIDI OUT (`MIDI_SYNC` and `MIDI_OUT` name them; by
default an ESI MIDIMATE eX's MIDI 1 and 2).

`make program` needs no probe: [mseq_link](https://github.com/MF-Room/mseq_link), checked out
next to mseq_rt (`MSEQ_LINK` names it otherwise), writes the demo through the board's USB-C port,
as an end user would. It asks for the board's bootloader: hold BOOT, press and release RESET,
release BOOT. The [`Makefile`](Makefile) also debugs with gdb. The kernel's docs, in
[`src/board/mod.rs`](src/board/mod.rs), have the board's pins, its tasks and how MIDI flows through
them.

## License

Licensed under the GNU Lesser General Public License, version 2.1 only (`LGPL-2.1-only`). See
[LICENSE](LICENSE).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
mseq_rt by you shall be licensed as LGPL-2.1-only, without any additional terms or conditions.
