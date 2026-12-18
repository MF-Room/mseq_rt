//! [`Stored`]: a store read back on the PC, for `cargo dump`.

use std::error::Error;
use std::fmt::Debug;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use mseq_link::Shelf;
use objshelf::backend::Backend;
use objshelf::{ObjShelf, Storable};

use crate::desktop::FsBackend;
use crate::sim::{RamBackend, RamFlash};

/// A store, read back on the PC: the board's, the desktop's, or the board's flash in the
/// [`sim`](crate::sim). [`read_board`](super::read_board), [`read_desktop`](super::read_desktop)
/// and [`read_sim`] hand it to the app's own `load/`, which writes into `res/` what the app made
/// and should keep: `cargo dump`.
///
/// Its objects are read as the types of the sources at hand: run it before changing those.
pub struct Stored {
    store: Store,
    /// The files written by [`write_new_files`](Self::write_new_files), in order.
    written: Vec<PathBuf>,
}

/// The store a [`Stored`] reads.
pub(crate) enum Store {
    Board(Shelf),
    Desktop(ObjShelf<FsBackend>),
    Sim(ObjShelf<RamBackend>),
}

impl Stored {
    pub(crate) fn new(store: Store) -> Self {
        Self {
            store,
            written: Vec::new(),
        }
    }

    /// The names of the objects, sorted.
    pub fn list(&mut self) -> Vec<String> {
        let mut names = match &mut self.store {
            Store::Board(shelf) => return shelf.list(),
            Store::Desktop(store) => objshelf::list(store),
            Store::Sim(store) => objshelf::list(store),
        };
        names.sort();
        names
    }

    /// A copy of the object `name`, a `T`. An error names it: one of another type, say.
    pub fn read<T: Storable + Clone>(&mut self, name: &str) -> Result<T, Box<dyn Error>> {
        let value = match &mut self.store {
            Store::Board(shelf) => shelf.read(name).map_err(|e| e.to_string()),
            Store::Desktop(store) => copy(store, name),
            Store::Sim(store) => copy(store, name),
        };
        Ok(value.map_err(|e| format!("{name}: {e}"))?)
    }

    /// Writes a file for each object `<prefix><name>`, a `T`, that has none yet:
    /// `dir/<name>.<extension>`, its contents made by `write`. The reverse of
    /// [`Objects::add_files`](super::Objects::add_files): what the app made, into `res/`.
    ///
    /// It never overwrites a file: one that exists, maybe yours, with its comments, stays as it is.
    /// `dir` is created if needed. A name that `add_files` can't give, empty, with a `/` or a `\`,
    /// or starting with `.`, is left out. An error names the object, or the file.
    pub fn write_new_files<T: Storable + Clone>(
        &mut self,
        prefix: &str,
        dir: &Path,
        extension: &str,
        mut write: impl FnMut(&T) -> Result<String, Box<dyn Error>>,
    ) -> Result<(), Box<dyn Error>> {
        for name in self.list() {
            let Some(file) = name.strip_prefix(prefix) else {
                continue;
            };
            if file.is_empty() || file.contains(['/', '\\']) || file.starts_with('.') {
                continue;
            }
            let path = dir.join(format!("{file}.{extension}"));
            if path.exists() {
                continue;
            }
            let contents = write(&self.read(&name)?).map_err(|e| format!("{name}: {e}"))?;
            let in_file = |e: io::Error| format!("{}: {e}", path.display());
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            // `create_new`: a file made meanwhile stays too.
            match fs::File::create_new(&path) {
                Ok(mut created) => created.write_all(contents.as_bytes()).map_err(in_file)?,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(in_file(e).into()),
            }
            self.written.push(path);
        }
        Ok(())
    }

    /// Unmounts the store, and gives the files written.
    pub(crate) fn unmount(self) -> Result<Vec<PathBuf>, Box<dyn Error>> {
        match self.store {
            Store::Board(shelf) => shelf.unmount()?,
            Store::Desktop(store) => store.unmount().map_err(|e| format!("Store: {e:?}"))?,
            Store::Sim(store) => store.unmount().map_err(|e| format!("Store: {e:?}"))?,
        }
        Ok(self.written)
    }
}

/// Reads the store of `flash`, the board's NOR flash in the [`sim`](crate::sim): hands it to
/// `dump`, the app's own `load/`, and gives the files it wrote with
/// [`write_new_files`](Stored::write_new_files). `cargo dump`, in a test.
pub fn read_sim(
    flash: &RamFlash,
    dump: impl FnOnce(&mut Stored) -> Result<(), Box<dyn Error>>,
) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let store = flash.mount().map_err(|e| format!("Store: {e:?}"))?;
    let mut stored = Stored::new(Store::Sim(store));
    dump(&mut stored)?;
    stored.unmount()
}

/// Prints the files that `cargo dump` wrote.
pub(crate) fn print_written(written: &[PathBuf]) {
    if written.is_empty() {
        println!("No new file.");
    }
    for path in written {
        println!("Wrote {}", path.display());
    }
}

/// A copy of the object `name` of `store`, a `T`.
fn copy<T: Storable + Clone, B: Backend>(store: &mut ObjShelf<B>, name: &str) -> Result<T, String>
where
    B::Error: Debug,
{
    let handle = objshelf::get::<T, B>(store, name).map_err(|e| format!("{e:?}"))?;
    // Busy only while a flush runs, which none does: the store is the PC's.
    objshelf::with(store, &handle, T::clone)
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "busy".into())
}
