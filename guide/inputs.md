# Inputs

`handle_input` is the method of the app called for each MIDI message it receives:

```rust
# use mseq_rt::mseq_core::{Context, Instruction, MidiMessage};
# use mseq_rt::objshelf::{ObjShelf, backend::Backend};
# trait App<B: Backend> {
fn handle_input(
    &mut self,
    input_id: usize,
    input: MidiMessage,
    context: &Context,
    store: &mut ObjShelf<B>,
) -> Vec<Instruction>;
# }
```

`input_id` is the input the message came from.

| `input_id` | On the board | On your computer | On your computer, in slave mode |
|---|---|---|---|
| 0 | MIDI IN 1 | `<in>` | `<clock>` |
| 1 | MIDI IN 2 | Not used | `<in>` |

On your computer, `<in>` and `<clock>` are MIDI ports, given by their numbers to
`cargo run -- <out> <in>`, or to `cargo run -- -s <out> <clock> <in>` in slave mode. `cargo run`
alone lists the ports and asks for them. The section "Master and slave" below explains slave mode.

`input` is the message, a [`MidiMessage`]: `NoteOn`, `NoteOff`, `CC` (a knob or a button), `PC`
or `PitchBend`, each with its channel. `context` can be read but not changed here.

Like `update`, `handle_input` returns instructions. `PlayNote`, `StartNote` and `StopNote` go out
with the next clock, the other instructions as soon as `handle_input` returns.
[Time and notes](time) lists them all.

## Knobs, buttons and notes

```rust
use mseq_rt::App;
use mseq_rt::mseq_core::{Context, Instruction, MidiMessage};
use mseq_rt::objshelf::{ObjShelf, backend::Backend};

/// The number of patterns.
const PATTERNS: usize = 8;

pub struct Controls {
    pattern: usize,
    muted: bool,
}

impl<B: Backend> App<B> for Controls {
    fn new(_: &mut ObjShelf<B>) -> Self {
        Controls { pattern: 0, muted: false }
    }

    fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        // Plays the pattern `self.pattern`, unless `self.muted`.
        vec![]
    }

    fn handle_input(
        &mut self,
        _input_id: usize,
        input: MidiMessage,
        _context: &Context,
        _store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        match input {
            // A knob, CC 20. Its 0 to 127 picks one of the patterns.
            MidiMessage::CC { controller: 20, value, .. } => {
                self.pattern = usize::from(value) * PATTERNS / 128;
                vec![]
            }
            // A button, CC 21. 127 when pressed, 0 when released.
            MidiMessage::CC { controller: 21, value, .. } if value > 0 => {
                self.muted = !self.muted;
                vec![]
            }
            // The notes you play go out as they came in.
            MidiMessage::NoteOn { .. } | MidiMessage::NoteOff { .. } => {
                vec![Instruction::MidiMessage { midi_message: input }]
            }
            _ => vec![],
        }
    }
}
```

- **Releases:** many keyboards release a key with a `NoteOn` of velocity 0, not a `NoteOff`. If
  the app records or holds notes, treat both as a release.
- **When it plays:** in master mode, the next step is already prepared when a message comes in, so
  what the message changes plays from the step after. In slave mode, it plays from the next step.
- **MIDI THRU** on the board copies MIDI IN 1 in hardware: the app doesn't need to pass on what
  comes in for it to reach another device.

## Master and slave

`mseq_rt::mode()` says which one the app runs in, for the whole run:

- **Master:** the app makes its own clock, at the tempo of `context.set_bpm`.
- **Slave:** it follows the clock, Start, Stop and Continue of input 0 (MIDI IN 1 on the board).
  Those don't reach `handle_input`; the other messages of input 0 do. The tempo is the master's:
  `context.get_bpm()` is `None` until a beat has been measured, and again once the clock stops,
  when `context_changed` is called.

On the board, switch SW3 picks the mode, read at boot: MST or SLV. On your computer, `-s` does.
`context.start()` in `init` is right for both: in slave mode, the app then waits for the master's
Start.

## Random choices

`mseq_rt::seed()` gives a random number, new on each run, to seed your app's random generator, as
`Wander` does in [Tracks](tracks). The log shows it at startup. To play a run again, with the same
choices for the same inputs: `MSEQ_SEED=<seed> cargo run` on your computer, or
`MSEQ_SEED=<seed> cargo load`, which builds it into the board's firmware.

**API:** [`MidiMessage`], [`mode`], [`seed`], [`App::handle_input`].

[`MidiMessage`]: https://docs.rs/mseq_core/latest/mseq_core/enum.MidiMessage.html
[`mode`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.mode.html
[`seed`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.seed.html
[`App::handle_input`]: https://docs.rs/mseq_rt/latest/mseq_rt/trait.App.html#method.handle_input
