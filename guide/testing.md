# Testing

`mseq_rt::sim::Sim` runs the app as the board does, in a test, with no MIDI port and no clock:

| Call | What it does |
|---|---|
| `Sim::boot(&flash, options)` | Boots the app with its store on `flash`: `new`, `init`, and step 0 prepared |
| `sim.ticks(n)` | Plays `n` steps |
| `sim.input(0, message)` | A message on MIDI IN (`1` for MIDI SYNC, `2` for USB MIDI) |
| `sim.take_sent()` | What went out since the last call, each message with its step |
| `sim.screen()` | The screen's lines, as the board shows them |
| `sim.finish()` | Ends the run, and writes the store |

A bar takes microseconds, so a test can play every pattern, and every knob at both ends of its
range.

## Example

An app that plays a note on each beat, at the velocity of CC 1, which it keeps in the store. The
test turns the knob, then boots the app again on the same flash, as after a power cycle:

```rust
use core::fmt::Debug;

use mseq_rt::App;
use mseq_rt::mseq_core::{Context, Instruction, MidiMessage, MidiNote, Note, TICKS_PER_BEAT};
use mseq_rt::objshelf::{self, Handle, ObjShelf, backend::Backend};
use mseq_rt::sim::{Options, RamFlash, Sent, Sim};

struct MyApp {
    stored: Handle<u8>,
    velocity: u8,
}

impl<B: Backend> App<B> for MyApp
where
    B::Error: Debug,
{
    fn new(store: &mut ObjShelf<B>) -> Self {
        let stored = objshelf::get_or_insert_with(store, "velocity", || 100).unwrap().unwrap();
        let velocity = objshelf::with(store, &stored, |v| *v).unwrap().unwrap();
        MyApp { stored, velocity }
    }

    fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        if context.get_step() % TICKS_PER_BEAT != 0 {
            return vec![];
        }
        let midi_note = MidiNote::new(Note::C, 4, self.velocity);
        vec![Instruction::PlayNote { midi_note, len: TICKS_PER_BEAT / 2, channel_id: 1 }]
    }

    fn handle_input(
        &mut self,
        _: usize,
        input: MidiMessage,
        _: &Context,
        store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        if let MidiMessage::CC { controller: 1, value, .. } = input {
            self.velocity = value.max(1);
            let velocity = self.velocity;
            if let Ok(Some(())) = objshelf::with_mut(store, &self.stored, |v| *v = velocity) {
                mseq_rt::flush();
            }
        }
        vec![]
    }
}

/// The notes in `sent`: their step and velocity.
fn notes(sent: Vec<Sent>) -> Vec<(u32, u8)> {
    sent.into_iter()
        .filter_map(|Sent { step, message }| match message {
            MidiMessage::NoteOn { note, .. } => Some((step, note.vel)),
            _ => None,
        })
        .collect()
}

// The first boot, on an empty flash.
let flash = RamFlash::new();
let mut sim = Sim::<MyApp>::boot(&flash, Options::default()).unwrap();
sim.ticks(48);
sim.input(0, MidiMessage::CC { channel: 1, controller: 1, value: 40 });
sim.ticks(48);
// Step 48 was prepared before the knob turned: the new velocity plays from step 72.
assert_eq!(notes(sim.take_sent()), [(0, 100), (24, 100), (48, 100), (72, 40)]);
sim.finish().unwrap();

// The next boot keeps the velocity.
let mut sim = Sim::<MyApp>::boot(&flash, Options::default()).unwrap();
sim.ticks(1);
assert_eq!(notes(sim.take_sent()), [(0, 40)]);
sim.finish().unwrap();
```

In the template, put your tests in the `tests/` folder, in as many files as you like.

To test the app with the objects of `res/` in its store, `load_sim` does what `cargo load` does, in
the sim. It runs the `read` of your `load/`, and writes the objects into the flash, on which the app
then boots:

```rust
# use mseq_rt::App;
# use mseq_rt::mseq_core::{Context, Instruction};
# use mseq_rt::objshelf::{ObjShelf, backend::Backend};
# struct MyApp;
# impl<B: Backend> App<B> for MyApp {
#     fn new(_: &mut ObjShelf<B>) -> Self {
#         MyApp
#     }
#     fn init(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
#         vec![]
#     }
#     fn update(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
#         vec![]
#     }
# }
# mod load {
#     use std::error::Error;
#     use std::path::Path;
#     use mseq_rt::project::Objects;
#     pub fn read(_: &Path, objects: &mut Objects) -> Result<(), Box<dyn Error>> {
#         objects.insert("patterns/bass", 9u32)
#     }
# }
use std::path::Path;

use mseq_rt::project::load_sim;
use mseq_rt::sim::{Options, RamFlash, Sim};

let res = Path::new(env!("CARGO_MANIFEST_DIR")).join("res");
let flash = RamFlash::new();
load_sim(&flash, &res, load::read).unwrap();
let mut sim = Sim::<MyApp>::boot(&flash, Options::default()).unwrap();
```

The template's `tests/record.rs` tests its example app with the objects of `res/`, and checks with
`read_sim` what `cargo dump` would write.

## What else to test

- **Slave mode:** `Options { mode: Mode::Slave, ..Options::default() }`. Then
  `sim.input(1, MidiMessage::Start)` starts the app, as a master on MIDI SYNC would, and each tick
  is a clock from it.
- **The screen:** `sim.screen()` gives its lines, cut as the board cuts them.
- **What fits the board:** `make test` also checks that `res/` fits the board's store, and that the
  app's heap stays under half of the board's.

`make check`, in the template, runs all the tests, as CI does.

**API:** [`sim`], [`Sim`], [`RamFlash`], [`load_sim`], [`read_sim`], [`HeapMeter`].

[`sim`]: https://docs.rs/mseq_rt/latest/mseq_rt/sim/index.html
[`Sim`]: https://docs.rs/mseq_rt/latest/mseq_rt/sim/struct.Sim.html
[`RamFlash`]: https://docs.rs/mseq_rt/latest/mseq_rt/sim/struct.RamFlash.html
[`load_sim`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/fn.load_sim.html
[`read_sim`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/fn.read_sim.html
[`HeapMeter`]: https://docs.rs/mseq_rt/latest/mseq_rt/sim/struct.HeapMeter.html
