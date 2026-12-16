//! `res/` into the objects to store, and those into the desktop's store; and the commands' usage,
//! checked before anything is built or written.

use std::cell::RefCell;
use std::path::PathBuf;
use std::{env, fs, process};

use mseq_core::{Context, Instruction};
use objshelf::ObjShelf;
use objshelf::backend::{Backend, fs::FsConfig};

use super::*;
use crate::{CACHE_BYTES, STORE_BYTES};

/// A directory of the test's own, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("mseq_rt-project-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Writes `contents` into the file `name`.
    fn file(&self, name: &str, contents: &str) {
        fs::write(self.0.join(name), contents).unwrap();
    }

    /// The store in the directory, mounted as `cargo run` mounts it.
    fn mount(&self) -> ObjShelf<FsBackend> {
        let config = FsConfig {
            dir: self.0.clone(),
            capacity: STORE_BYTES,
            direct_io: false,
        };
        ObjShelf::mount(config, CACHE_BYTES, || {}).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The objects of `store`, by name, sorted, each read as a `u32`.
fn stored(store: &mut ObjShelf<FsBackend>) -> Vec<(String, u32)> {
    let mut names = objshelf::list(store);
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let handle = objshelf::get::<u32, _>(store, &name).unwrap();
            let value = objshelf::with(store, &handle, |value| *value).unwrap();
            (name, value.unwrap())
        })
        .collect()
}

/// A loading that reads nothing.
fn read_nothing(_: &Path, _: &mut Objects) -> Result<(), Box<dyn Error>> {
    Ok(())
}

#[test]
fn insert_refuses_long_names_the_apps_and_twice() {
    let mut objects = Objects::default();
    objects
        .insert("a".repeat(objshelf::MAX_NAME_LEN), 1u32)
        .unwrap();
    let long = objects.insert("a".repeat(objshelf::MAX_NAME_LEN + 1), 1u32);
    assert!(long.unwrap_err().to_string().contains("longer than"));
    let app = objects.insert(format!("{APP}selected"), 1u32);
    assert!(app.unwrap_err().to_string().contains("the app's"));
    objects.insert("patterns/a", 1u32).unwrap();
    let twice = objects.insert("patterns/a", 2u32);
    assert!(twice.unwrap_err().to_string().contains("added twice"));
    assert_eq!(objects.len(), 2);
}

#[test]
fn add_files_reads_by_name_and_leaves_hidden_files_out() {
    let res = Dir::new("add_files");
    res.file("b.txt", "2");
    res.file("a.txt", "1");
    // An editor's file, and the one macOS writes on shared drives: not numbers, never read.
    res.file(".a.txt.swp", "x");
    res.file("._a.txt", "x");
    res.file("c.csv", "x");
    let read = RefCell::new(Vec::new());
    let mut objects = Objects::default();
    objects
        .add_files(&res.0, "txt", "numbers/", |path, name| {
            read.borrow_mut().push(name.to_owned());
            Ok(fs::read_to_string(path)?.parse::<u32>()?)
        })
        .unwrap();
    assert_eq!(read.into_inner(), ["a", "b"]);

    let store = Dir::new("add_files_store");
    let mut shelf = store.mount();
    objects.write_desktop(&mut shelf).unwrap();
    assert_eq!(
        stored(&mut shelf),
        [("numbers/a".into(), 1), ("numbers/b".into(), 2)]
    );
}

#[test]
fn add_files_without_the_folder_adds_nothing() {
    let res = Dir::new("no_folder");
    let mut objects = Objects::default();
    objects
        .add_files(&res.0.join("missing"), "txt", "numbers/", |_, _| Ok(0u32))
        .unwrap();
    assert!(objects.is_empty());
}

#[test]
fn add_files_errors_name_the_file() {
    let res = Dir::new("bad_file");
    res.file("bad.txt", "x");
    let mut objects = Objects::default();
    let error = objects
        .add_files(&res.0, "txt", "numbers/", |path, _| {
            Ok(fs::read_to_string(path)?.parse::<u32>()?)
        })
        .unwrap_err();
    assert!(error.to_string().contains("bad.txt"), "{error}");
}

#[test]
fn write_desktop_replaces_all_but_the_apps_own() {
    let store = Dir::new("write_desktop");
    let mut shelf = store.mount();
    objshelf::insert(&mut shelf, &format!("{APP}selected"), 7u32)
        .unwrap()
        .unwrap();
    objshelf::insert(&mut shelf, "patterns/old", 8u32)
        .unwrap()
        .unwrap();

    let mut objects = Objects::default();
    objects.insert("patterns/new", 9u32).unwrap();
    objects.write_desktop(&mut shelf).unwrap();
    shelf.unmount().unwrap();

    let mut shelf = store.mount();
    assert_eq!(
        stored(&mut shelf),
        [("app/selected".into(), 7), ("patterns/new".into(), 9)]
    );
}

#[test]
fn usage_errors_come_first() {
    // No store is written and no board asked for: the root doesn't exist.
    let root = Path::new("/nonexistent");
    for args in [&["--all"][..], &["--app", "--data"]] {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let error = load::run(root, read_nothing, &args).unwrap_err();
        assert!(error.to_string().starts_with("usage"), "{error}");
    }
    for args in [&["x"][..], &["1", "2", "3"], &["-s", "1", "2", "3", "4"]] {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let error = run::run::<Never>(root, read_nothing, &args).unwrap_err();
        assert!(
            error.to_string().starts_with("give MIDI port numbers"),
            "{error}"
        );
    }
}

/// An app that is never built: the usage is checked first.
struct Never;

impl<B: Backend> App<B> for Never {
    fn new(_: &mut ObjShelf<B>) -> Self {
        unreachable!()
    }

    fn init(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        unreachable!()
    }

    fn update(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        unreachable!()
    }
}
