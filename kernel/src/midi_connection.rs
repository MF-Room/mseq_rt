use cortex_m::peripheral::NVIC;
use log::debug;
use mseq_core::MidiNote;
use rtic_sync::channel::Sender;
use stm32f4xx_hal::pac;
use thiserror::Error;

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

    fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        for &b in bytes {
            self.sender.try_send(b).map_err(|_| MidiError::Full)?;
        }
        NVIC::pend(pac::Interrupt::DMA2_STREAM7);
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
        self.send_bytes(&[NOTE_ON | (channel_id - 1), note, velocity])
    }
    fn send_note_off(&mut self, channel_id: u8, note: u8) -> Result<(), MidiError> {
        debug!(
            "Send Note Off: Channel: {channel_id}, Note: {:?}",
            MidiNote::from_midi_value(note, 0)
        );
        self.send_bytes(&[NOTE_OFF | (channel_id - 1), note, 0])
    }
    fn send_cc(&mut self, channel_id: u8, parameter: u8, value: u8) -> Result<(), MidiError> {
        debug!("Send CC: Channel: {channel_id}, parameter: {parameter}, value: {value}");
        self.send_bytes(&[CC | (channel_id - 1), parameter, value])
    }
    fn send_pc(&mut self, channel_id: u8, value: u8) -> Result<(), MidiError> {
        debug!("Send PC: Channel: {channel_id}, value: {value}");
        self.send_bytes(&[PC | (channel_id - 1), value])
    }
    fn send_pitch_bend(&mut self, channel_id: u8, value: u16) -> Result<(), MidiError> {
        debug!("Send Pitch Bend: Channel: {channel_id}, value: {value}");
        let lsb = (value & 0x7F) as u8;
        let msb = ((value >> 7) & 0x7F) as u8;
        self.send_bytes(&[0xE0 | (channel_id - 1), lsb, msb])
    }
}
