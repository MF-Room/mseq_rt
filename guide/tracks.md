# Tracks

A track is a loop of notes. mseq_core's [`DeteTrack`] plays one: you give it its length, its notes
and its MIDI channel, and on each step it returns the instructions of that step.

```rust
use mseq_rt::mseq_core::{DeteTrack, MidiNote, Note, TICKS_PER_BEAT, Track};

// A bar of bass on channel 2: C on each beat, and a D-sharp on the last sixteenth note.
// Each note is (note, the step it starts on, its length in steps).
let beat = TICKS_PER_BEAT;
let notes = vec![
    (MidiNote::new(Note::C, 2, 100), 0, beat / 2),
    (MidiNote::new(Note::C, 2, 100), beat, beat / 2),
    (MidiNote::new(Note::C, 2, 100), 2 * beat, beat / 2),
    (MidiNote::new(Note::C, 2, 100), 3 * beat, beat / 2),
    (MidiNote::new(Note::DS, 2, 110), 4 * beat - beat / 4, beat / 4),
];
let mut bass = DeteTrack::new(4 * beat, notes, Note::C, 2, "bass");

// In `update`: the notes of the step. The track loops, so any step works.
let instructions = bass.play_step(5 * beat);
assert_eq!(instructions.len(), 1);
```

- **Transpose:** `bass.transpose(Some(Note::F))` moves the track from its root, `Note::C` above, to
  F. `transpose(None)` takes it back.
- **Switch on the bar:** to change tracks on the next bar rather than at once, keep the choice and
  apply it in `update` when `step % (4 * TICKS_PER_BEAT) == 0`.
- **Your own track:** implement the [`Track`] trait, whose `play_step` returns the instructions of a
  step, for anything that isn't a fixed loop: a random walk, a Euclidean rhythm.

## Tracks from files

[mseq_tracks] builds tracks from files, on your computer: in the template, in `load/`, which then
writes them into the board's store. A `DeteTrack` can be stored as it is (see
[The store](store)), and the app reads it in `new`.

| Module | Builds a track from |
|---|---|
| `acid` | A TB-303 style line: a note, a velocity and a tie or rest for each sixteenth note |
| `arp` | An arpeggio: notes and a time division |
| `div` | Clock divisions: a note on every n steps |
| `drum` | A drum grid: a velocity for each drum on each step, which gives one track per drum |
| `midi` | A MIDI file |

The template's `load/mod.rs` reads the acid lines of `res/acid/` this way.

**API:** [`DeteTrack`], [`Track`], [mseq_tracks].

[`DeteTrack`]: https://docs.rs/mseq_core/latest/mseq_core/struct.DeteTrack.html
[`Track`]: https://docs.rs/mseq_core/latest/mseq_core/trait.Track.html
[mseq_tracks]: https://docs.rs/mseq_tracks
