# MSeq Embedded

## TODO
* For programming make it work on the different platforms

## Targeted Microcontroller
* STM32F413CHU6

## Development Tools
* probe-rs
* Arm GNU Toolchain (arm-none-eabi) (gdb)
* rustup target add thumbv7em-none-eabihf
* cargo install flip-link

## Tracks

The kernel knows no track type: it runs the conductor of the `user` crate, which can play any
[mseq_core](https://crates.io/crates/mseq_core) `Track`, including its own. Tracks are meant to be
imported through an [objshelf](https://crates.io/crates/objshelf) store in the NOR flash, which the
kernel doesn't mount yet. Until then, the example in `user/` plays a track defined in its code.

## Usage

MIDI UART:
* RX: B3
* TX: A15

Switch Slave/Master:
* A1 (high: master)

Display:
* SCL: B6
* SDA: B7

Bootloader UART:
* RX: A10
* TX: A9

### Flash only

```bash
make flash
```

### Flash and use RTT

```bash
make rtt
```

### Debug

Open GDB server:
```bash
make gdb_server
```
Open GDB client:
```bash
make gdb
```
