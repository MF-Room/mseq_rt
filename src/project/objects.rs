//! The objects that `res/` gives the store, of any types, and how they are written into it.

use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;

use mseq_link::Shelf;
use objshelf::{self, MAX_NAME_LEN, ObjShelf, Storable};

use super::APP;
use crate::desktop::{FsBackend, FsError};

/// The objects that `res/` gives the store, by name: the app's loading, [`Read`](super::Read),
/// adds them.
#[derive(Default)]
pub struct Objects {
    objects: Vec<(String, Box<dyn Object>)>,
}

impl Objects {
    /// Adds `value`, to be stored as `name`.
    ///
    /// Refused: a name added already, longer than objshelf's [`MAX_NAME_LEN`] bytes, or starting
    /// with [`APP`], as the app's own objects do.
    pub fn insert<T: Storable>(
        &mut self,
        name: impl Into<String>,
        value: T,
    ) -> Result<(), Box<dyn Error>> {
        let name = name.into();
        if name.len() > MAX_NAME_LEN {
            return Err(format!("{name}: longer than {MAX_NAME_LEN} bytes").into());
        }
        if name.starts_with(APP) {
            return Err(format!("{name}: the names starting with {APP} are the app's").into());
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

    /// Writes the objects into the desktop's store, in place of all but the app's own.
    pub(crate) fn write_desktop(
        self,
        store: &mut ObjShelf<FsBackend>,
    ) -> Result<(), objshelf::Error<FsError>> {
        for name in objshelf::list(store) {
            if !name.starts_with(APP) {
                // Neither `get` nor `remove` checks the type: any object goes.
                let handle = objshelf::get::<(), _>(store, &name)?;
                objshelf::remove(store, handle)?;
            }
        }
        for (name, object) in self.objects {
            object.insert_desktop(store, &name)?;
        }
        Ok(())
    }

    /// Writes the objects into the board's store, in place of all but the app's own.
    pub(crate) fn write_board(self, shelf: &mut Shelf) -> Result<(), mseq_link::Error> {
        for name in shelf.list() {
            if !name.starts_with(APP) {
                shelf.remove(&name)?;
            }
        }
        for (name, object) in self.objects {
            object.insert_board(shelf, &name)?;
        }
        Ok(())
    }
}

/// An object of any type, as the two stores take it.
trait Object {
    /// Adds it to the desktop's store as `name`.
    fn insert_desktop(
        self: Box<Self>,
        store: &mut ObjShelf<FsBackend>,
        name: &str,
    ) -> Result<(), objshelf::Error<FsError>>;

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
        // Each change written first: the cache then has room for any object that fits it at all.
        objshelf::flush(store)?;
        objshelf::insert(store, name, *self)?.expect("a store without changes takes any object");
        Ok(())
    }

    fn insert_board(
        self: Box<Self>,
        shelf: &mut Shelf,
        name: &str,
    ) -> Result<(), mseq_link::Error> {
        shelf.insert(name, *self)
    }
}
