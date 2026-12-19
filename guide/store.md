# The store

The store keeps the app's data: its patterns, its settings, what it records. On the board it is
the NOR flash, 2 MiB, which keeps it with the power off. On your computer it is a folder of the same
size, `target/store` in the template.

It holds objects, each under a name of up to 64 bytes, such as `patterns/bass`: a `/` only groups
names, as a folder does. An object is any type that derives `Serialize` and `Deserialize` (serde)
and `GetSize` (get-size2), or mseq_core's `DeteTrack`, of up to 32 KiB. It is read back with the
type it was written with.

## Where objects come from

In the template, the store is filled from your computer: `load/` reads the files of `res/` into
objects, and `cargo run` or `cargo load` writes them into the store. Each of them empties the store
first, so the store only ever holds objects of the app that reads them. When the app starts, its
method `new` reads them.

What the app writes while it runs, such as a recorded pattern, goes at the next load. `cargo dump`
copies it into `res/` first, as a file like the others: see the template's README.

## Reading and writing

objshelf's functions take the store that each method of the app gets:

| Function | What it does |
|---|---|
| `objshelf::list(store)` | The names of all the objects |
| `objshelf::get::<T, B>(store, name)` | A handle on the object `name`, of type `T` |
| `objshelf::with(store, &handle, \|value\| …)` | Reads the object |
| `objshelf::with_mut(store, &handle, \|value\| …)` | Changes it |
| `objshelf::insert(store, name, value)` | Adds an object |
| `objshelf::get_or_insert_with(store, name, \|\| …)` | A handle, adding the object first if it doesn't exist |
| `mseq_rt::flush()` | Writes the changes to the flash, in the background |

Each returns a `Result`, an error for a missing object or one of another type, and within it an
`Option`: **`Ok(None)` means busy**, while a flush writes the store. Try again at a later step.
In `new`, nothing is busy yet.

Changes stay in RAM until a flush writes them: call `mseq_rt::flush()` after a change, and it is
done in the background, a few milliseconds later.

## Example

An app that keeps its pattern, chosen with CC 20, across a power cycle:

```rust
use core::fmt::Debug;

use get_size2::GetSize;
use log::error;
use mseq_rt::App;
use mseq_rt::mseq_core::{Context, Instruction, MidiMessage};
use mseq_rt::objshelf::{self, Handle, ObjShelf, backend::Backend};
use serde::{Deserialize, Serialize};

/// The object `settings`.
#[derive(Clone, Default, Serialize, Deserialize, GetSize)]
pub struct Settings {
    pub pattern: u8,
}

pub struct Keeper {
    settings: Handle<Settings>,
    pattern: u8,
    /// The pattern isn't saved yet: the store was busy.
    unsaved: bool,
}

impl<B: Backend> App<B> for Keeper
where
    B::Error: Debug,
{
    fn new(store: &mut ObjShelf<B>) -> Self {
        // Added on the first run, with Settings::default().
        let settings = objshelf::get_or_insert_with(store, "settings", Settings::default)
            .expect("settings of another type: load the store again")
            .expect("never busy in `new`");
        let pattern = objshelf::with(store, &settings, |s| s.pattern)
            .expect("settings read")
            .expect("never busy in `new`");
        Keeper { settings, pattern, unsaved: false }
    }

    fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, _: &mut Context, store: &mut ObjShelf<B>) -> Vec<Instruction> {
        if self.unsaved {
            self.save(store);
        }
        vec![]
    }

    fn handle_input(
        &mut self,
        _: usize,
        input: MidiMessage,
        _: &Context,
        store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        if let MidiMessage::CC { controller: 20, value, .. } = input {
            self.pattern = value;
            self.save(store);
        }
        vec![]
    }
}

impl Keeper {
    fn save<B: Backend>(&mut self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        let pattern = self.pattern;
        match objshelf::with_mut(store, &self.settings, |s| s.pattern = pattern) {
            Ok(Some(())) => {
                self.unsaved = false;
                mseq_rt::flush();
            }
            // Busy: try again on the next step.
            Ok(None) => self.unsaved = true,
            Err(e) => error!("Settings not saved: {e:?}"),
        }
    }
}
```

[Testing](testing) shows how to check that it keeps the pattern.

**API:** [objshelf], [`flush`], [`STORE_BYTES`], [`CACHE_BYTES`].

[objshelf]: https://docs.rs/objshelf
[`flush`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.flush.html
[`STORE_BYTES`]: https://docs.rs/mseq_rt/latest/mseq_rt/constant.STORE_BYTES.html
[`CACHE_BYTES`]: https://docs.rs/mseq_rt/latest/mseq_rt/constant.CACHE_BYTES.html
