# MSeq Runtime

[![crates.io](https://img.shields.io/crates/v/mseq_rt.svg)](https://crates.io/crates/mseq_rt)
[![docs.rs](https://img.shields.io/docsrs/mseq_rt)](https://docs.rs/mseq_rt)
[![CI](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml/badge.svg)](https://github.com/MF-Room/mseq_rt/actions/workflows/ci.yml)
[![License: LGPL v2.1](https://img.shields.io/badge/License-LGPL_v2.1-blue.svg)](LICENSE)

Write a MIDI sequencer in Rust once, and play it on your computer or on the
[MSeq board](https://github.com/MF-Room/mseq_pcb).

**[Read the guide](https://mfroom.org/mseq/guide.html)** · [API docs](https://docs.rs/mseq_rt) ·
[App template](https://github.com/MF-Room/mseq_app_template)

## Getting started

1. Start your app from [MSeq App Template](https://github.com/MF-Room/mseq_app_template). Its
   README says what to install, and how to make your own copy.
2. In your copy, `cargo run` plays the app on your computer, and `cargo load` writes it to the
   board.
3. Read [the guide](https://mfroom.org/mseq/guide.html). It writes the app below, then adds MIDI
   inputs, saved patterns, tracks, the screen and tests.

## An app

An app implements one trait, `App`. This one plays a note on each beat, and shows the beat on the
screen:

```rust
use mseq_rt::mseq_core::{Context, Instruction, MidiNote, Note, TICKS_PER_BEAT};
use mseq_rt::objshelf::{ObjShelf, backend::Backend};
use mseq_rt::App;

pub struct Beat;

impl<B: Backend> App<B> for Beat {
    fn new(_store: &mut ObjShelf<B>) -> Self {
        Beat
    }

    fn init(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, _store: &mut ObjShelf<B>) -> Vec<Instruction> {
        if !context.get_step().is_multiple_of(TICKS_PER_BEAT) {
            return vec![];
        }
        let midi_note = MidiNote::new(Note::C, 4, 100);
        vec![Instruction::PlayNote { midi_note, len: TICKS_PER_BEAT / 2, channel_id: 1 }]
    }

    fn screen(&self, context: &Context) -> String {
        format!("Beat {}", context.get_step() / TICKS_PER_BEAT)
    }
}
```

## How it runs

mseq_rt gives the app the same things on both platforms: its MIDI inputs and output, the clock in
master or slave mode, a store for its data, and the screen.

<p align="center">
  <img src="docs/architecture.svg"
       alt="mseq_rt: what an app gets the same on both platforms, and how the desktop and the MSeq board provide it" width="100%">
</p>

## Working on mseq_rt

[`demo/`](demo) is the app mseq_rt's tests run, on the board and in the sim. It doesn't use the
template.

| Command | What it does |
|---|---|
| `make lint` | rustfmt and clippy on mseq_rt, the demo and the tester |
| `make test` | mseq_rt's tests, then the demo's in the sim |
| `make program` | Writes the demo to the board through PC / PWR, with [mseq_link](https://github.com/MF-Room/mseq_link) checked out next to mseq_rt |
| `make rtt` | Flashes the demo with an STLink, then shows its log |
| `make hil` | Plays the demo on the board and on your computer, and checks that both play the same |

`make hil` needs an STLink on the board, and a MIDI output and input wired to its MIDI SYNC and
MIDI OUT. [`src/board/mod.rs`](src/board/mod.rs) documents the board's pins and tasks.

## License

Licensed under the GNU Lesser General Public License, version 2.1 only (`LGPL-2.1-only`). See
[LICENSE](LICENSE).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
mseq_rt by you shall be licensed as LGPL-2.1-only, without any additional terms or conditions.
