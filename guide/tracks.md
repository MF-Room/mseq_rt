# Tracks

A track is anything that implements mseq_core's [`Track`] trait. On each step, its `play_step`
returns the instructions of that step. So a track can play anything.

## Implementing the `Track` trait

`Wander` plays a melody chosen at random:

```rust
use mseq_rt::mseq_core::{Instruction, MidiNote, TICKS_PER_BEAT, Track};
use rand::rngs::SmallRng;
use rand::{RngExt, SeedableRng};

/// On each eighth note, a note of the C minor pentatonic scale, at random.
pub struct Wander {
    rng: SmallRng,
}

impl Wander {
    pub fn new() -> Self {
        // Seeded with mseq_rt's random seed, new on each run.
        Wander { rng: SmallRng::seed_from_u64(mseq_rt::seed()) }
    }
}

impl Track for Wander {
    fn play_step(&mut self, step: u32) -> Vec<Instruction> {
        let eighth = TICKS_PER_BEAT / 2;
        if step % eighth != 0 {
            return vec![];
        }
        // C, E-flat, F, G and B-flat, from middle C.
        let scale = [60, 63, 65, 67, 70];
        let note = scale[self.rng.random_range(0..scale.len())];
        vec![Instruction::PlayNote {
            midi_note: MidiNote::from_midi_value(note, 100),
            len: eighth,
            channel_id: 1,
        }]
    }
}
```

`Wander` needs the [rand] crate without std: `rand = { version = "0.10", default-features = false }`.

The app keeps a `Wander`, and plays it from `update` with
`self.wander.play_step(context.get_step())`.

## Loading ready-made `DeteTrack`s from files into the store

The most common track is a deterministic one, a fixed loop of notes, and mseq_core has one ready,
[`DeteTrack`]. You give it its length, its notes and its MIDI channel, and it plays them in a loop.

[mseq_tracks] already builds several kinds of `DeteTrack`, one per module. Each module can load its
kind from a file, with its `load_from_file`:

| Module | Builds a `DeteTrack` from |
|---|---|
| `acid` | A TB-303 style line: a note, a velocity and a tie or rest for each sixteenth note |
| `arp` | An arpeggio: notes and a time division |
| `div` | Clock divisions: a note on every n steps |
| `drum` | A drum grid: a velocity for each drum on each step, which gives one track per drum |
| `midi` | A MIDI file |

In the template, these tracks reach the app in the four steps of [Loading the store](load), as
your other files do. At step 2, `load/` reads them with mseq_tracks.

### Example: an acid line

**Step 1**, `res/acid.csv`: a row per sixteenth note, with its note, octave and velocity. `Note`
plays it, `Tie` holds the note of the row before, and `Rest` plays nothing.

```text
note,octave,vel,timing
C,4,110,Note
C,4,110,Tie
C,5,90,Note
C,4,90,Note
DS,4,110,Note
C,4,90,Rest
G,4,90,Note
AS,4,110,Note
```

**Step 2**, in `load/`: `acid::load_from_file` reads it as a `DeteTrack`, and `read` adds it as
`acid`.

```rust
use std::error::Error;
use std::path::Path;

use mseq_rt::mseq_core::Note;
use mseq_rt::project::Objects;
use mseq_tracks::acid;

pub fn read(res: &Path, objects: &mut Objects) -> Result<(), Box<dyn Error>> {
    // Its root is C, and it plays on MIDI channel 1.
    let line = acid::load_from_file(res.join("acid.csv"), Note::C, 1, "acid")?;
    objects.insert("acid", line)?;
    Ok(())
}
```

Step 3 is the template's, with nothing to write.

**Step 4**, in the app: `read_acid` reads the track back in `new`, and `play_acid` plays it in
`update`.

```rust
use core::fmt::Debug;

use mseq_rt::mseq_core::{Context, DeteTrack, Instruction, Track};
use mseq_rt::objshelf::{self, ObjShelf, backend::Backend};

// Called from `new`. It reads the track `acid` from the store,
// as the chapter "The store" shows.
fn read_acid<B: Backend>(store: &mut ObjShelf<B>) -> DeteTrack
where
    B::Error: Debug,
{
    objshelf::get::<DeteTrack, B>(store, "acid")
        .and_then(|handle| objshelf::with(store, &handle, DeteTrack::clone))
        .expect("a DeteTrack")
        .expect("never busy in `new`")
}

// Called from `update`.
fn play_acid(acid: &mut DeteTrack, context: &Context) -> Vec<Instruction> {
    acid.play_step(context.get_step())
}
```

The template's example does the same with each file of `res/acid/`.

## Creating your own `DeteTrack`s

`DeteTrack::new` builds a `DeteTrack` from its length, its notes and its MIDI channel. Build yours
in `load/`, at step 2 of [Loading the store](load). Steps 3 and 4 then take them to the app, as
they do the ready-made ones.

### Example: a bass line

```rust
use mseq_rt::mseq_core::{DeteTrack, MidiNote, Note, TICKS_PER_BEAT};

// A bar of bass on MIDI channel 2: C, C, G and B-flat, one on each beat.
fn bass() -> DeteTrack {
    let beat = TICKS_PER_BEAT;
    // Each note is (the note, the step it starts on, its length in steps).
    let notes = vec![
        (MidiNote::new(Note::C, 2, 100), 0, beat / 2),
        (MidiNote::new(Note::C, 2, 100), beat, beat / 2),
        (MidiNote::new(Note::G, 2, 100), 2 * beat, beat / 2),
        (MidiNote::new(Note::AS, 2, 100), 3 * beat, beat / 2),
    ];
    // 4 beats long, with C as its root.
    DeteTrack::new(4 * beat, notes, Note::C, 2, "bass")
}
```

In `load/`, `read` adds it with `objects.insert("bass", bass())?`, and the app reads `bass` from the
store as it reads the acid line. `load/` runs on your computer, so the notes can also come from a
file in a format of your own, read with any crate. The app can also call `DeteTrack::new` itself,
in code.

- **Transpose:** `bass.transpose(Some(Note::F))` moves a `DeteTrack` from its root, `Note::C` above,
  to F. `transpose(None)` takes it back.

**API:** [`Track`], [`seed`], [rand], [`DeteTrack`], [mseq_tracks], [`acid::load_from_file`],
[`Objects::insert`], [objshelf].

[`Track`]: https://docs.rs/mseq_core/latest/mseq_core/trait.Track.html
[`seed`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.seed.html
[rand]: https://docs.rs/rand
[`DeteTrack`]: https://docs.rs/mseq_core/latest/mseq_core/struct.DeteTrack.html
[mseq_tracks]: https://docs.rs/mseq_tracks
[`acid::load_from_file`]: https://docs.rs/mseq_tracks/latest/mseq_tracks/acid/fn.load_from_file.html
[`Objects::insert`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/struct.Objects.html#method.insert
[objshelf]: https://docs.rs/objshelf
