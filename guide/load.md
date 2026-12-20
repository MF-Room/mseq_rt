# Loading the store

`load/` fills the store from your files. You write it, as you write the app, but it runs on your
computer only. So it can use std and any crate, and none of it goes into the firmware.

The template calls its two functions, in `load/mod.rs`. Keep their names and arguments.

| Function | Called by | What it does |
|---|---|---|
| `read` | `cargo run`, `cargo load` | Reads the files of `res/` into objects |
| `dump` | `cargo dump` | Writes into `res/` what the app made |

## Reading the files

`cargo run` and `cargo load` call `read`, then write its objects into the store, on your computer
for `cargo run` and on the board for `cargo load`. Each of them empties the store first.

`objects.insert(name, value)` adds an object. `objects.add_files` adds one per file of a folder,
named after the file. Here each file of `res/patterns/`, such as `bass.toml`, is a pattern:

```toml
notes = [36, 0, 48, 0, 43, 0, 0, 0]
```

The patterns' type is the app's, in `app/`, since the app reads them back as that type. `read`
uses it too:

```rust
use std::error::Error;
use std::fs;
use std::path::Path;

use get_size2::GetSize;
use mseq_rt::project::Objects;
use serde::{Deserialize, Serialize};

/// In `app/`: a MIDI note per sixteenth note, 0 for a rest.
#[derive(Clone, Serialize, Deserialize, GetSize)]
pub struct Pattern {
    pub notes: Vec<u8>,
}

/// In `load/`.
pub fn read(res: &Path, objects: &mut Objects) -> Result<(), Box<dyn Error>> {
    // res/patterns/bass.toml is stored as patterns/bass, and so on.
    objects.add_files(&res.join("patterns"), "toml", "patterns/", |path, _name| {
        Ok(toml::from_str::<Pattern>(&fs::read_to_string(path)?)?)
    })?;
    Ok(())
}
```

The closure gets the file's path and its name, so a file can be in any format, read with any
crate. [Tracks](tracks) reads tracks from CSV files the same way.

## Keeping what the app made

What the app saves while it runs, such as a recorded pattern, goes at the next load. `cargo dump`
keeps it. It reads the board's store, or your computer's with `cargo dump --desktop`, and calls
`dump`, which writes it into `res/`:

```rust
# use get_size2::GetSize;
# use serde::{Deserialize, Serialize};
# #[derive(Clone, Serialize, Deserialize, GetSize)]
# pub struct Pattern {
#     pub notes: Vec<u8>,
# }
use std::error::Error;
use std::path::Path;

use mseq_rt::project::Stored;

/// In `load/`.
pub fn dump(stored: &mut Stored, res: &Path) -> Result<(), Box<dyn Error>> {
    // patterns/rec1 is written as res/patterns/rec1.toml, which `read` reads at the next load.
    stored.write_new_files("patterns/", &res.join("patterns"), "toml", |pattern: &Pattern| {
        Ok(toml::to_string(pattern)?)
    })
}
```

- **Never over a file:** `write_new_files` writes only the objects with no file yet. Your files
  stay as they are, with their comments.
- **Before changing a type:** `cargo dump` reads the store with your current types. Run it before
  you change one.
- **Other objects:** `stored.list()` gives the names of the objects, and `stored.read::<T>(name)`
  one of them.

The template's `tests/record.rs` tests both, with `Objects::write_sim` and `read_sim` in place of
`cargo load` and `cargo dump`.

**API:** [`Objects`], [`Stored`], [`read_sim`], [toml].

[`Objects`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/struct.Objects.html
[`Stored`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/struct.Stored.html
[`read_sim`]: https://docs.rs/mseq_rt/latest/mseq_rt/project/fn.read_sim.html
[toml]: https://docs.rs/toml
