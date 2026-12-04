//! MIDI OUT: [`MidiOut`] queues the bytes of whole messages, and [`OutPort`], in the USART1
//! interrupt, shifts them out one per TXE interrupt, without stalling the task that sent them.
//!
//! At 31250 baud a byte takes 320 µs, so even a saturated wire is ~3125 interrupts per second:
//! DMA would batch those away for a fraction of a percent of the core.
//!
//! Everything goes out in the order it was sent, Clock included, as it does from the desktop
//! through a MIDI interface: a Clock waits for the bytes queued before it. A tick's post-tick sends
//! its Clock first, so only the bytes of a burst longer than a tick period delay the next one.

use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m::peripheral::NVIC;
use heapless::spsc::{Consumer, Producer, Queue};
use log::trace;
use stm32f4xx_hal::{
    pac::{self, USART1},
    prelude::*,
    serial::Tx,
};
use thiserror::Error;

use super::{CC, CLOCK, CONTINUE, NOTE_OFF, NOTE_ON, PC, PITCH_BEND, START, STOP};

/// The queue between [`MidiOut`] and [`OutPort`]: 511 bytes, 160 ms of wire time.
pub type OutQueue = Queue<u8, 512>;

/// `false` while bytes are pending for, or being handed to, USART1.
///
/// Cleared by [`MidiOut`] once bytes are queued, and set by [`OutPort`] when it finds nothing
/// left, so that the shutdown can tell when the closing messages of `MidiController::finish` have
/// gone out.
static TX_IDLE: AtomicBool = AtomicBool::new(true);

/// Whether everything sent has been handed to USART1. The last byte may still be shifting out.
pub fn is_idle() -> bool {
    TX_IDLE.load(Ordering::Acquire)
}

#[derive(Error, Debug)]
pub enum MidiError {
    #[error("MIDI OUT queue full: message dropped")]
    Full,
}

/// MIDI data bytes carry 7 bits; the top bit marks a status byte. Masking keeps an out-of-range
/// value from being read as the start of a new message by the receiver.
const DATA_MASK: u8 = 0x7F;

/// The status byte of a channel message of `kind` on channel `channel_id`, 1 to 16. Masked, so
/// that an out-of-range channel cannot turn it into another kind of message.
fn status(kind: u8, channel_id: u8) -> u8 {
    kind | (channel_id.wrapping_sub(1) & 0x0F)
}

/// The sending end of MIDI OUT, which `MidiController` drives.
pub struct MidiOut {
    queue: Producer<'static, u8>,
}

impl MidiOut {
    pub fn new(queue: Producer<'static, u8>) -> Self {
        Self { queue }
    }

    /// Queues the whole message `bytes`, or nothing if the queue cannot take all of it: a message
    /// cut short would be misread by the receiver.
    fn send(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        // `len` can only overestimate on the producer side, while `OutPort` dequeues.
        if self.queue.capacity() - self.queue.len() < bytes.len() {
            return Err(MidiError::Full);
        }
        trace!(target: "midi", "MIDI OUT {bytes:02X?}");
        for &byte in bytes {
            // Room checked above.
            let _ = self.queue.enqueue(byte);
        }
        wake_out_port();
        Ok(())
    }
}

/// Pends USART1 so that `OutPort` starts handing the bytes over.
///
/// Only the interrupt may touch `CR1`: `listen` and `unlisten` are a read-modify-write, and this
/// runs at lower priorities. `TX_IDLE` is cleared after the bytes are queued, not before: clearing
/// it first would let the interrupt preempt on an empty queue, set it back, and leave the shutdown
/// free to halt with bytes queued. This way it can only be wrong in the safe direction, and the
/// interrupt pended here corrects it.
fn wake_out_port() {
    TX_IDLE.store(false, Ordering::Release);
    NVIC::pend(pac::Interrupt::USART1);
}

impl mseq_core::MidiOut for MidiOut {
    type Error = MidiError;

    fn send_start(&mut self) -> Result<(), MidiError> {
        self.send(&[START])
    }

    fn send_continue(&mut self) -> Result<(), MidiError> {
        self.send(&[CONTINUE])
    }

    fn send_stop(&mut self) -> Result<(), MidiError> {
        self.send(&[STOP])
    }

    fn send_clock(&mut self) -> Result<(), MidiError> {
        self.send(&[CLOCK])
    }

    fn send_note_on(&mut self, channel_id: u8, note: u8, velocity: u8) -> Result<(), MidiError> {
        self.send(&[
            status(NOTE_ON, channel_id),
            note & DATA_MASK,
            velocity & DATA_MASK,
        ])
    }

    fn send_note_off(&mut self, channel_id: u8, note: u8) -> Result<(), MidiError> {
        self.send(&[status(NOTE_OFF, channel_id), note & DATA_MASK, 0])
    }

    fn send_cc(&mut self, channel_id: u8, parameter: u8, value: u8) -> Result<(), MidiError> {
        self.send(&[
            status(CC, channel_id),
            parameter & DATA_MASK,
            value & DATA_MASK,
        ])
    }

    fn send_pc(&mut self, channel_id: u8, value: u8) -> Result<(), MidiError> {
        self.send(&[status(PC, channel_id), value & DATA_MASK])
    }

    fn send_pitch_bend(&mut self, channel_id: u8, value: u16) -> Result<(), MidiError> {
        let lsb = (value & 0x7F) as u8;
        let msb = ((value >> 7) & 0x7F) as u8;
        self.send(&[status(PITCH_BEND, channel_id), lsb, msb])
    }
}

/// The USART1 end of MIDI OUT.
pub struct OutPort {
    tx: Tx<USART1>,
    queue: Consumer<'static, u8>,
}

impl OutPort {
    /// TXE stays unlistened until there is something to send.
    pub fn new(tx: Tx<USART1>, queue: Consumer<'static, u8>) -> Self {
        Self { tx, queue }
    }

    /// Hands USART1 its next byte once it can take one, and stops the TXE interrupt when nothing
    /// is left. Runs in the USART1 interrupt.
    pub fn on_interrupt(&mut self) {
        if !self.tx.is_tx_empty() {
            return;
        }
        match self.queue.dequeue() {
            Some(byte) => {
                // Infallible here: the only error `write` can return is `WouldBlock`, which means
                // TXE is clear, and it was just checked to be set.
                let _ = self.tx.write(byte);
                self.tx.listen();
            }
            None => {
                // The byte just written is still shifting out, but it leaves on its own.
                self.tx.unlisten();
                TX_IDLE.store(true, Ordering::Release);
            }
        }
    }
}
