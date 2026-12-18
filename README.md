# MSeq Runtime

[![crates.io](https://img.shields.io/crates/v/mseq_rt.svg)](https://crates.io/crates/mseq_rt)
[![docs.rs](https://img.shields.io/docsrs/mseq_rt)](https://docs.rs/mseq_rt)
[![CI](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml/badge.svg)](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml)
[![License: LGPL v2.1](https://img.shields.io/badge/License-LGPL_v2.1-blue.svg)](LICENSE)

Write a MIDI sequencer once, and run it on the desktop or on the MSeq board: the MIDI sequencer PCB
of [mseq_pcb](https://github.com/MF-Room/mseq_pcb), an STM32F413 with two MIDI inputs, a MIDI
output, an OLED screen and a NOR flash.

An app implements one trait, `App`: what it plays and what its screen shows. It is built on the
[mseq_core](https://crates.io/crates/mseq_core) framework. Its
[objshelf](https://crates.io/crates/objshelf) store belongs to the platform, which passes it to each
call and writes its changes in the background when the app calls `flush`. Both platforms run the app
the same way: the same steps in the same order, in master or slave mode, the same store, the same
screen.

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

## Setting up an app by hand

```toml
[dependencies]
mseq_rt = "0.2"

# The desktop's log.
[target.'cfg(not(target_os = "none"))'.dependencies]
env_logger = "0.11"
```

The crate builds the platform of its target: the desktop runner for any target with an operating
system, and the board's kernel for `thumbv7em-none-eabihf`, where it is `no_std`. An app is one
crate for both:

```text
my_seq/
  Cargo.toml           mseq_rt, and the board's profile
  .cargo/config.toml   the board's linker, runner and `cargo board` alias
  src/lib.rs           the app: implements `App`
  src/main.rs          runs it, on either target
```

`src/lib.rs`, a note on every beat and the beat on the screen. It builds without std, for the
board:

```rust
#![no_std]

extern crate alloc;

use alloc::{format, string::String, vec, vec::Vec};

use mseq_rt::mseq_core::{Context, Instruction, MidiNote, Note, TICKS_PER_BEAT};
use mseq_rt::objshelf::{ObjShelf, backend::Backend};
use mseq_rt::App;

pub struct Beat;

impl<B: Backend> App<B> for Beat {
    fn new(_store: &mut ObjShelf<B>) -> Self {
        Beat
    }

    fn init(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
        if !context.get_step().is_multiple_of(TICKS_PER_BEAT) {
            return vec![];
        }
        let midi_note = MidiNote::new(Note::C, 4, 100);
        vec![Instruction::PlayNote { midi_note, len: TICKS_PER_BEAT / 2, channel_id: 1 }]
    }

    fn screen(&self, context: &Context) -> String {
        format!("Beat {}", context.get_step() / TICKS_PER_BEAT)
    }
}
```

`src/main.rs`:

```rust
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mseq_rt::run!(my_seq::Beat);

#[cfg(not(target_os = "none"))]
fn main() -> Result<(), mseq_rt::desktop::Error> {
    use mseq_rt::desktop::{self, Config, Ignore, MidiInParam};
    // The log, with the seed and the mode: env_logger, a dependency for the desktop only.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    // None: mseq lists the MIDI ports and asks.
    let input = MidiInParam { ignore: Ignore::Time, port: None, slave: false };
    desktop::run::<my_seq::Beat>(Config::new("store"), None, vec![input])
}
```

The board also needs what cargo never takes from a dependency: its linker settings and runner in
`.cargo/config.toml`, and a profile with LTO in `Cargo.toml`.

```toml
# .cargo/config.toml: the board's target only
[target.thumbv7em-none-eabihf]
rustflags = ["-C", "linker=flip-link", "-C", "link-arg=-Tlink.x"]
runner = "probe-rs run --chip STM32F413CHUx"

[alias]
board = "run --target thumbv7em-none-eabihf --profile board"
```

```toml
# Cargo.toml
[profile.board]
inherits = "release"
codegen-units = 1
incremental = false
lto = true
opt-level = 2
```

`cargo run` runs the app on the desktop. For the board, this builds the firmware, an ELF in
`target/thumbv7em-none-eabihf/board/`:

```bash
cargo build --profile board --target thumbv7em-none-eabihf
```

Write it through the board's USB-C port with [mseq_link](https://github.com/MF-Room/mseq_link), as the
template's `cargo load` does; or, with an STLink on the board, `cargo board` flashes it and shows
its log. [`demo/`](demo) is such an app.

**What to install:**

- the board's target, `rustup target add thumbv7em-none-eabihf`, and its linker, flip-link:
  `cargo install flip-link`;
- on Linux, for MIDI: the ALSA development files and pkg-config (`libasound2-dev` and
  `pkg-config` on Debian);
- with an STLink only: [probe-rs](https://probe.rs).

## The contract

On the desktop, mseq_rt runs the app with [mseq](https://crates.io/crates/mseq) ("desktop mseq"
below).

```rust
pub trait App<B: Backend> {
    /// Builds the app, before `init`. It can read its store already.
    fn new(store: &mut ObjShelf<B>) -> Self;

    // What plays: desktop mseq's `Conductor` methods, with the store.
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
| Inputs (`input_id`) | the order of `desktop::run`'s inputs | 0: MIDI IN 1, 1: MIDI IN 2 |
| Mode | slave if an input is marked `slave`, which is then the clock source | `MSEQ_MODE=master` or `slave` at build time, else switch SW3; MIDI IN 1 is the clock source |
| Store | the directory of `Config::new`, 2 MiB | the whole NOR flash, 2 MiB, mounted in 0.4 s (up to 2.4 s once worn evenly) |
| Screen | printed in the terminal, with `config.show_screen` | the OLED, after a boot animation with the app's name and version; checked every 50 ms |
| Seed | `config.seed`, else `MSEQ_SEED` at run time, else the OS | `MSEQ_SEED` at build time, else the RNG |
| Logs | through `log`, to the logger `main` sets up | RTT, at `MSEQ_LOG_LEVEL` (built in, `info` by default) |

Both keep up to 32 KiB of the store's objects in RAM, and log the seed and the mode: building or
running with a run's `MSEQ_SEED` replays its random choices, given the same input. The board's log
needs an STLink: without one, debug the app on the desktop, which runs it the same way. A panic
turns the notes off, and shows its file, line and message on the board's screen.

The board plays as desktop mseq does, tick for tick, with these differences:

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
each `tick` is a clock, each `input` a message on MIDI IN 1 or 2, and what the app sends comes back
with the step it went out on. Its store is the board's: the NOR backend on a `RamFlash`, 2 MiB of
RAM, which keeps what the app wrote for the next sim, as the board's flash keeps it across a reset.
A bar takes microseconds.

```rust
use mseq_rt::sim::{Options, RamBackend, RamFlash, Sim};

let flash = RamFlash::new();
let mut sim = Sim::<MyApp, RamBackend>::new(flash.config(), Options::default())?;
sim.ticks(96);                          // a bar, in master mode
sim.input(0, cc);                       // a message on MIDI IN 1, after step 95
let sent = sim.take_sent();             // every message, with the step it went out on
assert_eq!(sim.screen()[0], "My app");  // the lines the OLED shows, ASCII only
sim.finish()?;                          // the closing messages, and the store written
```

* **Steps:** as on the board, the next step is prepared before an input comes in, in master mode:
  what the input changes in `update` plays from the step after.
* **Slave mode** (`Options { mode: Mode::Slave, .. }`): MIDI IN 1's Start, Stop and Continue drive
  the sequencer, and each `tick` is a Clock from it. The tempo stays unknown.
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

`make hil` plays the demo on the board against the demo on desktop mseq, through
[`tester/`](tester), and checks that both play the same, tick for tick: in master mode, in slave
mode, and with the store across reboots. It needs an STLink on the board, and a host MIDI output
and input wired to the board's MIDI IN 1 and MIDI OUT (`MIDI_IN1` and `MIDI_OUT` name them; by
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
