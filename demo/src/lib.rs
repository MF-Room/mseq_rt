//! The demo app: what it plays and what its screen shows, the same on the desktop and on the MSeq
//! board. `main.rs` runs it on either.
//!
//! It plays a track from its store, in a key also kept there:
//!
//! - CC 20 moves the key up a semitone and saves it, so the next run plays in that key.
//! - CC 22 moves the key to another one, at random, and saves it: the generator is seeded with
//!   the platform's seed, so each run picks differently.
//! - CC 21 reads the track and the key from the store again.
//! - CC 108 quits, once the key is saved.
//!
//! The store is busy with an object while a flush writes it: a few ms, or a few hundred when the
//! flash must erase a sector first. A new key plays at once, and is saved once the store can take
//! it; a reload waits for it too. The demo tries again on each call, so no CC is lost.
//!
//! Notes from either input are sent on a minor third up, even while paused. The screen shows the
//! platform's mode, the tempo, the beat and the key.

#![no_std]

extern crate alloc;

use alloc::{format, string::String, vec, vec::Vec};
use core::fmt::Debug;

use log::{debug, error, info};
use mseq_rt::mseq_core::{
    Context, DeteTrack, Instruction, MidiMessage, MidiNote, Note, TICKS_PER_BEAT, Track,
};
use mseq_rt::objshelf::{self, Handle, ObjShelf, Storable, backend::Backend};
use mseq_rt::{App, Mode};

/// The names of the objects in the store.
const TRACK: &str = "demo/track";
const KEY: &str = "demo/key";

const CC_KEY_UP: u8 = 20;
const CC_RELOAD: u8 = 21;
const CC_RANDOM_KEY: u8 = 22;
const CC_QUIT: u8 = 108;

/// The demo, as an [`App`]: the track and the key in the store, and what plays.
pub struct Demo {
    track: Handle<DeteTrack>,
    key: Handle<Note>,
    /// What plays: the stored track, transposed to the stored key.
    playing: DeteTrack,
    playing_key: Note,
    /// `playing_key` is not in the store yet: it was busy.
    key_unsaved: bool,
    /// A reload asked for while the store was busy, or before the key was saved.
    reload_wanted: bool,
    /// The state of the generator that picks a random key.
    random: u64,
    /// Asked for in `handle_input`, which can't change the context: done by the next `update`
    /// that finds the key saved.
    quit: bool,
}

impl<B: Backend> App<B> for Demo
where
    B::Error: Debug,
{
    /// Reads the track and the key from the store. On a blank store, the defaults are inserted,
    /// and the flush writes them: the next run reads them back.
    fn new(store: &mut ObjShelf<B>) -> Self {
        let track = stored(store, TRACK, default_track);
        let key = stored(store, KEY, || Note::C);
        mseq_rt::flush();
        let mut demo = Self {
            track,
            key,
            playing: DeteTrack::default(),
            playing_key: Note::C,
            key_unsaved: false,
            reload_wanted: false,
            random: mseq_rt::seed(),
            quit: false,
        };
        demo.reload(store);
        demo
    }

    fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        // The sequencer starts paused. A slave stays so until its master starts.
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, store: &mut ObjShelf<B>) -> Vec<Instruction> {
        self.catch_up(store);
        if self.quit && !self.key_unsaved {
            context.quit();
            return vec![];
        }
        self.playing.play_step(context.get_step())
    }

    fn handle_input(
        &mut self,
        _input_id: usize,
        input: MidiMessage,
        _context: &Context,
        store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        self.catch_up(store);
        let midi_message = match input {
            MidiMessage::NoteOn { channel, note } => MidiMessage::NoteOn {
                channel,
                note: note.transpose(3),
            },
            MidiMessage::NoteOff { channel, note } => MidiMessage::NoteOff {
                channel,
                note: note.transpose(3),
            },
            MidiMessage::CC {
                controller, value, ..
            } if value > 0 => {
                match controller {
                    CC_KEY_UP => self.key_up(store),
                    CC_RELOAD => self.reload(store),
                    CC_RANDOM_KEY => self.random_key(store),
                    CC_QUIT => self.quit = true,
                    _ => {}
                }
                return vec![];
            }
            _ => return vec![],
        };
        vec![Instruction::MidiMessage { midi_message }]
    }

    fn screen(&self, context: &Context) -> String {
        let mode = match mseq_rt::mode() {
            Mode::Master => "Master",
            Mode::Slave => "Slave",
        };
        let bpm = context
            .get_bpm()
            .map_or_else(|| "---".into(), |bpm| format!("{bpm}"));
        let beat = context.get_step() / TICKS_PER_BEAT;
        let state = if context.is_paused() {
            "Paused"
        } else {
            "Playing"
        };
        format!(
            "mseq demo  {mode}\n{bpm} BPM\nBeat {beat}\nKey {}  {state}",
            self.playing_key
        )
    }
}

impl Demo {
    /// Reads the track and the key from the store, into what plays: now, or once the store can.
    fn reload<B: Backend>(&mut self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        self.reload_wanted = true;
        self.catch_up(store);
        if self.reload_wanted {
            debug!("Store busy: reloading once it is free");
        }
    }

    /// Does what the store was too busy for: saves the key, then reloads.
    fn catch_up<B: Backend>(&mut self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        if self.key_unsaved {
            let key = self.playing_key;
            match objshelf::with_mut(store, &self.key, |stored| *stored = key) {
                Ok(Some(())) => {
                    debug!("Key {key} saved at the next flush");
                    self.key_unsaved = false;
                    mseq_rt::flush();
                }
                // A flush is writing it: next time.
                Ok(None) => return,
                Err(e) => {
                    error!("Store: key {key} not saved: {e:?}");
                    self.key_unsaved = false;
                }
            }
        }
        if self.reload_wanted {
            let track = objshelf::with(store, &self.track, DeteTrack::clone);
            let key = objshelf::with(store, &self.key, |key| *key);
            match (track, key) {
                (Ok(Some(mut track)), Ok(Some(key))) => {
                    track.transpose(Some(key));
                    info!("Playing {} in {key}", track.get_name());
                    self.playing = track;
                    self.playing_key = key;
                    self.reload_wanted = false;
                }
                (Err(e), _) | (_, Err(e)) => {
                    error!("Store: nothing reloaded: {e:?}");
                    self.reload_wanted = false;
                }
                // A flush is writing one of them: next time.
                _ => {}
            }
        }
    }

    /// Moves the key up a semitone, and saves it.
    fn key_up<B: Backend>(&mut self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        self.change_key(store, 1);
    }

    /// Moves the key to another one, at random, and saves it.
    fn random_key<B: Backend>(&mut self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        let semitones = 1 + next_random(&mut self.random) % 11;
        self.change_key(store, semitones as u8);
    }

    /// Moves the key up `semitones`, less than an octave: it plays at once, and is saved now or
    /// once the store can take it.
    fn change_key<B: Backend>(&mut self, store: &mut ObjShelf<B>, semitones: u8)
    where
        B::Error: Debug,
    {
        let key = Note::from((u8::from(self.playing_key) + semitones) % 12);
        self.playing.transpose(Some(key));
        self.playing_key = key;
        info!("Key {key}");
        self.key_unsaved = true;
        self.catch_up(store);
        if self.key_unsaved {
            debug!("Store busy: key {key} saved once it is free");
        }
    }
}

/// The handle of the object `name` in the store, inserted with `default` if it is not there.
///
/// Panics if the store can't give it: an object of another type under that name, or a failing
/// flash.
fn stored<T: Storable, B: Backend>(
    store: &mut ObjShelf<B>,
    name: &str,
    default: impl FnOnce() -> T,
) -> Handle<T>
where
    B::Error: Debug,
{
    match objshelf::get_or_insert_with(store, name, default) {
        Ok(Some(handle)) => handle,
        // Only while a flush runs, or once the cache is full of changes: neither before the app
        // is built.
        Ok(None) => panic!("Store: no room for {name}"),
        Err(e) => panic!("Store: {name}: {e:?}"),
    }
}

/// The next number of a SplitMix64 generator: small, and fine with any seed, 0 included.
fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The track a blank store starts with: an arpeggio of C major 7, a beat a note, on channel 1.
fn default_track() -> DeteTrack {
    let notes = [Note::C, Note::E, Note::G, Note::B]
        .into_iter()
        .zip(0..)
        .map(|(note, beat)| {
            let midi_note = MidiNote::new(note, 4, 100);
            (midi_note, beat * TICKS_PER_BEAT, TICKS_PER_BEAT / 2)
        })
        .collect();
    DeteTrack::new(4 * TICKS_PER_BEAT, notes, Note::C, 1, "demo")
}
