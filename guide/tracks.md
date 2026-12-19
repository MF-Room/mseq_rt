# Tracks

A track is anything that implements mseq_core's [`Track`] trait. On each step, its `play_step`
returns the instructions of that step. So a track can play anything, such as a random walk or a
Euclidean rhythm.

The most common track is a deterministic one, a fixed loop of notes, and mseq_core has one ready,
[`DeteTrack`]. You give it its length, its notes and its MIDI channel, and it plays them in a loop.

```rust
use mseq_rt::mseq_core::{
    Context, DeteTrack, Instruction, MidiNote, Note, TICKS_PER_BEAT, Track,
};

// A bar of bass on channel 2: C on each beat, and a D-sharp on the last sixteenth note.
fn bass() -> DeteTrack {
    let beat = TICKS_PER_BEAT;
    // Each note is (note, the step it starts on, its length in steps).
    let notes = vec![
        (MidiNote::new(Note::C, 2, 100), 0, beat / 2),
        (MidiNote::new(Note::C, 2, 100), beat, beat / 2),
        (MidiNote::new(Note::C, 2, 100), 2 * beat, beat / 2),
        (MidiNote::new(Note::C, 2, 100), 3 * beat, beat / 2),
        (MidiNote::new(Note::DS, 2, 110), 4 * beat - beat / 4, beat / 4),
    ];
    DeteTrack::new(4 * beat, notes, Note::C, 2, "bass")
}

// Called from `update`. The track loops, so the bar plays again and again.
fn play_bass(bass: &mut DeteTrack, context: &Context) -> Vec<Instruction> {
    bass.play_step(context.get_step())
}
```

- **Transpose:** `bass.transpose(Some(Note::F))` moves the track from its root, `Note::C` above, to
  F. `transpose(None)` takes it back.
- **Your own track:** implement `Track` on your own type, with its own `play_step`, and call it from
  `update` as above.

## Ready-made `DeteTrack`s

[mseq_tracks] already builds several kinds of `DeteTrack`, one per module:

| Module | Builds a `DeteTrack` from |
|---|---|
| `acid` | A TB-303 style line: a note, a velocity and a tie or rest for each sixteenth note |
| `arp` | An arpeggio: notes and a time division |
| `div` | Clock divisions: a note on every n steps |
| `drum` | A drum grid: a velocity for each drum on each step, which gives one track per drum |
| `midi` | A MIDI file |

You write these tracks as files, CSV files or MIDI files, in the template's `res/`. When you run
`cargo run` or `cargo load`, `load/` reads them with mseq_tracks, on your computer, and writes them
into the store, your computer's or the board's. When the app starts, its method `new` reads them
from the store (see [The store](store)). The template does this with the acid lines of `res/acid/`.

Your own `DeteTrack`s go into the store the same way. In `load/`, build them with
`DeteTrack::new`, in code or from your own files, and add each with
`objects.insert(name, track)`.

**API:** [`DeteTrack`], [`Track`], [mseq_tracks], [`Objects::insert`].

[`DeteTrack`]: https://docs.rs/mseq_core/latest/mseq_core/struct.DeteTrack.html
[`Track`]: https://docs.rs/mseq_core/latest/mseq_core/trait.Track.html
[mseq_tracks]: https://docs.rs/mseq_tracks
[`Objects::insert`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/struct.Objects.html#method.insert
