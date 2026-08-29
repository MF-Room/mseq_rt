use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m::peripheral::NVIC;
use log::debug;
use mseq_core::MidiNote;
use rtic_sync::channel::Sender;
use stm32f4xx_hal::pac;
use thiserror::Error;

/// `false` while bytes are queued for, or being shifted out by, USART1.
///
/// Cleared by `send_bytes` once bytes are queued and set by `midi_int` when it finds the
/// queue empty, so `idle` can tell when the final `MidiController::finish` messages have
/// reached the wire before halting.
pub static TX_IDLE: AtomicBool = AtomicBool::new(true);

#[derive(Error, Debug)]
pub enum MidiError {
    #[error("TX queue full")]
    Full,
}

pub struct MidiOut {
    sender: Sender<'static, u8, 64>,
}

impl MidiOut {
    pub fn new(sender: Sender<'static, u8, 64>) -> Self {
        Self { sender }
    }

    /// Queues `bytes` and pends USART1 so the priority-4 handler starts shifting them out.
    ///
    /// Only the handler may touch `CR1`, so this cannot enable the TXE interrupt itself:
    /// `listen`/`unlisten` are a read-modify-write, and this runs at priority 2 and 3.
    ///
    /// `TX_IDLE` is cleared after the queue is filled, not before. Clearing it first would
    /// let a preempting handler run on the still-empty queue, set the flag back to `true`,
    /// and leave `idle` free to halt with bytes queued. This way the flag can only ever be
    /// wrong in the safe direction, and the next handler run corrects it.
    fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        for &b in bytes {
            self.sender.try_send(b).map_err(|_| MidiError::Full)?;
        }
        TX_IDLE.store(false, Ordering::Release);
        NVIC::pend(pac::Interrupt::USART1);
        Ok(())
    }
}

pub const CLOCK: u8 = 0xf8;
pub const START: u8 = 0xfa;
pub const CONTINUE: u8 = 0xfb;
pub const STOP: u8 = 0xfc;
pub const NOTE_ON: u8 = 0x90;
pub const NOTE_OFF: u8 = 0x80;
pub const CC: u8 = 0xB0;
pub const PC: u8 = 0xC0;
pub const PITCH_BEND: u8 = 0xE0;

/// MIDI data bytes carry 7 bits; the top bit marks a status byte. Masking keeps an
/// out-of-range value from being read as the start of a new message by the receiver.
const DATA_MASK: u8 = 0x7F;

impl mseq_core::MidiOut for MidiOut {
    type Error = MidiError;
    fn send_start(&mut self) -> Result<(), MidiError> {
        debug!("Send Start");
        self.send_bytes(&[START])
    }
    fn send_continue(&mut self) -> Result<(), MidiError> {
        debug!("Send Continue");
        self.send_bytes(&[CONTINUE])
    }
    fn send_stop(&mut self) -> Result<(), MidiError> {
        debug!("Send Stop");
        self.send_bytes(&[STOP])
    }
    fn send_clock(&mut self) -> Result<(), MidiError> {
        debug!("Send Clock");
        self.send_bytes(&[CLOCK])
    }
    fn send_note_on(&mut self, channel_id: u8, note: u8, velocity: u8) -> Result<(), MidiError> {
        debug!(
            "Send Note On: Channel: {channel_id}, Note: {:?}",
            MidiNote::from_midi_value(note, velocity)
        );
        self.send_bytes(&[
            NOTE_ON | (channel_id - 1),
            note & DATA_MASK,
            velocity & DATA_MASK,
        ])
    }
    fn send_note_off(&mut self, channel_id: u8, note: u8) -> Result<(), MidiError> {
        debug!(
            "Send Note Off: Channel: {channel_id}, Note: {:?}",
            MidiNote::from_midi_value(note, 0)
        );
        self.send_bytes(&[NOTE_OFF | (channel_id - 1), note & DATA_MASK, 0])
    }
    fn send_cc(&mut self, channel_id: u8, parameter: u8, value: u8) -> Result<(), MidiError> {
        debug!("Send CC: Channel: {channel_id}, parameter: {parameter}, value: {value}");
        self.send_bytes(&[
            CC | (channel_id - 1),
            parameter & DATA_MASK,
            value & DATA_MASK,
        ])
    }
    fn send_pc(&mut self, channel_id: u8, value: u8) -> Result<(), MidiError> {
        debug!("Send PC: Channel: {channel_id}, value: {value}");
        self.send_bytes(&[PC | (channel_id - 1), value & DATA_MASK])
    }
    fn send_pitch_bend(&mut self, channel_id: u8, value: u16) -> Result<(), MidiError> {
        debug!("Send Pitch Bend: Channel: {channel_id}, value: {value}");
        let lsb = (value & 0x7F) as u8;
        let msb = ((value >> 7) & 0x7F) as u8;
        self.send_bytes(&[PITCH_BEND | (channel_id - 1), lsb, msb])
    }
}
