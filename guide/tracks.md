# Tracks

A track is a loop of notes. mseq_core's [`DeteTrack`] plays one: you give it its length, its notes
and its MIDI channel, and on each step it returns the instructions of that step.

```rust
use mseq_rt::mseq_core::{DeteTrack, MidiNote, Note, Track};

// A bar of bass on channel 2: C on each beat, and a D-sharp on the last sixteenth note.
// Each note is (note, the step it starts on, its length in steps).
let notes = vec![
    (MidiNote::new(Note::C, 2, 100), 0, 12),
    (MidiNote::new(Note::C, 2, 100), 24, 12),
    (MidiNote::new(Note::C, 2, 100), 48, 12),
    (MidiNote::new(Note::C, 2, 100), 72, 12),
    (MidiNote::new(Note::DS, 2, 110), 90, 6),
];
let mut bass = DeteTrack::new(96, notes, Note::C, 2, "bass");

// In `update`: the notes of the step. The track loops, so any step works.
let instructions = bass.play_step(96 + 24);
assert_eq!(instructions.len(), 1);
```

- **Transpose:** `bass.transpose(Some(Note::F))` moves the track from its root, `Note::C` above, to
  F. `transpose(None)` takes it back.
- **Switch on the bar:** to change tracks on the next bar rather than at once, keep the choice and
  apply it in `update` when `step % 96 == 0`.
- **Your own track:** implement the [`Track`] trait, whose `play_step` returns the instructions of a
  step, for anything that isn't a fixed loop: a random walk, a Euclidean rhythm.

## Tracks from files

[mseq_tracks] builds tracks from files, on your computer: in the template, in `load/`, which then
writes them into the board's store. A `DeteTrack` can be stored as it is (see
[The store](store)), and the app reads it in `new`.

| Module | Builds a track from |
|---|---|
| `acid` | a TB-303 style line: a note, a velocity and a tie or rest for each sixteenth note |
| `arp` | an arpeggio: notes and a time division |
| `div` | clock divisions: a note on every n steps |
| `midi` | a MIDI file |

The template's `load/mod.rs` reads the acid lines of `res/acid/` this way.

**API:** [`DeteTrack`], [`Track`], [mseq_tracks].

[`DeteTrack`]: https://docs.rs/mseq_core/latest/mseq_core/struct.DeteTrack.html
[`Track`]: https://docs.rs/mseq_core/latest/mseq_core/trait.Track.html
[mseq_tracks]: https://docs.rs/mseq_tracks
