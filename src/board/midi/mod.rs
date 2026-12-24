//! MIDI on the PCB's DIN ports, at 31250 baud, 8N1:
//!
//! - MIDI IN: USART1 RX on PB3. MIDI THRU copies it in hardware.
//! - MIDI SYNC: USART2 RX on PA3.
//! - MIDI OUT: USART1 TX on PA15.
//!
//! USB MIDI, the third input, is in `board::usb`.

pub mod input;
pub mod output;

use stm32f4xx_hal::{
    prelude::*,
    serial::{Config, config::StopBits},
};

use crate::input::{MIDI_IN, MIDI_SYNC, USB_MIDI};

/// The number of inputs: those of [`crate::input`].
pub const INPUTS: usize = 3;

/// The name of the input `input_id`, for the logs: the port's on the case.
pub fn name(input_id: usize) -> &'static str {
    match input_id {
        MIDI_IN => "MIDI IN",
        MIDI_SYNC => "MIDI SYNC",
        USB_MIDI => "USB MIDI",
        _ => "an unknown input",
    }
}

pub const CLOCK: u8 = 0xF8;
pub const START: u8 = 0xFA;
pub const CONTINUE: u8 = 0xFB;
pub const STOP: u8 = 0xFC;
pub const NOTE_OFF: u8 = 0x80;
pub const NOTE_ON: u8 = 0x90;
pub const CC: u8 = 0xB0;
pub const PC: u8 = 0xC0;
pub const PITCH_BEND: u8 = 0xE0;

/// The USART settings of a MIDI port.
pub fn serial_config() -> Config {
    Config::default()
        .baudrate(31_250.bps())
        .wordlength_8()
        .parity_none()
        .stopbits(StopBits::STOP1)
}
