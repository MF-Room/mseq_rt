# An app

An app is a type that implements the trait [`App`]. You don't write the code that runs it: at
startup, the board or your computer creates the app, then calls its methods each time something
happens, such as a clock step or an incoming MIDI message. Here is a whole app, which plays a note
on each beat:

```rust
use mseq_rt::App;
use mseq_rt::mseq_core::{Context, Instruction, MidiNote, Note, TICKS_PER_BEAT};
use mseq_rt::objshelf::{ObjShelf, backend::Backend};

pub struct MyApp;

impl<B: Backend> App<B> for MyApp {
    fn new(_store: &mut ObjShelf<B>) -> Self {
        MyApp
    }

    fn init(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
        // The sequencer starts paused: nothing plays until you start it.
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
        // TICKS_PER_BEAT steps a beat, 24: play on the first step of each.
        if context.get_step() % TICKS_PER_BEAT != 0 {
            return vec![];
        }
        let midi_note = MidiNote::new(Note::C, 4, 100);
        vec![Instruction::PlayNote { midi_note, len: TICKS_PER_BEAT / 2, channel_id: 1 }]
    }
}
```

The template's app has the same name, in `app/lib.rs`: replace its code with yours, and keep the
name.

## The methods

| Method | Called | What it does |
|---|---|---|
| `new` | once, at startup | builds the app: it can read the store already |
| `init` | once, right after | sets the tempo, and starts the sequencer |
| `update` | on each step, `TICKS_PER_BEAT` (24) a beat | returns what plays on this step |
| `handle_input` | on each MIDI message received | reacts to notes and knobs |
| `context_changed` | in slave mode only: after `init`, then each time the master starts, stops or continues, or its clock stops | updates what depends on the tempo, or on whether the sequencer plays: `update` doesn't run while the master's clock is stopped |
| `screen` | often: on the board every 50 ms | returns the text on the screen |

`new`, `init` and `update` are required. The others do nothing by default.

These methods are mseq_core's [`Conductor`] methods, with the store added, plus `screen`.

## Two rules

- **Keep each call short.** The clock waits while a method runs. Do the slow work once, in `new`,
  such as reading the store or building tracks, and keep `update` and `screen` to a few lookups.
- **No std on the board.** The app's library is `#![no_std]`: `String`, `Vec` and `format!` come
  from `alloc`, and files, threads and `println!` don't exist. The template sets this up. To log,
  use the `log` crate: see [The screen and the log](screen).

`B` is the store's backend: the NOR flash on the board, a folder on your computer. Write the app
for any `B`, as above, and the same code runs on both.

**API:** [`App`], [`Context`], [`Instruction`].

[`App`]: https://docs.rs/mseq_rt/latest/mseq_rt/trait.App.html
[`Context`]: https://docs.rs/mseq_core/latest/mseq_core/struct.Context.html
[`Instruction`]: https://docs.rs/mseq_core/latest/mseq_core/enum.Instruction.html
[`Conductor`]: https://docs.rs/mseq_core/latest/mseq_core/trait.Conductor.html
