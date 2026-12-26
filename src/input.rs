//! The board's MIDI inputs, by the number [`App::handle_input`](crate::App::handle_input) gets
//! them with. The number is the port's, the same in master and slave mode.
//!
//! In slave mode, the clock can come from any of them: the board follows the first that sends a
//! Clock, Start, Stop or Continue, until 500 ms after its last Clock. The transport of the others
//! is dropped meanwhile.
//!
//! On the desktop, `cargo run` gives the same numbers: its in port is [`MIDI_IN`], and in slave
//! mode its sync port, which the clock comes from, is [`MIDI_SYNC`].

/// MIDI IN, the DIN port for a keyboard or a controller.
pub const MIDI_IN: usize = 0;

/// MIDI SYNC, the DIN port for a master's clock in slave mode, such as a drum machine's. MIDI THRU
/// copies it, so the clock goes on to the next device.
pub const MIDI_SYNC: usize = 1;

/// USB MIDI, the USB-C port for a USB MIDI keyboard or controller, which the board powers.
pub const USB_MIDI: usize = 2;
