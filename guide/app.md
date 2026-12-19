# An app

An app is a type that implements the trait [`App`]. The mseq_rt engine runs it, on the board or on
your computer. It creates the app at startup, then calls its methods each time something happens,
such as a clock step or an incoming MIDI message. Here is a whole app, which plays a note on each
beat:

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

## In the code

- **[`Context`]** holds the sequencer's state, such as the current step and the tempo, and starts
  and stops it. See [Time and notes](time).
- **[`Instruction`]** is something the app sends out, such as a note or a control change. See
  [Time and notes](time).
- **The store**, `ObjShelf<B>`, keeps the app's data, such as its patterns and settings, when the
  power is off. See [The store](store).

## The methods

| Method | Called | What it does |
|---|---|---|
| `new` | Once, at startup | Builds the app: it can read the store already |
| `init` | Once, right after | Sets the tempo, and starts the sequencer |
| `update` | On each step, `TICKS_PER_BEAT` (24) a beat | Returns what plays on this step |
| `handle_input` | On each MIDI message received | Reacts to notes and knobs |
| `context_changed` | Only in slave mode, after `init` and each time the master starts, stops or continues, or its clock stops | Updates what depends on the tempo, or on whether the sequencer plays |
| `screen` | Often | Writes the text on the screen |

`new`, `init` and `update` are required. The others do nothing by default.

## Two rules

- **Keep each call short.** While a method runs, the clock waits, so a slow method makes the next
  notes late. Do the slow work once, in `new`, such as reading the store or building tracks. Then
  `update` and `screen` only look up what `new` prepared.
- **No standard library on the board.** The board has no operating system, so the app is written
  with `#![no_std]`. `String`, `Vec` and `format!` still work, from the `alloc` crate, but files,
  threads and `println!` don't. The template sets this up for you. To print messages while you
  debug, use the `log` crate, as [The screen and the log](screen) shows.

`B` is the store's backend: the NOR flash on the board, a folder on your computer. Write the app
for any `B`, as above, and the same code runs on both.

**API:** [`App`], [`Context`], [`Instruction`].

[`App`]: https://docs.rs/mseq_rt/latest/mseq_rt/trait.App.html
[`Context`]: https://docs.rs/mseq_core/latest/mseq_core/struct.Context.html
[`Instruction`]: https://docs.rs/mseq_core/latest/mseq_core/enum.Instruction.html
