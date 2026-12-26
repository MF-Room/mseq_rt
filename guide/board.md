# The board

| Part | What it does for the app |
|---|---|
| MIDI IN | Input 0, for a keyboard or a controller |
| MIDI SYNC | Input 1, for a master's clock in slave mode |
| USB MIDI | Input 2, for a USB MIDI keyboard or controller, which the board powers. Its LED flashes for each message. From the v1.1 board |
| MIDI OUT | Everything the app plays |
| MIDI THRU | A copy of MIDI SYNC, made in hardware |
| Screen | An OLED of 6 lines of 21 characters, ASCII only |
| Switch SW3 | Master (MST) or slave (SLV), read at boot |
| PC / PWR | The USB-C port that powers the board. `cargo load` writes the app and the store through it |
| BOOT and RESET | RESET restarts the app; both start the bootloader, for `cargo load` |

## Its limits

| What | Limit |
|---|---|
| The firmware | 1536 KiB of flash |
| The heap | 128 KiB, out of 320 KiB of RAM |
| The store | 2 MiB; objects of up to 32 KiB, names of up to 64 bytes |
| MIDI OUT | 511 bytes queued, about 160 ms of messages: a message that doesn't fit is dropped, and logged |
| USB MIDI | One class-compliant device, plugged in directly, not through a hub |

The template's `make check` checks the first three on your computer.

## Differences from your computer

The board runs the app as your computer does, step for step, with these differences:

- **The tempo** ticks in steps of 61 µs: 120 BPM plays as 120.12 BPM, without drift.
- **`context.quit()`** writes the store, sends the last messages, and stops the board: press RESET
  to start the app again.
- **The log** needs an STLink debug probe.
- **A panic** turns the notes off, stops the board and shows its file, line and message on the
  screen: press RESET to start the app again.

## Writing to it

`cargo load`, in the template, writes the app and the store through the USB-C port PC / PWR. If
the board doesn't answer, it asks for the bootloader: hold BOOT, press and release RESET, then
release BOOT. The app takes about 4 s to write.

**API:** [`HEAP_SIZE`], [`STORE_BYTES`], [`Mode`], and mseq_rt's README, which compares the two
platforms in detail.

[`HEAP_SIZE`]: https://docs.rs/mseq_rt/latest/mseq_rt/constant.HEAP_SIZE.html
[`STORE_BYTES`]: https://docs.rs/mseq_rt/latest/mseq_rt/constant.STORE_BYTES.html
[`Mode`]: https://docs.rs/mseq_rt/latest/mseq_rt/enum.Mode.html
