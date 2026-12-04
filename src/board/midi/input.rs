//! MIDI IN: each input's USART interrupt parses the bytes it receives and queues the messages they
//! complete.

use log::warn;
use mseq_core::{MidiMessage, MidiNote};
use rtic_sync::channel::{Receiver, Sender, TrySendError};
use stm32f4xx_hal::{
    prelude::*,
    serial::{Instance, Rx},
};

use super::{CC, CLOCK, CONTINUE, NOTE_OFF, NOTE_ON, PC, PITCH_BEND, START, STOP};

/// Channel messages of both inputs, with the id of their input, for `handle_input`.
pub const INPUT_CAPACITY: usize = 64;
pub type InputSender = Sender<'static, (usize, MidiMessage), INPUT_CAPACITY>;
pub type InputReceiver = Receiver<'static, (usize, MidiMessage), INPUT_CAPACITY>;

/// Transport (Clock, Start, Stop, Continue) of the clock source, for `slave_transport`. One FIFO
/// with one consumer, so it is applied in arrival order.
pub const TRANSPORT_CAPACITY: usize = 64;
pub type TransportSender = Sender<'static, MidiMessage, TRANSPORT_CAPACITY>;
pub type TransportReceiver = Receiver<'static, MidiMessage, TRANSPORT_CAPACITY>;

/// A MIDI input: its USART receiver, and where its messages go.
///
/// The queues are bounded where the desktop's are not. 64 messages is generous: filling one means
/// its consumer has not run for tens of milliseconds.
pub struct InPort<U: Instance> {
    rx: Rx<U>,
    id: usize,
    parser: MidiParser,
    inputs: InputSender,
    /// `Some` on the clock source of a slave. Elsewhere transport is dropped, as the desktop drops
    /// it from an input that is not the clock source.
    transport: Option<TransportSender>,
}

impl<U: Instance> InPort<U> {
    pub fn new(
        mut rx: Rx<U>,
        id: usize,
        inputs: InputSender,
        transport: Option<TransportSender>,
    ) -> Self {
        rx.listen();
        Self {
            rx,
            id,
            parser: MidiParser::new(),
            inputs,
            transport,
        }
    }

    /// Reads the byte the USART received, if any, and queues the message it completes.
    ///
    /// Runs in the USART interrupt, at the highest priority: it neither allocates nor logs, but
    /// on a fault.
    pub fn on_interrupt(&mut self) {
        // USART1's interrupt also fires for MIDI OUT.
        if !self.rx.is_rx_not_empty() {
            return;
        }
        let byte = match self.rx.read() {
            Ok(byte) => byte,
            Err(error) => {
                warn!("MIDI IN {}: {error:?}", self.id + 1);
                return;
            }
        };
        let Some(message) = self.parser.parse(byte) else {
            return;
        };
        let full = if message.is_transport() {
            self.transport
                .as_mut()
                .is_some_and(|transport| is_full(transport.try_send(message)))
        } else {
            is_full(self.inputs.try_send((self.id, message)))
        };
        if full {
            warn!("MIDI IN {}: queue full, {message:?} dropped", self.id + 1);
        }
    }
}

/// Whether a message was dropped for lack of room. A consumer can also have ended, once the
/// sequencer finished: then nothing is missed.
fn is_full<T>(sent: Result<(), TrySendError<T>>) -> bool {
    matches!(sent, Err(TrySendError::Full(_)))
}

/// Incremental parser turning a USART byte stream into [`MidiMessage`]s.
///
/// Mirrors what `MidiMessage::parse` does on a whole message in the desktop platform
/// layer, but byte by byte, since the UART hands us one byte at a time and there is no
/// driver in front of us to frame or filter the stream. That means this parser also has
/// to handle what MIDI allows on the wire:
///
/// - **System Real-Time** (0xF8-0xFF) may appear *between* the bytes of another message,
///   so those bytes are answered immediately and never touch the buffer.
/// - **System Common / SysEx** (0xF0-0xF7) cancel running status and abandon whatever
///   message was in flight.
/// - **Running status**: a channel message may omit its status byte and reuse the
///   previous one, so the status is kept separately from the data bytes.
/// - A status byte arriving mid-message is a resync point, not data.
struct MidiParser {
    /// Status byte currently in effect, retained across messages for running status.
    /// `None` until a supported channel status byte is seen.
    status: Option<u8>,
    /// Data bytes accumulated for the message in flight (at most two).
    data: [u8; 2],
    size: u8,
}

impl MidiParser {
    const fn new() -> Self {
        Self {
            status: None,
            data: [0; 2],
            size: 0,
        }
    }

    fn parse(&mut self, byte: u8) -> Option<MidiMessage> {
        match byte {
            // System Real-Time: single bytes that can interleave with a message in
            // flight, so they are answered without disturbing the buffer. The ones we do
            // not model (Active Sensing, System Reset, undefined) are simply ignored.
            0xF8..=0xFF => {
                return match byte {
                    CLOCK => Some(MidiMessage::Clock),
                    START => Some(MidiMessage::Start),
                    STOP => Some(MidiMessage::Stop),
                    CONTINUE => Some(MidiMessage::Continue),
                    _ => None,
                };
            }
            // System Common and SysEx cancel running status and any partial message.
            0xF0..=0xF7 => {
                self.status = None;
                self.size = 0;
                return None;
            }
            _ => {}
        }

        // A status byte starts a new message, wherever it arrives.
        if byte & 0x80 != 0 {
            self.size = 0;
            self.status = match byte & 0xF0 {
                NOTE_OFF | NOTE_ON | CC | PC | PITCH_BEND => Some(byte),
                // A channel message we do not model (polyphonic aftertouch, channel
                // pressure): drop it and its data bytes rather than misreading them.
                _ => None,
            };
            return None;
        }

        // Data byte: only meaningful once a supported status byte has been seen.
        let status = self.status?;
        self.data[usize::from(self.size)] = byte;
        self.size += 1;

        let expected = if status & 0xF0 == PC { 1 } else { 2 };
        if self.size < expected {
            return None;
        }
        // Keep `status` so a following data byte starts another message of the same
        // kind, as running status requires.
        self.size = 0;

        let channel = (status & 0x0F) + 1;
        match status & 0xF0 {
            NOTE_OFF => Some(MidiMessage::NoteOff {
                channel,
                note: MidiNote::from_midi_value(self.data[0], self.data[1]),
            }),
            NOTE_ON => Some(MidiMessage::NoteOn {
                channel,
                note: MidiNote::from_midi_value(self.data[0], self.data[1]),
            }),
            CC => Some(MidiMessage::CC {
                channel,
                controller: self.data[0],
                value: self.data[1],
            }),
            PC => Some(MidiMessage::PC {
                channel,
                value: self.data[0],
            }),
            PITCH_BEND => Some(MidiMessage::PitchBend {
                channel,
                value: (u16::from(self.data[1]) << 7) | u16::from(self.data[0]),
            }),
            _ => None,
        }
    }
}
