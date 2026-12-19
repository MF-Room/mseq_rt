# Time and notes

## Steps

Time is counted in steps. A step is one MIDI clock, and a beat has 24 steps, the constant
[`TICKS_PER_BEAT`]. Steps are numbered from 0, when the sequencer starts. In `update`,
`context.get_step()` gives the step about to play.

| Length | Steps |
|---|---|
| A 4/4 bar | `4 * TICKS_PER_BEAT` (= 96) |
| A beat (a quarter note) | `TICKS_PER_BEAT` (= 24) |
| An eighth note | `TICKS_PER_BEAT / 2` (= 12) |
| An eighth-note triplet | `TICKS_PER_BEAT / 3` (= 8) |
| A sixteenth note | `TICKS_PER_BEAT / 4` (= 6) |

For example, sixteenth notes start on steps 0, 6, 12, 18, and so on.

## Start, stop and tempo

The sequencer starts paused. These methods of the `Context` drive it:

| Call | What happens |
|---|---|
| `context.start()` | The steps start again from 0, and a MIDI Start goes out |
| `context.pause()` | The steps stop where they are, and a MIDI Stop goes out |
| `context.resume()` | The steps go on from there, and a MIDI Continue goes out |
| `context.quit()` | The app ends: on the board, until RESET |
| `context.set_bpm(120)` | The tempo, in master mode: 120 by default |
| `context.get_bpm()` | The tempo, or `None` in slave mode until it is measured |

Call `start` in `init`, or later, on a button. In slave mode, the master's Start, Stop and Continue
drive the sequencer instead: see [Inputs](inputs).

## Playing notes

`init`, `update` and `handle_input` each return a list of [`Instruction`]s. Notes go out with the
next clock. The other instructions go out as soon as the method returns.

| Instruction | What goes out | When |
|---|---|---|
| `PlayNote { midi_note, len, channel_id }` | A note on, and its note off `len` steps later | With the next clock |
| `StartNote` and `StopNote` | A note on, and its note off. For a note on the grid whose length isn't known in advance, such as a chord held until the next change | With the next clock |
| `SendCC { channel_id, parameter, value }` | A control change | As soon as the method returns |
| `SendPitchBend { channel_id, value }` | A pitch bend | As soon as the method returns |
| `MidiMessage { midi_message }` | Any message, as it is. For example, a keyboard's notes passed on as they come in, off the grid | As soon as the method returns |
| `StopAllNotes` | A note off for each note playing | As soon as the method returns |

A [`MidiNote`] is a note, an octave and a velocity: `MidiNote::new(Note::C, 4, 100)`, or
`MidiNote::from_midi_value(60, 100)` from its MIDI number. Mind the octaves: octave 0 starts at
MIDI note 0, so middle C, MIDI note 60, is `Note::C` in octave 5. Sharps are `CS`, `DS`, `FS`, `GS`
and `AS`.

Channels go from 1 to 16, velocities from 1 to 127. **A velocity of 0 is a note off** in MIDI: a
note played at 0 is never heard. If a knob scales the velocity, keep it at 1 or more.

While the sequencer is paused, what `update` returns is dropped, and so is what `handle_input`
returns, except `MidiMessage`: the notes you pass on still go out.

## Example

A closed hi-hat, General MIDI note 42 on channel 10, on each sixteenth note, louder on the beat:

```rust
use mseq_rt::mseq_core::{Context, Instruction, MidiNote, TICKS_PER_BEAT};

fn hats(context: &Context) -> Vec<Instruction> {
    let step = context.get_step();
    if step % (TICKS_PER_BEAT / 4) != 0 {
        return vec![];
    }
    let velocity = if step % TICKS_PER_BEAT == 0 { 120 } else { 70 };
    let midi_note = MidiNote::from_midi_value(42, velocity);
    vec![Instruction::PlayNote { midi_note, len: 3, channel_id: 10 }]
}
```

Call it from `update`, and add what it returns to the step's instructions.

**API:** [`TICKS_PER_BEAT`], [`Context`], [`Instruction`], [`MidiNote`], [`Note`].

[`TICKS_PER_BEAT`]: https://docs.rs/mseq_core/latest/mseq_core/constant.TICKS_PER_BEAT.html
[`Context`]: https://docs.rs/mseq_core/latest/mseq_core/struct.Context.html
[`Instruction`]: https://docs.rs/mseq_core/latest/mseq_core/enum.Instruction.html
[`MidiNote`]: https://docs.rs/mseq_core/latest/mseq_core/struct.MidiNote.html
[`Note`]: https://docs.rs/mseq_core/latest/mseq_core/enum.Note.html
