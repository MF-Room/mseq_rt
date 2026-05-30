# MSeq Embedded

## TODO
* In slave mode we should still print something eventhough we don't receive a clock signal.
* For programming make it work on the different platforms

## Targeted Microcontroller
* STM32F413CHU6

## Development Tools
* probe-rs
* Arm GNU Toolchain (arm-none-eabi) (gdb)
* rustup target add thumbv7em-none-eabihf
* cargo install flip-link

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
