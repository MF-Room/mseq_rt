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

`input_id` is the input the message came from. `mseq_rt::input` names them:

| `input_id` | On the board | On your computer |
|---|---|---|
| 0, `MIDI_IN` | MIDI IN | `<in>` |
| 1, `MIDI_SYNC` | MIDI SYNC | `<sync>`, in slave mode |
| 2, `USB_MIDI` | USB MIDI | Not used |

On your computer, `<in>` and `<sync>` are MIDI ports, given by their numbers to
`cargo run -- <out> <in>`, or to `cargo run -- -s <out> <in> <sync>` in slave mode. `cargo run`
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

**Releases:** many keyboards release a key with a `NoteOn` of velocity 0, not a `NoteOff`. If the
app records or holds notes, treat both as a release.

## Master and slave

`mseq_rt::mode()` says which one the app runs in, for the whole run:

- **Master:** the app makes its own clock, at the tempo of `context.set_bpm`.
- **Slave:** the app follows another device's clock, Start, Stop and Continue. These don't reach
  `handle_input`, and those of the other inputs are dropped. On the board, the app follows the
  first input to send them, until 500 ms after its last clock. On your computer, it follows
  `<sync>`. The tempo is the master's. `context.get_bpm()` is `None` until the app has measured
  one beat of the master's clock, and again once that clock stops. `update` isn't called while the
  clock is stopped, so `context_changed` is called instead, to tell the app.

On the board, switch SW3 picks the mode, read at boot: MST or SLV. On your computer, `-s` does.
In master mode, call `context.start()` in `init` to play right away. In slave mode, the app always
waits for the master's Start, and ignores a `context.start()`.

On the board, plug the master into MIDI SYNC. MIDI THRU copies MIDI SYNC, so the master's clock
goes on to the next device. When the clock comes from MIDI IN or USB MIDI, such as a USB keyboard's,
MIDI THRU sends no clock.

## Random choices

`mseq_rt::seed()` gives a random number, new on each run, to seed your app's random generator, as
`Wander` does in [Tracks](tracks). The log shows it at startup. To play a run again, with the same
choices for the same inputs: `MSEQ_SEED=<seed> cargo run` on your computer, or
`MSEQ_SEED=<seed> cargo load`, which builds it into the board's firmware.

**API:** [`MidiMessage`], [`input`], [`mode`], [`seed`], [`App::handle_input`].

[`MidiMessage`]: https://docs.rs/mseq_core/latest/mseq_core/enum.MidiMessage.html
[`input`]: https://docs.rs/mseq_rt/latest/mseq_rt/input/index.html
[`mode`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.mode.html
[`seed`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.seed.html
[`App::handle_input`]: https://docs.rs/mseq_rt/latest/mseq_rt/trait.App.html#method.handle_input
