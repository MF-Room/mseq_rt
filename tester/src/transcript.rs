//! What a capture says the sequencer played, tick by tick.

use std::time::Instant;

use crate::midi::{CLOCK, Event};

const NOTE_OFF: u8 = 0x80;
const NOTE_ON: u8 = 0x90;

/// A capture, with each message placed on the tick it was sent on.
pub struct Transcript {
    /// When each Clock arrived.
    clocks: Vec<Instant>,
    /// Every other message, with the number of Clocks before it.
    messages: Vec<(usize, Vec<u8>)>,
}

impl Transcript {
    pub fn new(events: &[Event]) -> Self {
        let mut clocks = vec![];
        let mut messages = vec![];
        for event in events {
            if event.bytes == [CLOCK] {
                clocks.push(event.at);
            } else {
                messages.push((clocks.len(), event.bytes.clone()));
            }
        }
        Self { clocks, messages }
    }

    pub fn clocks(&self) -> usize {
        self.clocks.len()
    }

    /// The channel messages sent before Clock number `until`, in order, on `channel` (1 to 16) if
    /// given.
    pub fn channel_messages(&self, until: usize, channel: Option<u8>) -> Vec<(usize, Vec<u8>)> {
        self.messages
            .iter()
            .filter(|(clock, bytes)| {
                *clock < until
                    && bytes[0] < 0xF0
                    && channel.is_none_or(|channel| bytes[0] & 0x0F == channel - 1)
            })
            .cloned()
            .collect()
    }

    /// The Start, Stop and Continue messages, with the number of Clocks before them.
    pub fn transport(&self) -> Vec<(usize, u8)> {
        self.messages
            .iter()
            .filter(|(_, bytes)| bytes.len() == 1 && bytes[0] >= 0xF8)
            .map(|(clock, bytes)| (*clock, bytes[0]))
            .collect()
    }

    /// The messages that came after the last Clock.
    pub fn tail(&self) -> Vec<Vec<u8>> {
        self.messages
            .iter()
            .filter(|(clock, _)| *clock == self.clocks.len())
            .map(|(_, bytes)| bytes.clone())
            .collect()
    }

    /// The tempo the Clocks keep on average, in BPM.
    pub fn bpm(&self) -> Option<f64> {
        let (first, last) = (self.clocks.first()?, self.clocks.last()?);
        let ticks = self.clocks.len().checked_sub(1).filter(|&n| n > 0)?;
        let tick = last.duration_since(*first).as_secs_f64() / ticks as f64;
        Some(60.0 / (24.0 * tick))
    }

    /// The largest gap between two Clocks, against the mean, in milliseconds.
    pub fn worst_jitter_ms(&self) -> Option<f64> {
        let bpm = self.bpm()?;
        let mean = 60.0 / (24.0 * bpm);
        self.clocks
            .windows(2)
            .map(|pair| (pair[1].duration_since(pair[0]).as_secs_f64() - mean).abs() * 1000.0)
            .max_by(f64::total_cmp)
    }

    /// The notes started on `channel` (1 to 16), in order.
    pub fn notes_on(&self, channel: u8) -> Vec<u8> {
        self.messages
            .iter()
            .filter(|(_, bytes)| {
                bytes.len() == 3 && bytes[0] == NOTE_ON | (channel - 1) && bytes[2] > 0
            })
            .map(|(_, bytes)| bytes[1])
            .collect()
    }

    /// The notes still playing at the end: started, and not stopped after.
    pub fn hanging_notes(&self) -> Vec<(u8, u8)> {
        let mut playing = vec![];
        for (_, bytes) in &self.messages {
            let [status, note, velocity] = bytes[..] else {
                continue;
            };
            let key = (status & 0x0F, note);
            match status & 0xF0 {
                NOTE_ON if velocity > 0 => playing.push(key),
                NOTE_ON | NOTE_OFF => playing.retain(|playing| *playing != key),
                _ => {}
            }
        }
        playing
    }
}
