# mseq_rt

[![crates.io](https://img.shields.io/crates/v/mseq_rt.svg)](https://crates.io/crates/mseq_rt)
[![docs.rs](https://img.shields.io/docsrs/mseq_rt)](https://docs.rs/mseq_rt)
[![CI](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml/badge.svg)](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml)
[![License: LGPL v2.1](https://img.shields.io/badge/License-LGPL_v2.1-blue.svg)](LICENSE)

Write an [mseq](https://crates.io/crates/mseq) app once, and run it on the desktop or on the MSeq
board, the MIDI sequencer PCB of [mseq_pcb](https://github.com/MF-Room/mseq_pcb) (STM32F413CHU6).

An app implements one trait, `App`: what plays, on [mseq_core](https://crates.io/crates/mseq_core)'s
steps, as a desktop mseq `Conductor` does, plus what its screen shows, as text. Its store, an
[objshelf](https://crates.io/crates/objshelf) store, belongs to the platform, which passes it to
each call and writes its changes in the background when the app asks, with `flush`. The app also
reads the mode, master or slave, with `mode`, and a random seed with `seed`.

Both platforms run the app the same way: the same steps of mseq_core in the same order, in master
mode (its own clock) or in slave mode (an input's clock), the same store size, its changes written
in the background, the same screen. The crate builds the platform of its target: the desktop
runner, `desktop::run`, for any target with an operating system, and the board's kernel, `board`, an
RTIC app, for `thumbv7em-none-eabihf` (`target_os = "none"`), where the crate is `no_std`.

<p align="center">
  <img src="docs/architecture.svg"
       alt="mseq_rt: what an app gets the same on both platforms, and how the desktop and the MSeq board provide it" width="100%">
</p>

## The contract

```rust
pub trait App<B: Backend> {
    /// Builds the app, before `init`. It can read its store already, and the platform below.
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

`B` is the store's backend: implement `App` for any `B`, and the same app runs on both platforms.
The platforms run it with `mseq_rt::host`, which an app doesn't need: `Hosted`, the app with
its store, is the `Conductor` they drive, and `Hosted::new` sets what `flush`, `mode` and `seed`
give, from a `Platform`. An app built without it, as in a unit test, gets no flush, master mode and
seed 0.

The crate re-exports mseq_core and objshelf, so that the app and the platforms agree on their
versions.

## An app

An app is one crate, for both targets:

```text
my_seq/
  Cargo.toml           mseq_rt, and the board's profile
  .cargo/config.toml   the board's linker settings and runner, and the `cargo board` alias
  src/lib.rs           the app (no_std): implements `App`
  src/main.rs          desktop::run::<MySeq>(…) on the desktop, run!(MySeq) on the board
```

Its `main.rs`:

```rust
#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mseq_rt::run!(my_seq::MySeq);

#[cfg(not(target_os = "none"))]
fn main() -> Result<(), mseq_rt::desktop::Error> {
    use mseq_rt::desktop::{self, Config, Ignore, MidiInParam};
    let input = MidiInParam { ignore: Ignore::Time, port: None, slave: false };
    let config = Config::new("store");
    desktop::run::<my_seq::MySeq>(config, None, vec![input])
}
```

`cargo run` runs it on the desktop, and `cargo board` on the board. The dependency on mseq_rt is
the same for both: it builds the desktop runner for the host and the kernel for the board. The rest
is for the board, and in the app because cargo never takes it from a dependency:

* **Linking and running:** a `[target.thumbv7em-none-eabihf]` section of `.cargo/config.toml`, which
  applies to the board only, links with flip-link and `-Tlink.x` (mseq_rt provides `memory.x`),
  and runs with `probe-rs run --chip STM32F413CHUx`.
* **Profile:** a `board` profile, from `release` with LTO and `opt-level = 2`. The `cargo board`
  alias is `run --target thumbv7em-none-eabihf --profile board`.

[`demo/Cargo.toml`](demo/Cargo.toml) and [`demo/.cargo/config.toml`](demo/.cargo/config.toml) have
all of it.

On the board, `run!` defines the function that the kernel calls to build the app: the kernel is
compiled before the app, so it holds the app, with its store, behind `dyn`. The app must be `Send`
and `'static`, on both platforms.

## The demo

[`demo/`](demo) plays a track from its store, in a key also kept there. CC 20 moves the key up a
semitone and saves it, CC 22 moves it to another key at random (seeded with `seed`) and saves it,
CC 21 reads both from the store again, and CC 108 quits. While a flush writes the key, the store is
busy with it, for up to a few hundred ms when the flash erases a sector: a new key plays at once
and is saved once the store is free, and a reload waits, so no CC is lost. The notes received on
either input are sent on, a minor third up. Its screen shows the mode (from `mode`), the tempo, the
beat and the key:

```text
┌─────────────────────┐
│mseq demo  Master    │
│120 BPM              │
│Beat 5               │
│Key E  Playing       │
│                     │
│                     │
└─────────────────────┘
```

* On the desktop: `cd demo && cargo run -- [<out port> <in port>]`, with its store in
  `demo/target/store` and its screen in the terminal.
* On the board: `cd demo && cargo board`, or the `make` targets below.

## On the desktop

`desktop::run(config, out_port, midi_in)`, with `config` from `Config::new(store directory)`, does on
the desktop what the board does:

* **Inputs:** `handle_input` gets the inputs' ids in the order of `midi_in`. An input marked `slave`
  is the clock source, and the mode is then slave.
* **The store:** the directory `config.store`, of the board's size and RAM budget. A thread writes
  its changes when the app flushes, while the app keeps running, and once more when the run ends.
* **The screen:** with `config.show_screen`, the app's text is printed in a box of the board's size
  whenever it changes, redrawn in place in a terminal.
* **Seed:** random, from the operating system; or `config.seed`, else the `SEED` environment
  variable, in hexadecimal (`0x…`) or decimal, as on the board. The runner logs it at `info` with
  the mode, so a run can be replayed: `SEED=0x3f2f1f378efb0057 cargo run -- 1 0`.
* **Logs:** through `log`, to whatever logger the app's `main` sets up. The demo's goes to stderr,
  at `RUST_LOG`'s level, `info` by default. In a terminal the screen is redrawn over it: send
  stderr to a file to keep it (`2> demo.log`).
* **Ready:** `config.ready`, if set, is told once mseq has opened the ports and initialized the app,
  for a caller that drives the inputs itself, as the tester does.

## On the board

### Hardware

| Function | Pins | Peripheral |
|---|---|---|
| MIDI IN 1 (clock source in slave mode) | PB3 | USART1 RX |
| MIDI IN 2 | PA3 | USART2 RX |
| MIDI OUT | PA15 | USART1 TX |
| MIDI THRU | | Copies MIDI IN 1 in hardware |
| Master/slave switch (SW3) | PA1 | MST pulls it low, SLV high |
| NOR flash (W25Q16JV, 2 MiB), the store | PB13 SCK, PB14 MISO, PB15 MOSI, PB12 CS | SPI2 |
| FRAM (MB85RS256B), unused | PB10 CS, pulled up | SPI2 |
| Screen (SSD1309 OLED, 128 × 64, header J1) | PB6 SCL, PB7 SDA | I2C1, 400 kHz, pulled up on the module |
| USB-C serial (CP2102N), to flash through the bootloader | PA9 TX, PA10 RX | USART1 |

Clocks: the 25 MHz HSE crystal makes the 96 MHz system clock (and the 48 MHz of the RNG), and the
32.768 kHz LSE crystal drives the RTC, the sequencer's time base.

### Development tools
* probe-rs, with an STLink on the SWD header
* flip-link
* Rust stable with the `thumbv7em-none-eabihf` target (`rustup target add thumbv7em-none-eabihf`
  where rustup is used)
* Arm GNU Toolchain (arm-none-eabi-gdb) for `make gdb`
* stm32flash and cargo-binutils for `make program`

### Usage

```bash
make flash    # flash the demo only
make rtt      # flash the demo, then show the RTT log
make size     # sections of the demo's firmware
make lint     # rustfmt and clippy: mseq_rt for both targets, the demo for both, the tester
make test     # the desktop runner's tests
make hil      # hardware-in-the-loop tests, see below
```

Build options, read at compile time:
* `LOG_LEVEL`: `off`, `error`, `warn`, `info` (the default), `debug` or `trace`, e.g.
  `LOG_LEVEL=debug make rtt`.
* `MODE`: `master` or `slave` sets the mode, whatever SW3 says.
* `SEED`: sets the seed, in hexadecimal (`0x…`) or decimal, instead of the hardware RNG. The log
  gives each run's seed: building with it replays the run's random choices, given the same input,
  e.g. `SEED=0x3f2f1f378efb0057 make rtt`.

Debug: `make gdb_server` opens the GDB server, then `make gdb` the client.

Flash through the USB-C port, without a probe: hold BOOT, press RESET, release BOOT, then
`make program SERIAL=/dev/ttyUSB0` (`/dev/cu.usbserial-*` on macOS). After a probe-rs session,
power-cycle the board first.

### The app on the board

The kernel runs any app that implements `App` for any store backend, as the desktop does. On the
board:

* **Inputs:** `handle_input` gets input id 0 for MIDI IN 1 and 1 for MIDI IN 2. In slave mode, MIDI
  IN 1 is the clock source: its Clock, Start, Stop and Continue drive the sequencer. Transport on
  MIDI IN 2, and on both inputs in master mode, is dropped, as the desktop drops it from an input
  that is not the clock source.
* **Mode:** SW3, or `MODE` at build time.
* **Seed:** random, from the hardware RNG, as the desktop's is from the operating system; or
  `SEED` at build time.
* **Screen:** the `screen` task takes the app's screen text every 50 ms, under the lock, and draws
  it on the 128 × 64 canvas when it changes, in a 6 × 10 font: 6 lines of 21 characters.
  * **Sending:** the SSD1309 keeps the image in its RAM, so the task sends only what changed. In
    each of the 8 pages of 8 rows, it sends the columns from the first to the last that differ from
    what the OLED shows. A new beat in the demo is 6 to 22 bytes, under a millisecond at 400 kHz;
    a whole frame is 1 KiB, about 25 ms. A failed send is tried again every 50 ms.
  * **Without the module:** the module carries the I2C pull-ups, and the HAL's I2C waits on the
    bus without a timeout. So at boot the kernel checks that both lines are idle high, and runs
    without a screen if they are not. Unplugging the module while the board runs would hang the
    tasks of priority 1: the screen, the store's flush, and the shutdown.

### The store

The store is an [objshelf](https://crates.io/crates/objshelf) store, on the first 256 KiB (64
sectors) of the NOR flash.

* **At boot,** the kernel mounts it, in about 0.3 s, and keeps it with the app, which gets it in
  each call.
* **The app** reads and writes its objects whenever it likes, through the objshelf API. Objects
  are cached in RAM, within a 32 KiB budget.
* **Writing to the flash:**
  * The app calls `flush` to have the kernel write its changes. objshelf also calls it when its
    cache fills with changes.
  * The writes run in the `flush` task, at the lowest priority. objshelf takes the lock only
    briefly and writes outside of it, so the clock keeps running meanwhile.
  * The kernel also flushes once more before it halts.

### Logs

The kernel logs on RTT, which `make rtt` shows, one line per record: the seconds since boot, the
level, the source, then the message.

```text
    0.000 INFO  kernel    mseq_rt 0.1.0 running demo 0.1.0
    0.000 INFO  kernel    STM32F413 36363738303351010024003E, reset: software
    0.000 INFO  kernel    Master mode from SW3, seed 0x3f2f1f378efb0057 from the RNG
    0.307 INFO  store     Mounted in 307 ms: 6 objects, 2340 of 217620 bytes used, most worn sector at 2 of 100000 erases
    0.308 INFO  demo      Playing demo in B
    0.308 INFO  kernel    Ready, heap 2076 of 131072 bytes used
    0.998 INFO  demo      Key C, saved at the next flush
    2.536 INFO  kernel    The app quit
    2.580 INFO  kernel    Halted
```

* **Time:** from TIM5, a hardware counter, so the lines of the init, which runs with interrupts
  off, are timed too.
* **Sources:** the kernel's parts name themselves: `kernel`, `clock` (the clock source, in slave
  mode), `midi` and `store`. mseq_core's records and the app's show their crate.
* **Levels:**
  * `error`: a store write failed, or MIDI OUT dropped a message (logged by mseq_core);
  * `warn`: something went wrong and the kernel carried on: MIDI IN losses, a preempted flush;
  * `info`: the session's milestones: boot, the store, the clock source's tempo, quitting;
  * `debug`: the flash's ID, each input batch, and each flush with its duration;
  * `trace`: each MIDI message sent.
* **MIDI IN errors** (overrun, framing, noise) and messages dropped for lack of room are counted in
  the interrupts, which don't log, and reported once a second at most:
  `MIDI IN 1 losses: framing=3 dropped=1`.
* **Faults:** a panic prints its message. probe-rs catches a HardFault and prints its backtrace.

### Tasks

| Task | Priority | Kind | Description |
|---|---|---|---|
| `midi1` | 4 | USART1 | MIDI IN 1: parses the bytes into messages and queues them. MIDI OUT: hands USART1 the queued bytes |
| `midi2` | 4 | USART2 | MIDI IN 2: parses the bytes into messages and queues them |
| `master_clock` | 3 | RTC_WKUP | Master mode: ticks the sequencer |
| `slave_transport` | 3 | async | Slave mode: applies MIDI IN 1's transport, ticks on its Clock, measures its BPM |
| `handle_input` | 2 | async | Hands the app the channel messages of both inputs |
| `flush` | 1 | spare interrupt | Writes the store's changes to the NOR flash |
| `screen` | 1 | async | Draws the app's screen text when it changes, and sends the OLED the bytes that changed |
| `report_losses` | 1 | async | Logs what the MIDI inputs lost, once a second at most |
| `shutdown` | 1 | async | Once the app quit: flushes the store, lets MIDI OUT drain, and halts |

The app, its store, its context and the MIDI controller are one resource, as the desktop keeps them
behind one lock. More in [`src/board/mod.rs`](src/board/mod.rs).

### Against desktop mseq

The board runs mseq_core through the steps of the desktop's `run_master` and `run_slave`, so they
play the same, tick for tick (`make hil` checks it). The differences:

* **Master tempo:** the board ticks on the RTC wakeup timer, whose period is a whole number of
  61 µs counts. At 120 BPM it plays 120.12 BPM, steadily: the timer reloads by itself, so there
  is no drift.
* **Slave tempo:** the board measures a beat of the clock source in 61 µs RTC steps, then
  truncates it to whole milliseconds, as the desktop does.
* **MIDI OUT queue:** it holds 511 bytes, 160 ms of wire time. A message that does not fit is
  dropped whole, and logged.
* **Quitting:** the board halts once the closing messages have gone out. Under probe-rs, the run
  then ends with success.

## Tests

`cargo test` (or `make test`) tests the desktop runner, without MIDI ports: its conductor is driven
through mseq_core's run loop.

`make hil` (or `scripts/hil.sh [master|slave|store]...`) runs the demo on the board against the
demo on the desktop, through [`tester/`](tester), a host tool. Logs and captures go to
`target/hil/`.

Each scenario starts with the board's store in C, as the desktop's new store is: if a failed run or
a session by hand left another key, the tester moves it to C first. The desktop gets the seed the
board logs, so that the app's random choices are the same on both: `SEED=0x… make hil` builds the
board with a run's seed, to replay it.

* **master:** both play on their own clocks, echo the same notes, then quit.
  * Checks:
    * the track tick for tick against the desktop;
    * the echoes;
    * the tempo, within the RTC's steps;
    * Start first;
    * Stop last, with no note left playing;
    * the halt.
* **slave:** the tester clocks both with Start, Stop, Continue, a stopped clock, a restart while a
  note plays and a tempo change, sends two CC 22, then quits them. The board's store keeps the key
  CC 22 drew.
  * Checks:
    * nothing sent before the clock source's Start;
    * the same Clocks;
    * the same transport;
    * the same notes, tick for tick;
    * the downbeat on the first Clock after each Start and Continue;
    * CC 22 moving both to the same random keys, from the same seed;
    * every note lasting its length, with no note-off of a note not playing;
    * the tempo measured, and unknown once the clock stops;
    * Stop last, with no note left playing.
* **store:** over four boots, a key changed at runtime is saved by the flush task and played after
  the next boot: a semitone up, back to C, at random by CC 22, then back to C. The store is left
  in C.

Requirements:
* An STLink on the board.
* A host MIDI output wired to the board's MIDI IN 1, and a host MIDI input wired to its MIDI OUT.
  By default these are the ESI MIDIMATE eX's MIDI 1 and MIDI 2. Set `MIDI_IN1` and `MIDI_OUT` to
  part of other port names to use other ports.
* Access to the MIDI devices (on Linux, the `audio` group). The script uses `sg audio` when the
  session lacks it.

MIDI IN 2 is only built, not tested: the tests need it wired to a second host output.

## License

LGPL-2.1-only, as mseq.
