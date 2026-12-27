//! The sim, with a probe app: what goes out on which step, the inputs, the clock source in slave
//! mode, the store, each sim's platform, the end, the screen; and the heap meter.

use std::alloc::{GlobalAlloc, Layout};

use mseq_core::{Instruction, MidiNote, Note};
use objshelf::Handle;

use super::*;
use crate::input;

const COUNT: &str = "probe/count";
/// Adds 1 to the stored count, and asks for a flush if its value is 1.
const CC_COUNT: u8 = 1;
/// Sends a note-on of its value at once, on the channel one above the input's id: what an input
/// forwards.
const CC_ECHO: u8 = 2;
/// Quits at the next update.
const CC_QUIT: u8 = 3;

/// Plays C4 on each beat, for 12 steps, and keeps a count in its store.
struct Probe {
    count: Handle<u32>,
    mode: Mode,
    seed: u64,
    /// The seed that the last `update` read: the platform while it plays.
    seed_in_update: Option<u64>,
    quit: bool,
}

impl<B: Backend> App<B> for Probe
where
    B::Error: Debug,
{
    fn new(store: &mut ObjShelf<B>) -> Self {
        let count = objshelf::get_or_insert_with(store, COUNT, || 0)
            .unwrap()
            .unwrap();
        Self {
            count,
            mode: crate::mode(),
            seed: crate::seed(),
            seed_in_update: None,
            quit: false,
        }
    }

    fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        self.seed_in_update = Some(crate::seed());
        if self.quit {
            context.quit();
            return vec![];
        }
        if !context.get_step().is_multiple_of(24) {
            return vec![];
        }
        vec![Instruction::PlayNote {
            midi_note: c4(100),
            len: 12,
            channel_id: 1,
        }]
    }

    fn handle_input(
        &mut self,
        input_id: usize,
        input: MidiMessage,
        _: &Context,
        store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        let MidiMessage::CC {
            controller, value, ..
        } = input
        else {
            return vec![];
        };
        match controller {
            CC_COUNT => {
                let counted = objshelf::with_mut(store, &self.count, |count| *count += 1);
                assert_eq!(counted.unwrap(), Some(()), "never busy in a sim");
                if value == 1 {
                    crate::flush();
                }
            }
            CC_ECHO => {
                let note = MidiNote::from_midi_value(value, 100);
                let channel = u8::try_from(input_id + 1).unwrap();
                let midi_message = MidiMessage::NoteOn { channel, note };
                return vec![Instruction::MidiMessage { midi_message }];
            }
            CC_QUIT => self.quit = true,
            _ => {}
        }
        vec![]
    }

    fn screen(&self, context: &Context) -> String {
        format!("Beat {}", context.get_step() / 24)
    }
}

fn c4(velocity: u8) -> MidiNote {
    MidiNote::new(Note::C, 4, velocity)
}

fn cc(controller: u8, value: u8) -> MidiMessage {
    MidiMessage::CC {
        channel: 1,
        controller,
        value,
    }
}

fn at(step: u32, message: MidiMessage) -> Sent {
    Sent { step, message }
}

fn on(step: u32) -> Sent {
    let note = c4(100);
    at(step, MidiMessage::NoteOn { channel: 1, note })
}

fn off(step: u32) -> Sent {
    let note = c4(0);
    at(step, MidiMessage::NoteOff { channel: 1, note })
}

fn clock(step: u32) -> Sent {
    at(step, MidiMessage::Clock)
}

fn start(flash: &RamFlash, options: Options) -> Sim<Probe> {
    Sim::boot(flash, options).unwrap()
}

fn slave() -> Options {
    Options {
        mode: Mode::Slave,
        ..Options::default()
    }
}

/// The count on the flash, read by mounting it again.
fn stored_count(flash: &RamFlash) -> Option<u32> {
    let mut store = flash.mount().unwrap();
    let count = match objshelf::get::<u32, _>(&mut store, COUNT) {
        Err(objshelf::Error::NotFound) => None,
        count => objshelf::with(&mut store, &count.unwrap(), |count| *count).unwrap(),
    };
    store.unmount().unwrap();
    count
}

/// The objects written on the flash, as the sim's store has it.
fn objects_written(sim: &mut Sim<Probe>) -> usize {
    objshelf::usage(sim.store()).objects
}

#[test]
fn notes_go_out_on_their_steps() {
    let mut sim = start(&RamFlash::new(), Options::default());
    // Steps 0 to 48.
    sim.ticks(49);
    let sent = sim.take_sent();

    // The Start that `init` asked for goes out before the first Clock, and each note after the
    // Clock of its step.
    assert_eq!(sent[..3], [at(0, MidiMessage::Start), clock(0), on(0)]);
    let clocks: Vec<u32> = sent
        .iter()
        .filter(|s| s.message == MidiMessage::Clock)
        .map(|s| s.step)
        .collect();
    assert_eq!(clocks, (0..49).collect::<Vec<_>>());
    let notes: Vec<_> = sent
        .into_iter()
        .filter(|s| !s.message.is_transport())
        .collect();
    assert_eq!(notes, [on(0), off(12), on(24), off(36), on(48)]);
    assert_eq!(sim.take_sent(), [], "taken");
    assert_eq!(sim.context().get_step(), 49);
}

#[test]
fn an_input_goes_out_before_the_next_step() {
    let mut sim = start(&RamFlash::new(), Options::default());
    // Steps 0 to 9, then the input, then step 10.
    sim.ticks(10);
    sim.take_sent();
    sim.input(1, cc(CC_ECHO, 64));
    sim.tick();
    let echo = MidiMessage::NoteOn {
        channel: 2,
        note: MidiNote::from_midi_value(64, 100),
    };
    assert_eq!(sim.take_sent(), [at(10, echo), clock(10)]);
}

#[test]
fn each_input_reaches_the_app_with_its_id() {
    let echo = |channel| MidiMessage::NoteOn {
        channel,
        note: MidiNote::from_midi_value(64, 100),
    };
    for mode in [Mode::Master, Mode::Slave] {
        let mut sim = start(&RamFlash::new(), Options { mode, ..slave() });
        sim.take_sent();
        sim.input(input::MIDI_IN, cc(CC_ECHO, 64));
        sim.input(input::MIDI_SYNC, cc(CC_ECHO, 64));
        sim.input(input::USB_MIDI, cc(CC_ECHO, 64));
        let echoes: Vec<_> = sim.take_sent().into_iter().map(|s| s.message).collect();
        assert_eq!(echoes, [echo(1), echo(2), echo(3)], "{mode:?}");
    }
}

#[test]
fn in_master_mode_the_transport_of_the_inputs_is_dropped() {
    let mut sim = start(&RamFlash::new(), Options::default());
    sim.ticks(2);
    sim.take_sent();
    for input_id in [input::MIDI_IN, input::MIDI_SYNC, input::USB_MIDI] {
        sim.input(input_id, MidiMessage::Stop);
        sim.input(input_id, MidiMessage::Clock);
    }
    assert_eq!(sim.take_sent(), []);
    assert!(sim.context().is_running());
}

#[test]
fn in_slave_mode_any_input_can_be_the_clock_source() {
    for input_id in [input::MIDI_IN, input::MIDI_SYNC, input::USB_MIDI] {
        let mut sim = start(&RamFlash::new(), slave());
        sim.input(input_id, MidiMessage::Start);
        sim.input(input_id, MidiMessage::Clock);
        assert_eq!(
            sim.take_sent(),
            [at(0, MidiMessage::Start), clock(0), on(0)],
            "input {input_id}"
        );
    }
}

#[test]
fn in_slave_mode_the_first_input_to_send_transport_is_the_clock_source() {
    let mut sim = start(&RamFlash::new(), slave());
    assert_eq!(sim.app().mode, Mode::Slave);
    // The clock source owns the transport: the Start that `init` asked for is not sent.
    assert_eq!(sim.take_sent(), []);
    assert!(sim.context().is_paused());

    // Clocks before a Start are sent on, and play nothing.
    sim.ticks(3);
    assert_eq!(sim.take_sent(), [clock(0), clock(0), clock(0)]);

    // MIDI SYNC sends transport first: each Clock after its Start plays a step, whether a tick or
    // MIDI SYNC gives it.
    sim.input(input::MIDI_SYNC, MidiMessage::Start);
    sim.ticks(24);
    sim.input(input::MIDI_SYNC, MidiMessage::Clock);
    let sent = sim.take_sent();
    assert_eq!(sent[..3], [at(0, MidiMessage::Start), clock(0), on(0)]);
    let notes: Vec<_> = sent
        .into_iter()
        .filter(|s| !s.message.is_transport())
        .collect();
    assert_eq!(notes, [on(0), off(12), on(24)]);
    assert_eq!(sim.screen(), ["Beat 1"]);

    // The transport of the other inputs is dropped.
    sim.input(input::MIDI_IN, MidiMessage::Stop);
    sim.input(input::USB_MIDI, MidiMessage::Stop);
    sim.input(input::MIDI_IN, MidiMessage::Clock);
    assert_eq!(sim.take_sent(), []);
    assert!(sim.context().is_running());

    // Stop turns off the note playing, and the step stays.
    sim.input(input::MIDI_SYNC, MidiMessage::Stop);
    assert_eq!(sim.take_sent(), [off(25), at(25, MidiMessage::Stop)]);
    sim.tick();
    assert_eq!(sim.take_sent(), [clock(25)]);
    // The tempo is unknown, as on the board until a beat of clock is measured.
    assert_eq!(sim.context().get_bpm(), None);
}

#[test]
fn a_flush_writes_the_store_at_once() {
    let flash = RamFlash::new();
    let mut sim = start(&flash, Options::default());
    // The count is new: in RAM only.
    assert_eq!(objects_written(&mut sim), 0);
    sim.input(0, cc(CC_COUNT, 0));
    assert_eq!((sim.flushes(), objects_written(&mut sim)), (0, 0));
    sim.input(0, cc(CC_COUNT, 1));
    assert_eq!((sim.flushes(), objects_written(&mut sim)), (1, 1));
    sim.finish().unwrap();
    assert_eq!(stored_count(&flash), Some(2));
}

#[test]
fn finishing_writes_what_was_not_flushed_and_dropping_does_not() {
    let flash = RamFlash::new();
    let mut sim = start(&flash, Options::default());
    sim.input(0, cc(CC_COUNT, 0));
    sim.input(0, cc(CC_COUNT, 0));
    assert_eq!(sim.flushes(), 0);
    sim.finish().unwrap();
    assert_eq!(stored_count(&flash), Some(2));

    // The next run reads it back.
    let mut sim = start(&flash, Options::default());
    sim.input(0, cc(CC_COUNT, 0));
    sim.finish().unwrap();
    assert_eq!(stored_count(&flash), Some(3));

    // A reset loses what was not flushed.
    let mut sim = start(&flash, Options::default());
    sim.input(0, cc(CC_COUNT, 0));
    drop(sim);
    assert_eq!(stored_count(&flash), Some(3));
}

#[test]
fn each_sim_has_its_own_platform() {
    let mut master = start(
        &RamFlash::new(),
        Options {
            seed: 1,
            ..Options::default()
        },
    );
    let mut slave = start(&RamFlash::new(), Options { seed: 2, ..slave() });
    assert_eq!((master.app().seed, master.app().mode), (1, Mode::Master));
    assert_eq!((slave.app().seed, slave.app().mode), (2, Mode::Slave));

    // Interleaved, on one thread.
    slave.input(0, MidiMessage::Start);
    for _ in 0..3 {
        master.tick();
        slave.tick();
        assert_eq!(master.app().seed_in_update, Some(1));
        assert_eq!(slave.app().seed_in_update, Some(2));
    }
}

#[test]
fn the_app_quitting_ends_the_run() {
    let mut sim = start(&RamFlash::new(), Options::default());
    // Steps 0 to 29: step 24's note plays until step 36.
    sim.ticks(30);
    sim.take_sent();
    // Asked between steps 29 and 30: the update of step 31 quits, and step 31 is the last.
    sim.input(0, cc(CC_QUIT, 127));
    sim.ticks(2);
    assert!(sim.is_finished());
    assert_eq!(
        sim.take_sent(),
        [clock(30), clock(31), off(32), at(32, MidiMessage::Stop)]
    );

    // Then nothing happens.
    sim.ticks(30);
    sim.input(0, cc(CC_ECHO, 64));
    assert_eq!(sim.take_sent(), []);
    assert_eq!(sim.finish().unwrap(), [], "the end is sent once");
}

#[test]
fn finishing_turns_off_the_notes_and_stops() {
    let mut sim = start(&RamFlash::new(), Options::default());
    sim.ticks(5);
    sim.take_sent();
    assert_eq!(sim.finish().unwrap(), [off(5), at(5, MidiMessage::Stop)]);
}

/// Shows text that the board's screen cuts.
struct Shows;

impl<B: Backend> App<B> for Shows {
    fn new(_: &mut ObjShelf<B>) -> Self {
        Shows
    }

    fn init(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        vec![]
    }

    fn update(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        vec![]
    }

    fn screen(&self, _: &Context) -> String {
        let long = "x".repeat(30);
        ["Café\tau lait", long.as_str(), "3", "4", "5", "6", "7"].join("\n")
    }
}

#[test]
fn the_screen_is_what_the_board_draws() {
    let sim = Sim::<Shows>::boot(&RamFlash::new(), Options::default()).unwrap();
    assert_eq!(
        sim.screen(),
        ["Caf??au lait", &"x".repeat(21), "3", "4", "5", "6"]
    );
}

#[test]
fn the_ram_flash_is_nor_flash() {
    let mut flash = RamFlash::new();
    let mut byte = [0];
    flash.read(4096, &mut byte).unwrap();
    assert_eq!(byte, [0xFF], "blank");
    flash.write(4096, &[0b1010_1010]).unwrap();
    flash.write(4096, &[0b0110_0110]).unwrap();
    flash.clone().read(4096, &mut byte).unwrap();
    assert_eq!(byte, [0b0010_0010], "a write clears bits, in every clone");
    flash.erase(4096, 8192).unwrap();
    flash.read(4096, &mut byte).unwrap();
    assert_eq!(byte, [0xFF], "an erase sets them");
    assert_eq!(flash.erase(0, 100), Err(NorFlashErrorKind::NotAligned));
    assert_eq!(
        flash.read(STORE_BYTES as u32, &mut byte),
        Err(NorFlashErrorKind::OutOfBounds)
    );
}

#[test]
fn heap_meter_counts_the_peak_above_the_start() {
    let meter = HeapMeter::new();
    let big = Layout::from_size_align(1000, 8).unwrap();
    let small = Layout::from_size_align(300, 8).unwrap();
    // SAFETY: each block is freed once, with the layout it was allocated with.
    unsafe {
        // In use before: not counted, nor is its freeing.
        let before = meter.alloc(big);
        let ((), peak) = meter.peak(|| {
            let a = meter.alloc(small);
            let b = meter.alloc(small);
            meter.dealloc(a, small);
            meter.dealloc(before, big);
            let c = meter.alloc(small);
            meter.dealloc(b, small);
            meter.dealloc(c, small);
        });
        assert_eq!(peak, 600);
    }
}
