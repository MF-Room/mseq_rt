# MSeq Embedded

Firmware of the MSeq PCB (STM32F413CHU6). It runs a MIDI sequencer built on
[mseq_core](https://crates.io/crates/mseq_core), the app of the `user` crate, as desktop
[mseq](https://crates.io/crates/mseq) runs one: the same steps in the same order, in master mode
(its own clock) or in slave mode (MIDI IN 1's clock).

## TODO
* Screen: an SSD1309 driver. The `screen` task already redraws the canvas when the app's view
  changes; only sending it to the screen is missing.
* Port [julien_seq](https://github.com/MF-Room/julien_seq) onto the board.

## Hardware

| Function | Pins | Peripheral |
|---|---|---|
| MIDI IN 1 (clock source in slave mode) | PB3 | USART1 RX |
| MIDI IN 2 | PA3 | USART2 RX |
| MIDI OUT | PA15 | USART1 TX |
| MIDI THRU | | Copies MIDI IN 1 in hardware |
| Master/slave switch (SW3) | PA1 | MST pulls it low, SLV high |
| NOR flash (W25Q16JV, 2 MiB), the store | PB13 SCK, PB14 MISO, PB15 MOSI, PB12 CS | SPI2 |
| FRAM (MB85RS256B), unused | PB10 CS, pulled up | SPI2 |
| Screen (SSD1309 OLED, 128 × 64, header J1) | PB6 SCL, PB7 SDA | I2C1, no driver yet |
| USB-C serial (CP2102N), to flash through the bootloader | PA9 TX, PA10 RX | USART1 |

Clocks: the 25 MHz HSE crystal makes the 96 MHz system clock (and the 48 MHz of the RNG), and the
32.768 kHz LSE crystal drives the RTC, the sequencer's time base.

## Development Tools
* probe-rs, with an STLink on the SWD header
* flip-link
* Rust stable with the `thumbv7em-none-eabihf` target (`rustup target add thumbv7em-none-eabihf`
  where rustup is used)
* Arm GNU Toolchain (arm-none-eabi-gdb) for `make gdb`
* stm32flash and cargo-binutils for `make program`

## Usage

```bash
make flash    # flash only
make rtt      # flash, then show the RTT log
make size     # sections of the firmware
make lint     # rustfmt and clippy, on the firmware and the tester
make hil      # hardware-in-the-loop tests, see below
```

Build options, read at compile time:
* `LOG_LEVEL`: `error`, `warn` (the default), `info`, `debug` or `trace`, e.g.
  `LOG_LEVEL=info make rtt`.
* `MODE`: `master` or `slave` sets the mode, whatever SW3 says.

Debug: `make gdb_server` opens the GDB server, then `make gdb` the client.

Flash through the USB-C port, without a probe: hold BOOT, press RESET, release BOOT, then
`make program SERIAL=/dev/ttyUSB0` (`/dev/cu.usbserial-*` on macOS). After a probe-rs session,
power-cycle the board first.

## The app

The kernel knows no track type: it runs `user::App`, which can play any mseq_core `Track`,
including its own. The kernel calls these, which another app (julien_seq) provides the same way:

```rust
impl<B: objshelf::backend::Backend> App<B> {
    /// Takes the mounted store, and loads from it whenever it likes (here or at runtime).
    /// `flush` has the kernel write the store's changes; it is also objshelf's `on_full`.
    pub fn new(shelf: ObjShelf<B>, flush: fn(), is_master: bool, seed: u64) -> Self;
    /// The store, for the kernel's flush.
    pub fn shelf(&mut self) -> &mut ObjShelf<B>;
    /// What the screen shows: a cheap snapshot, taken under the sequencer's lock.
    pub fn view(&self, context: &Context) -> View;
}
impl<B: Backend> Conductor for App<B> { /* init, update, handle_input, context_changed */ }
impl View {
    /// Draws on the 128 × 64 canvas, outside any lock.
    pub fn draw(&self, canvas: &mut impl DrawTarget<Color = BinaryColor, Error = Infallible>);
}
```

* `App` is generic over the store's backend: the kernel runs it on the NOR flash, and desktop mseq
  can run it on objshelf's file system backend (the tester does).
* `Conductor::handle_input` gets input id 0 for MIDI IN 1 and 1 for MIDI IN 2. In slave mode, MIDI
  IN 1 is the clock source: its Clock, Start, Stop and Continue drive the sequencer. Transport on
  MIDI IN 2, and on both inputs in master mode, is dropped, as the desktop drops it from an input
  that is not the clock source.
* `seed` is random, from the hardware RNG, as the desktop's `rand::rng()` is.

The demo in `user/` plays a track from the store, in a key also kept there. CC 20 moves the key up
a semitone and saves it, CC 21 reads both from the store again, and CC 108 quits. The notes
received on either input are sent on, a minor third up.

## The store

The store is an [objshelf](https://crates.io/crates/objshelf) store, on the first 256 KiB (64
sectors) of the NOR flash.

* **At boot,** the kernel mounts it, in about 0.25 s, and hands it to the app.
* **The app** reads and writes its objects whenever it likes, through the objshelf API. Objects
  are cached in RAM, within a 32 KiB budget.
* **Writing to the flash:**
  * The app calls `flush` to have the kernel write its changes. objshelf also calls it when its
    cache fills with changes.
  * The writes run in the `flush` task, at the lowest priority. objshelf takes the lock only
    briefly and writes outside of it, so the clock keeps running meanwhile.
  * The kernel also flushes once more before it halts.

## Tasks

| Task | Priority | Kind | Description |
|---|---|---|---|
| `midi1` | 4 | USART1 | MIDI IN 1: parses the bytes into messages and queues them. MIDI OUT: hands USART1 the queued bytes |
| `midi2` | 4 | USART2 | MIDI IN 2: parses the bytes into messages and queues them |
| `master_clock` | 3 | RTC_WKUP | Master mode: ticks the sequencer |
| `slave_transport` | 3 | async | Slave mode: applies MIDI IN 1's transport, ticks on its Clock, measures its BPM |
| `handle_input` | 2 | async | Hands the app the channel messages of both inputs |
| `flush` | 1 | spare interrupt | Writes the store's changes to the NOR flash |
| `screen` | 1 | async | Redraws the screen's canvas when the app's view changes |
| `shutdown` | 1 | async | Once the app quit: flushes the store, lets MIDI OUT drain, and halts |

The app, its context and the MIDI controller are one resource, as the desktop keeps them behind
one lock. More in [`kernel/src/main.rs`](kernel/src/main.rs).

## Against desktop mseq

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

`make hil` (or `scripts/hil.sh [master|slave|store]...`) runs the board against desktop mseq
running the same app, through [`tester/`](tester), a host tool. Logs and captures go to
`target/hil/`.

* **master:** both play on their own clocks, echo the same notes, then quit.
  * Checks:
    * the track tick for tick against the desktop;
    * the echoes;
    * the tempo, within the RTC's steps;
    * Start first;
    * Stop last, with no note left playing;
    * the halt.
* **slave:** the tester clocks both with Start, Stop, Continue, a stopped clock, a restart while a
  note plays and a tempo change, then quits them.
  * Checks:
    * nothing sent before the clock source's Start;
    * the same Clocks;
    * the same transport;
    * the same notes, tick for tick;
    * the downbeat on the first Clock after each Start and Continue;
    * every note lasting its length, with no note-off of a note not playing;
    * the tempo measured, and unknown once the clock stops;
    * Stop last, with no note left playing.
* **store:** over three boots, a key changed at runtime is saved by the flush task and played after
  the next boot. The store is left as found.

Requirements:
* An STLink on the board.
* A host MIDI output wired to the board's MIDI IN 1, and a host MIDI input wired to its MIDI OUT.
  By default these are the ESI MIDIMATE eX's MIDI 1 and MIDI 2. Set `MIDI_IN1` and `MIDI_OUT` to
  part of other port names to use other ports.
* Access to the MIDI devices (on Linux, the `audio` group). The script uses `sg audio` when the
  session lacks it.

MIDI IN 2 is only built, not tested: the tests need it wired to a second host output.
