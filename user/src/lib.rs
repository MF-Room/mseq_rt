//! The app the kernel runs. This one is a demo of what the kernel calls in it: replace it with your
//! own, keeping [`App::new`], [`App::shelf`], [`App::view`], [`View::draw`] and the
//! [`Conductor`] implementation.
//!
//! It plays a track from the board's store, in a key also kept there:
//!
//! - CC 20 moves the key up a semitone and saves it, so the next boot plays in that key.
//! - CC 21 reads the track and the key from the store again.
//! - CC 108 quits.
//!
//! Notes from either input are sent on a minor third up, even while paused.

#![no_std]

extern crate alloc;

use alloc::{format, vec, vec::Vec};
use core::{convert::Infallible, fmt::Debug};

use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use log::{error, info, warn};
use mseq_core::{Conductor, Context, DeteTrack, Instruction, MidiMessage, MidiNote, Note, Track};
use objshelf::{Handle, ObjShelf, Storable, backend::Backend};

/// The names of the objects in the store.
const TRACK: &str = "demo/track";
const KEY: &str = "demo/key";

const CC_KEY_UP: u8 = 20;
const CC_RELOAD: u8 = 21;
const CC_QUIT: u8 = 108;

/// The conductor, and the store it reads its track from: generic over the store's backend, so
/// that it runs on the board's NOR flash and on a desktop's file system alike.
pub struct App<B: Backend> {
    shelf: ObjShelf<B>,
    flush: fn(),
    is_master: bool,
    track: Handle<DeteTrack>,
    key: Handle<Note>,
    /// What plays: the stored track, transposed to the stored key.
    playing: DeteTrack,
    playing_key: Note,
    /// Asked for in `handle_input`, which can't change the context: done by the next `update`.
    quit: bool,
}

impl<B: Backend> App<B>
where
    B::Error: Debug,
{
    /// Builds the app on its store.
    ///
    /// - `shelf`: the store, mounted. The app reads it when it likes: here at boot, and again on
    ///   CC 21.
    /// - `flush`: has the store's changes written, later, by a task of the kernel. objshelf calls
    ///   it too, when the changes fill its cache.
    /// - `is_master`: whether the sequencer makes its own clock, or follows MIDI IN 1's.
    /// - `seed`: random, from the hardware. The demo plays nothing random.
    pub fn new(mut shelf: ObjShelf<B>, flush: fn(), is_master: bool, _seed: u64) -> Self {
        // On a blank store, the defaults are inserted, and the flush writes them: the next boot
        // reads them back.
        let track = stored(&mut shelf, TRACK, default_track);
        let key = stored(&mut shelf, KEY, || Note::C);
        flush();
        let mut app = Self {
            shelf,
            flush,
            is_master,
            track,
            key,
            playing: DeteTrack::default(),
            playing_key: Note::C,
            quit: false,
        };
        app.reload();
        app
    }

    /// The store, for the kernel's flush.
    pub fn shelf(&mut self) -> &mut ObjShelf<B> {
        &mut self.shelf
    }

    /// What the screen shows. Taken under the sequencer's lock, so it only copies a few values.
    pub fn view(&self, context: &Context) -> View {
        View {
            is_master: self.is_master,
            bpm: context.get_bpm(),
            beat: context.get_step() / 24,
            paused: context.is_paused(),
            key: self.playing_key,
        }
    }

    /// Reads the track and the key from the store, into what plays.
    fn reload(&mut self) {
        let track = objshelf::with(&mut self.shelf, &self.track, DeteTrack::clone);
        let key = objshelf::with(&mut self.shelf, &self.key, |key| *key);
        match (track, key) {
            (Ok(Some(mut track)), Ok(Some(key))) => {
                track.transpose(Some(key));
                info!("Playing {} in {key}", track.get_name());
                self.playing = track;
                self.playing_key = key;
            }
            (Err(e), _) | (_, Err(e)) => error!("Store: {e:?}"),
            // A flush is writing one of them: they are back once it is done.
            _ => warn!("Store busy: nothing reloaded"),
        }
    }

    /// Moves the key up a semitone, and saves it.
    fn key_up(&mut self) {
        let key = objshelf::with_mut(&mut self.shelf, &self.key, |key| {
            *key = Note::from((u8::from(*key) + 1) % 12);
            *key
        });
        match key {
            Ok(Some(key)) => {
                self.playing.transpose(Some(key));
                self.playing_key = key;
                info!("Key {key}, saved at the next flush");
                (self.flush)();
            }
            Ok(None) => warn!("Store busy: key not changed"),
            Err(e) => error!("Store: {e:?}"),
        }
    }
}

impl<B: Backend> Conductor for App<B>
where
    B::Error: Debug,
{
    fn init(&mut self, context: &mut Context) -> Vec<Instruction> {
        // The sequencer starts paused. A slave stays so until its master starts.
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context) -> Vec<Instruction> {
        if self.quit {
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
    ) -> Vec<Instruction> {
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
                    CC_KEY_UP => self.key_up(),
                    CC_RELOAD => self.reload(),
                    CC_QUIT => self.quit = true,
                    _ => {}
                }
                return vec![];
            }
            _ => return vec![],
        };
        vec![Instruction::MidiMessage { midi_message }]
    }
}

/// What the screen shows.
#[derive(Clone, PartialEq)]
pub struct View {
    is_master: bool,
    bpm: Option<u8>,
    beat: u32,
    paused: bool,
    key: Note,
}

impl View {
    /// Draws the view on the screen's 128 × 64 canvas, cleared beforehand. Runs outside of any
    /// lock.
    pub fn draw(&self, canvas: &mut impl DrawTarget<Color = BinaryColor, Error = Infallible>) {
        let mode = if self.is_master { "Master" } else { "Slave" };
        let bpm = self
            .bpm
            .map_or_else(|| "---".into(), |bpm| format!("{bpm}"));
        let state = if self.paused { "Paused" } else { "Playing" };
        let lines = [
            format!("mseq demo  {mode}"),
            format!("{bpm} BPM"),
            format!("Beat {}", self.beat),
            format!("Key {}  {state}", self.key),
        ];
        let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
        for (row, line) in (0..).zip(&lines) {
            let Ok(_) = Text::with_baseline(line, Point::new(0, 12 * row), style, Baseline::Top)
                .draw(canvas);
        }
    }
}

/// The handle of the object `name` in the store, inserted with `default` if it is not there.
///
/// Panics if the store can't give it: an object of another type under that name, or a failing
/// flash.
fn stored<T: Storable, B: Backend>(
    shelf: &mut ObjShelf<B>,
    name: &str,
    default: impl FnOnce() -> T,
) -> Handle<T>
where
    B::Error: Debug,
{
    match objshelf::get_or_insert_with(shelf, name, default) {
        Ok(Some(handle)) => handle,
        // Only while a flush runs, or once the cache is full of changes: neither at boot.
        Ok(None) => panic!("Store: no room for {name}"),
        Err(e) => panic!("Store: {name}: {e:?}"),
    }
}

/// The track a blank store starts with: an arpeggio of C major 7, a beat a note, on channel 1.
fn default_track() -> DeteTrack {
    let notes = [Note::C, Note::E, Note::G, Note::B]
        .into_iter()
        .zip(0..)
        .map(|(note, beat)| (MidiNote::new(note, 4, 100), beat * 24, 12))
        .collect();
    DeteTrack::new(96, notes, Note::C, 1, "demo")
}
