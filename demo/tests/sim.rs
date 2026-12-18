//! The demo app, run by mseq_rt's sim: what it plays, what its CCs do, what it saves, and what its
//! screen shows, with no MIDI port and no board. A bar takes microseconds.

use mseq_rt::Mode;
use mseq_rt::mseq_core::{MidiMessage, MidiNote, TICKS_PER_BEAT};
use mseq_rt::sim::{Options, RamBackend, RamFlash, Sent, Sim};

use demo::Demo;

/// Ticks in a bar: the demo's track loops on it.
const BAR: u32 = 4 * TICKS_PER_BEAT;

fn start(flash: &RamFlash, options: Options) -> Sim<Demo, RamBackend> {
    Sim::new(flash.config(), options).unwrap()
}

fn cc(controller: u8) -> MidiMessage {
    MidiMessage::CC {
        channel: 1,
        controller,
        value: 127,
    }
}

/// The notes played, by the step they start on.
fn note_ons(sent: &[Sent]) -> Vec<(u32, u8)> {
    sent.iter()
        .filter_map(|sent| match sent.message {
            MidiMessage::NoteOn { channel: 1, note } => Some((sent.step, note.midi_value())),
            _ => None,
        })
        .collect()
}

/// A bar of the track from step 0: C E G B in octave 4 (MIDI 48, 52, 55, 59), moved up
/// `semitones`.
fn bar(semitones: u8) -> Vec<(u32, u8)> {
    [48, 52, 55, 59]
        .into_iter()
        .zip(0..)
        .map(|(note, beat)| (beat * TICKS_PER_BEAT, note + semitones))
        .collect()
}

/// The key that the screen shows, as in "Key C#  Playing".
fn key(sim: &Sim<Demo, RamBackend>) -> String {
    let screen = sim.screen();
    let line = screen[3].strip_prefix("Key ").unwrap();
    line.split_whitespace().next().unwrap().to_owned()
}

#[test]
fn a_blank_store_plays_the_default_track_in_c() {
    let mut sim = start(&RamFlash::new(), Options::default());
    sim.ticks(BAR);
    assert_eq!(note_ons(&sim.take_sent()), bar(0));
    assert_eq!(
        sim.screen(),
        ["mseq demo  Master", "120 BPM", "Beat 4", "Key C  Playing"]
    );
}

#[test]
fn cc_20_moves_the_key_up_and_the_next_run_keeps_it() {
    let flash = RamFlash::new();
    let mut sim = start(&flash, Options::default());
    sim.input(0, cc(20));
    assert!(sim.flushes() > 0, "the key is saved");
    sim.ticks(BAR);
    // Step 0 was prepared as the app started, before the CC: its note is still a C.
    let c_sharp = bar(1);
    let mut played = vec![(0, 48)];
    played.extend_from_slice(&c_sharp[1..]);
    assert_eq!(note_ons(&sim.take_sent()), played);
    assert_eq!(key(&sim), "C#");
    sim.finish().unwrap();

    // The next boot reads the key back.
    let mut sim = start(&flash, Options::default());
    sim.ticks(BAR);
    assert_eq!(note_ons(&sim.take_sent()), bar(1));
    assert_eq!(key(&sim), "C#");
}

#[test]
fn cc_22_picks_the_same_key_for_the_same_seed() {
    let picked = |seed| {
        let mut sim = start(
            &RamFlash::new(),
            Options {
                seed,
                ..Options::default()
            },
        );
        sim.input(0, cc(22));
        key(&sim)
    };
    assert_ne!(picked(7), "C", "another key");
    assert_eq!(picked(7), picked(7));
}

#[test]
fn notes_go_out_a_minor_third_up_even_while_paused() {
    let options = Options {
        mode: Mode::Slave,
        ..Options::default()
    };
    let mut sim = start(&RamFlash::new(), options);
    // A slave waits for its clock source's Start: paused.
    assert_eq!(
        sim.screen(),
        ["mseq demo  Slave", "--- BPM", "Beat 0", "Key C  Paused"]
    );
    let note = MidiNote::from_midi_value(60, 90);
    sim.input(1, MidiMessage::NoteOn { channel: 5, note });
    sim.input(1, MidiMessage::NoteOff { channel: 5, note });
    // A note-off goes out with velocity 0.
    let on = MidiNote::from_midi_value(63, 90);
    let off = MidiNote::from_midi_value(63, 0);
    let sent: Vec<_> = sim
        .take_sent()
        .into_iter()
        .map(|s| (s.step, s.message))
        .collect();
    assert_eq!(
        sent,
        [
            (
                0,
                MidiMessage::NoteOn {
                    channel: 5,
                    note: on
                }
            ),
            (
                0,
                MidiMessage::NoteOff {
                    channel: 5,
                    note: off
                }
            ),
        ]
    );

    // Then it plays on the clock source's Start and Clocks.
    sim.input(0, MidiMessage::Start);
    sim.ticks(BAR);
    assert_eq!(note_ons(&sim.take_sent()), bar(0));
}

#[test]
fn cc_108_quits_once_the_key_is_saved() {
    let mut sim = start(&RamFlash::new(), Options::default());
    sim.ticks(30);
    sim.input(0, cc(20));
    sim.input(0, cc(108));
    sim.ticks(2);
    assert!(sim.is_finished());
    let sent = sim.take_sent();
    assert_eq!(sent.last().unwrap().message, MidiMessage::Stop);
    // Step 24's note, E4 from before the key changed, playing until step 36, is turned off.
    let e4 = MidiNote::from_midi_value(52, 0);
    let off = MidiMessage::NoteOff {
        channel: 1,
        note: e4,
    };
    assert!(sent.iter().any(|sent| sent.message == off));
}
