# The store

The store keeps the app's data: its patterns, its settings, what it records. On the board it is
the NOR flash, 2 MiB, which keeps it with the power off. On your computer it is a folder of the same
size, `target/store` in the template.

It holds objects, each under a name of up to 64 bytes. An object is any type that derives
`Serialize` and `Deserialize` (serde) and `GetSize` (get-size2), or mseq_core's
[`DeteTrack`](tracks), of up to 32 KiB. It is read back with the type it was written with.

## Where objects come from

In the template, the objects in the store are created at build time. The chapter
[Loading the store](load) shows how to load yours into the store, during the build.

The app can also create objects at runtime, such as its settings or a recorded pattern, with
`objshelf::insert`. The next section shows how.

## Reading and writing from the app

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

Each returns a `Result`, an error if the object is missing or of another type. **`Ok(None)` means
the store is busy**, while a flush writes it. Try again at a later step. In the app's `new`, nothing
is busy yet.

**To make sure a change is written, call `mseq_rt::flush()` after it.** The store keeps changes in
RAM and doesn't write them right away, since writing the flash is slow. A flush writes them, in the
background, a few milliseconds later. Until then, a change is lost if the power goes off.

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

/// The object `settings`, with the derives that the store needs.
#[derive(Clone, Default, Serialize, Deserialize, GetSize)]
pub struct Settings {
    pub pattern: u8,
}

pub struct Keeper {
    /// The handle on `settings`, taken once, in `new`.
    settings: Handle<Settings>,
    /// The pattern chosen.
    pattern: u8,
    /// Whether the pattern still waits to be saved, after the store was busy.
    unsaved: bool,
}

// `Debug` on the store's errors, for `expect` and `error!`.
impl<B: Backend> App<B> for Keeper
where
    B::Error: Debug,
{
    fn new(store: &mut ObjShelf<B>) -> Self {
        // A handle on `settings`. On the first run, it is added with Settings::default().
        let settings = objshelf::get_or_insert_with(store, "settings", Settings::default)
            .expect("settings of another type: load the store again")
            .expect("never busy in `new`");
        // The saved pattern, read through the handle.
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
        // If the store was busy at the last save, try again.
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
        // CC 20 picks the pattern, and saves it.
        if let MidiMessage::CC { controller: 20, value, .. } = input {
            self.pattern = value;
            self.save(store);
        }
        vec![]
    }
}

impl Keeper {
    /// Changes `settings` in RAM, then asks for a flush to write it.
    fn save<B: Backend>(&mut self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        let pattern = self.pattern;
        match objshelf::with_mut(store, &self.settings, |s| s.pattern = pattern) {
            Ok(Some(())) => {
                self.unsaved = false;
                // Writes the change to the flash, in the background.
                mseq_rt::flush();
            }
            // Busy: try again on the next step.
            Ok(None) => self.unsaved = true,
            // A missing object, or one of another type.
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
