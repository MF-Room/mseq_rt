//! MIDI on the PCB's DIN ports, at 31250 baud, 8N1:
//!
//! - MIDI IN 1: USART1 RX on PB3. MIDI THRU copies it in hardware.
//! - MIDI IN 2: USART2 RX on PA3.
//! - MIDI OUT: USART1 TX on PA15.

pub mod input;
pub mod output;

use stm32f4xx_hal::{
    prelude::*,
    serial::{Config, config::StopBits},
};

/// Input id of MIDI IN 1 in `Conductor::handle_input`. In slave mode, it is the clock source.
pub const MIDI_IN_1: usize = 0;
/// Input id of MIDI IN 2 in `Conductor::handle_input`.
pub const MIDI_IN_2: usize = 1;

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
