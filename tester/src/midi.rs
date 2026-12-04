//! The host's MIDI ports: what the tester sends, and what it captures.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use midir::os::unix::{VirtualInput, VirtualOutput};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

/// The tester's name, as an ALSA client.
const CLIENT: &str = "mseq tester";

/// A MIDI message received, and when.
#[derive(Clone)]
pub struct Event {
    pub at: Instant,
    pub bytes: Vec<u8>,
}

/// Records the messages a port receives.
pub struct Capture {
    events: Arc<Mutex<Vec<Event>>>,
    _connection: MidiInputConnection<()>,
}

impl Capture {
    /// Captures the host's input port whose name contains `name`.
    pub fn port(name: &str) -> Result<Self> {
        let input = new_input()?;
        let port = find(input.ports(), |port| input.port_name(port).ok(), name)?;
        let events = Arc::default();
        let connection = input
            .connect(&port, "capture", record(Arc::clone(&events)), ())
            .map_err(|e| anyhow!("{name}: {e}"))?;
        Ok(Self {
            events,
            _connection: connection,
        })
    }

    /// Captures a new virtual port, named `name`, that other clients can send to.
    pub fn new_virtual(name: &str) -> Result<Self> {
        let events = Arc::default();
        let connection = new_input()?
            .create_virtual(name, record(Arc::clone(&events)), ())
            .map_err(|e| anyhow!("{name}: {e}"))?;
        Ok(Self {
            events,
            _connection: connection,
        })
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    /// Forgets the messages received so far.
    pub fn clear(&self) {
        self.events.lock().unwrap().clear();
    }

    /// Writes the messages to `path`, one a line, with their time from the first in ms.
    pub fn save(&self, path: &Path) -> Result<()> {
        let events = self.events();
        let mut file = BufWriter::new(File::create(path)?);
        if let Some(first) = events.first() {
            for event in &events {
                let ms = event.at.duration_since(first.at).as_secs_f64() * 1000.0;
                writeln!(file, "{ms:10.3} {:02X?}", event.bytes)?;
            }
        }
        Ok(())
    }

    /// Waits until the message `bytes` arrives, for at most `timeout`.
    pub fn wait_for(&self, bytes: &[u8], timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.events.lock().unwrap().iter().any(|e| e.bytes == bytes) {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }
}

fn record(events: Arc<Mutex<Vec<Event>>>) -> impl FnMut(u64, &[u8], &mut ()) + Send + 'static {
    move |_, bytes, _| {
        events.lock().unwrap().push(Event {
            at: Instant::now(),
            bytes: bytes.to_vec(),
        });
    }
}

fn new_input() -> Result<MidiInput> {
    let mut input = MidiInput::new(CLIENT)?;
    // Clock and transport are what the tests are about.
    input.ignore(Ignore::None);
    Ok(input)
}

/// Sends the same messages to several ports at once: the board's MIDI IN 1, and desktop mseq's
/// input.
pub struct Outputs(Vec<MidiOutputConnection>);

impl Outputs {
    /// The host's output port whose name contains `board`, and, if given, a new virtual port named
    /// `desktop`.
    pub fn open(board: &str, desktop: Option<&str>) -> Result<Self> {
        let output = MidiOutput::new(CLIENT)?;
        let port = find(output.ports(), |port| output.port_name(port).ok(), board)?;
        let mut connections = vec![
            output
                .connect(&port, "send")
                .map_err(|e| anyhow!("{board}: {e}"))?,
        ];
        if let Some(desktop) = desktop {
            connections.push(
                MidiOutput::new(CLIENT)?
                    .create_virtual(desktop)
                    .map_err(|e| anyhow!("{desktop}: {e}"))?,
            );
        }
        Ok(Self(connections))
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        for connection in &mut self.0 {
            connection.send(bytes)?;
        }
        Ok(())
    }

    /// Sends to the board only.
    pub fn send_board(&mut self, bytes: &[u8]) -> Result<()> {
        Ok(self.0[0].send(bytes)?)
    }

    /// Sends `count` Clocks at `bpm`, against absolute deadlines.
    pub fn clocks(&mut self, count: u32, bpm: u32) -> Result<()> {
        let period = Duration::from_secs(60) / (24 * bpm);
        let mut next = Instant::now();
        for _ in 0..count {
            self.send(&[CLOCK])?;
            next += period;
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        Ok(())
    }
}

/// The index, among the host's output ports as mseq lists them, of the one whose name contains
/// `name`.
pub fn output_index(name: &str) -> Result<u32> {
    let output = MidiOutput::new(CLIENT)?;
    index(&output.ports(), |port| output.port_name(port).ok(), name)
}

/// The index, among the host's input ports as mseq lists them, of the one whose name contains
/// `name`.
pub fn input_index(name: &str) -> Result<u32> {
    let input = MidiInput::new(CLIENT)?;
    index(&input.ports(), |port| input.port_name(port).ok(), name)
}

fn index<P>(ports: &[P], name_of: impl Fn(&P) -> Option<String>, name: &str) -> Result<u32> {
    let names: Vec<_> = ports
        .iter()
        .map(|p| name_of(p).unwrap_or_default())
        .collect();
    match names.iter().position(|n| n.contains(name)) {
        Some(index) => Ok(index.try_into()?),
        None => bail!("No MIDI port named {name:?} among {names:?}"),
    }
}

fn find<P: Clone>(ports: Vec<P>, name_of: impl Fn(&P) -> Option<String>, name: &str) -> Result<P> {
    let index = index(&ports, name_of, name)?;
    Ok(ports[index as usize].clone())
}

pub const CLOCK: u8 = 0xF8;
pub const START: u8 = 0xFA;
pub const CONTINUE: u8 = 0xFB;
pub const STOP: u8 = 0xFC;

/// Lists the host's MIDI ports.
pub fn list() -> Result<()> {
    let output = MidiOutput::new(CLIENT)?;
    for port in output.ports() {
        println!("Output: {}", output.port_name(&port)?);
    }
    let input = MidiInput::new(CLIENT)?;
    for port in input.ports() {
        println!("Input: {}", input.port_name(&port)?);
    }
    Ok(())
}
