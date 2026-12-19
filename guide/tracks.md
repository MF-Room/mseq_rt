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
- **Change tracks on the next bar:** if a button changes the track at once, the change falls in
  the middle of a bar. To wait for the next bar, `handle_input` only keeps the track picked. Then
  `update` changes to it when a bar starts, on the steps where `step % (4 * TICKS_PER_BEAT) == 0`.
- **Your own track:** implement `Track` on your own type, with its own `play_step`, and call it from
  `update` as above.

## Tracks from files

[mseq_tracks] builds `DeteTrack`s from files, on your computer: in the template, in `load/`, which then
writes them into the board's store. A `DeteTrack` can be stored as it is (see
[The store](store)), and the app reads it in `new`.

| Module | Builds a `DeteTrack` from |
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
