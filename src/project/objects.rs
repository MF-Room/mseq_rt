//! The objects that `res/` gives the store, of any types, and how they are written into it.

use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;

use mseq_link::Shelf;
use objshelf::backend::Backend;
use objshelf::{self, MAX_NAME_LEN, ObjShelf, Storable};

use crate::desktop::{FsBackend, FsError};
use crate::sim::{RamBackend, RamFlash};

/// Runs `read`, the app's own `load/`, on `res`, and writes its objects into `flash`, the board's
/// NOR flash in the [`sim`](crate::sim), as `cargo load` writes them into the board's.
/// `cargo load`, in a test.
///
/// As with `cargo load`, the store is emptied first. It fails where `cargo load` would, with an
/// error of `read` or of [`Objects::write_sim`]. Boot the app on the flash with
/// [`Sim::boot`](crate::sim::Sim::boot), and read it back with [`read_sim`](super::read_sim).
pub fn load_sim(
    flash: &RamFlash,
    res: &Path,
    read: impl FnOnce(&Path, &mut Objects) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    let mut objects = Objects::default();
    read(res, &mut objects)?;
    objects.write_sim(flash)
}

/// The objects that `res/` gives the store, by name: the app's own `load/` adds them.
#[derive(Default)]
pub struct Objects {
    objects: Vec<(String, Box<dyn Object>)>,
}

impl Objects {
    /// Adds `value`, to be stored as `name`.
    ///
    /// Refused: a name added already, or longer than objshelf's [`MAX_NAME_LEN`] bytes.
    pub fn insert<T: Storable>(
        &mut self,
        name: impl Into<String>,
        value: T,
    ) -> Result<(), Box<dyn Error>> {
        let name = name.into();
        if name.len() > MAX_NAME_LEN {
            return Err(format!("{name}: longer than {MAX_NAME_LEN} bytes").into());
        }
        if self.objects.iter().any(|(added, _)| *added == name) {
            return Err(format!("{name}: added twice").into());
        }
        self.objects.push((name, Box::new(value)));
        Ok(())
    }

    /// Adds an object per file of `dir` ending in `.<extension>`, as `read` reads it from the
    /// file's path and name, without `.<extension>`. It is stored as `<prefix><name>`.
    ///
    /// The files are read by name, in order, and an error names the file. Hidden files are left
    /// out: an editor's, or the `._*` files that macOS writes on shared drives. If there is no
    /// `dir`, there is nothing to add.
    pub fn add_files<T: Storable>(
        &mut self,
        dir: &Path,
        extension: &str,
        prefix: &str,
        mut read: impl FnMut(&Path, &str) -> Result<T, Box<dyn Error>>,
    ) -> Result<(), Box<dyn Error>> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{}: {e}", dir.display()).into()),
        };
        let mut files = Vec::new();
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if name.starts_with('.') || path.extension().is_none_or(|ext| ext != extension) {
                continue;
            }
            files.push((name.to_owned(), path));
        }
        files.sort();
        for (name, path) in files {
            let in_file = |e| format!("{}: {e}", path.display());
            let value = read(&path, &name).map_err(in_file)?;
            self.insert(format!("{prefix}{name}"), value)
                .map_err(in_file)?;
        }
        Ok(())
    }

    /// How many objects there are.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Writes the objects into `flash`, the board's NOR flash in the [`sim`](crate::sim), as
    /// `cargo load` writes them into the board's: in place of all the store holds, each written to
    /// the flash in turn. For a test that `res/` fits the board.
    ///
    /// It fails where `cargo load` would, and the error names the object: one over the store's
    /// RAM budget, [`CACHE_BYTES`](crate::CACHE_BYTES), or one that the flash,
    /// [`STORE_BYTES`](crate::STORE_BYTES), has no room left for.
    pub fn write_sim(self, flash: &RamFlash) -> Result<(), Box<dyn Error>> {
        let mut store = flash.mount().map_err(|e| format!("Store: {e:?}"))?;
        clear(&mut store).map_err(|e| format!("Store: {e:?}"))?;
        for (name, object) in self.objects {
            object
                .insert_sim(&mut store, &name)
                .map_err(|e| format!("{name}: {e:?}"))?;
        }
        store.unmount().map_err(|e| format!("Store: {e:?}"))?;
        Ok(())
    }

    /// Writes the objects into the desktop's store, in place of all it holds.
    pub(crate) fn write_desktop(
        self,
        store: &mut ObjShelf<FsBackend>,
    ) -> Result<(), objshelf::Error<FsError>> {
        clear(store)?;
        for (name, object) in self.objects {
            object.insert_desktop(store, &name)?;
        }
        Ok(())
    }

    /// Writes the objects into the board's store, in place of all it holds.
    pub(crate) fn write_board(self, shelf: &mut Shelf) -> Result<(), mseq_link::Error> {
        for name in shelf.list() {
            shelf.remove(&name)?;
        }
        for (name, object) in self.objects {
            object.insert_board(shelf, &name)?;
        }
        Ok(())
    }
}

/// Removes all the objects of `store`, and writes the removals.
fn clear<B: Backend>(store: &mut ObjShelf<B>) -> Result<(), objshelf::Error<B::Error>> {
    for name in objshelf::list(store) {
        // Neither `get` nor `remove` checks the type: any object goes.
        let handle = objshelf::get::<(), _>(store, &name)?;
        objshelf::remove(store, handle)?;
    }
    objshelf::flush(store)?;
    Ok(())
}

/// Adds `value` to `store` as `name`, and writes it at once, as `cargo load` does: a failed write
/// is this object's, and the cache, with no other change, has room for any object that fits it at
/// all.
fn insert<T: Storable, B: Backend>(
    store: &mut ObjShelf<B>,
    name: &str,
    value: T,
) -> Result<(), objshelf::Error<B::Error>> {
    objshelf::insert(store, name, value)?.expect("a store without changes takes any object");
    objshelf::flush(store)?;
    Ok(())
}

/// An object of any type, as the stores take it.
trait Object {
    /// Adds it to the desktop's store as `name`.
    fn insert_desktop(
        self: Box<Self>,
        store: &mut ObjShelf<FsBackend>,
        name: &str,
    ) -> Result<(), objshelf::Error<FsError>>;

    /// Adds it to the store of the sim's flash as `name`.
    fn insert_sim(
        self: Box<Self>,
        store: &mut ObjShelf<RamBackend>,
        name: &str,
    ) -> Result<(), objshelf::Error<<RamBackend as Backend>::Error>>;

    /// Adds it to the board's store as `name`.
    fn insert_board(self: Box<Self>, shelf: &mut Shelf, name: &str)
    -> Result<(), mseq_link::Error>;
}

impl<T: Storable> Object for T {
    fn insert_desktop(
        self: Box<Self>,
        store: &mut ObjShelf<FsBackend>,
        name: &str,
    ) -> Result<(), objshelf::Error<FsError>> {
        insert(store, name, *self)
    }

    fn insert_sim(
        self: Box<Self>,
        store: &mut ObjShelf<RamBackend>,
        name: &str,
    ) -> Result<(), objshelf::Error<<RamBackend as Backend>::Error>> {
        insert(store, name, *self)
    }

    fn insert_board(
        self: Box<Self>,
        shelf: &mut Shelf,
        name: &str,
    ) -> Result<(), mseq_link::Error> {
        shelf.insert(name, *self)
    }
}
