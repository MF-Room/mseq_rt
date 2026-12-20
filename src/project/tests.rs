//! `res/` into the objects to store, and those into the desktop's store and the sim's flash; those
//! stores read back into files, as `cargo dump` does; and `cargo run`'s ports, checked before the
//! store is written.

use std::cell::RefCell;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use mseq_core::{Context, Instruction};
use objshelf::ObjShelf;
use objshelf::backend::{Backend, fs::FsConfig};

use super::*;
use crate::desktop::FsBackend;
use crate::sim::RamFlash;
use crate::{App, CACHE_BYTES, STORE_BYTES};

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
fn stored<B: Backend>(store: &mut ObjShelf<B>) -> Vec<(String, u32)>
where
    B::Error: Debug,
{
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

#[test]
fn insert_refuses_long_names_and_twice() {
    let mut objects = Objects::default();
    objects
        .insert("a".repeat(objshelf::MAX_NAME_LEN), 1u32)
        .unwrap();
    let long = objects.insert("a".repeat(objshelf::MAX_NAME_LEN + 1), 1u32);
    assert!(long.unwrap_err().to_string().contains("longer than"));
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
fn write_desktop_empties_the_store_first() {
    let store = Dir::new("write_desktop");
    let mut shelf = store.mount();
    // What the app saved, and what the last load wrote.
    objshelf::insert(&mut shelf, "selected", 7u32)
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
    assert_eq!(stored(&mut shelf), [("patterns/new".into(), 9)]);
}

#[test]
fn write_sim_empties_the_store_first() {
    let flash = RamFlash::new();
    let mut store = flash.mount().unwrap();
    objshelf::insert(&mut store, "selected", 7u32)
        .unwrap()
        .unwrap();
    objshelf::insert(&mut store, "patterns/old", 8u32)
        .unwrap()
        .unwrap();
    store.unmount().unwrap();

    let mut objects = Objects::default();
    objects.insert("patterns/new", 9u32).unwrap();
    objects.write_sim(&flash).unwrap();

    let mut store = flash.mount().unwrap();
    assert_eq!(stored(&mut store), [("patterns/new".into(), 9)]);
}

#[test]
fn load_sim_runs_read_on_res_and_writes_its_objects() {
    let flash = RamFlash::new();
    load_sim(&flash, Path::new("res"), |res, objects| {
        assert_eq!(res, Path::new("res"));
        objects.insert("patterns/bass", 9u32)
    })
    .unwrap();

    let mut store = flash.mount().unwrap();
    assert_eq!(stored(&mut store), [("patterns/bass".into(), 9)]);
}

#[test]
fn load_sim_gives_the_error_of_read() {
    let e = load_sim(&RamFlash::new(), Path::new("res"), |_, _| {
        Err("res/bass.toml: no notes".into())
    })
    .unwrap_err();
    assert_eq!(e.to_string(), "res/bass.toml: no notes");
}

#[test]
fn write_sim_names_an_object_over_the_cache() {
    let mut objects = Objects::default();
    objects.insert("small", 1u32).unwrap();
    objects.insert("big", vec![0u8; CACHE_BYTES]).unwrap();
    let e = objects.write_sim(&RamFlash::new()).unwrap_err();
    assert_eq!(e.to_string(), "big: TooBig");
}

#[test]
fn write_sim_names_the_object_the_flash_has_no_room_for() {
    // 30 KiB each, under the cache's 32: the flash's 2 MiB are full before the 80th.
    let mut objects = Objects::default();
    for i in 0..80 {
        objects
            .insert(format!("o{i:02}"), vec![i as u8; 30 * 1024])
            .unwrap();
    }
    let flash = RamFlash::new();
    let e = objects.write_sim(&flash).unwrap_err().to_string();
    let (name, error) = e.split_once(": ").unwrap();
    assert!(error.contains("NoSpace"), "{e}");

    // The flash holds those before it.
    let full: usize = name[1..].parse().unwrap();
    assert!((1..80).contains(&full), "{e}");
    let mut store = flash.mount().unwrap();
    let mut names = objshelf::list(&mut store);
    names.sort();
    assert_eq!(
        names,
        (0..full).map(|i| format!("o{i:02}")).collect::<Vec<_>>()
    );
}

/// The files of `dir`, by name, sorted, with their contents.
fn files(dir: &Path) -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read_to_string(&path).unwrap_or_default())
        })
        .collect();
    files.sort();
    files
}

#[test]
fn read_desktop_writes_the_new_files_only() {
    let store = Dir::new("read_desktop");
    let mut objects = Objects::default();
    for (name, value) in [
        ("numbers/a", 1u32),
        ("numbers/b", 2),
        // Names that `add_files` can't give: left out.
        ("numbers/.c", 3),
        ("numbers/d/e", 4),
        ("numbers/d\\..\\e", 7),
        ("numbers/", 5),
        ("other", 6),
    ] {
        objects.insert(name, value).unwrap();
    }
    let mut shelf = store.mount();
    objects.write_desktop(&mut shelf).unwrap();
    shelf.unmount().unwrap();

    // Yours: never overwritten.
    let res = Dir::new("read_desktop_res");
    let numbers = res.0.join("numbers");
    fs::create_dir(&numbers).unwrap();
    fs::write(numbers.join("a.txt"), "# mine\n1").unwrap();
    read_desktop(&store.0, |stored| {
        stored.write_new_files("numbers/", &numbers, "txt", |n: &u32| Ok(format!("{n}")))
    })
    .unwrap();
    assert_eq!(
        files(&numbers),
        [
            ("a.txt".into(), "# mine\n1".into()),
            ("b.txt".into(), "2".into())
        ]
    );
}

#[test]
fn read_desktop_without_a_store_says_so() {
    let error = read_desktop(Path::new("/nonexistent/store"), |_| Ok(())).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("no store, `cargo run` writes it"),
        "{error}"
    );
}

#[test]
fn read_sim_gives_the_files_written_and_makes_their_folder() {
    let mut objects = Objects::default();
    objects.insert("numbers/a", 1u32).unwrap();
    let flash = RamFlash::new();
    objects.write_sim(&flash).unwrap();

    let res = Dir::new("read_sim");
    let numbers = res.0.join("numbers");
    let written = read_sim(&flash, |stored| {
        assert_eq!(stored.list(), ["numbers/a"]);
        stored.write_new_files("numbers/", &numbers, "txt", |n: &u32| Ok(format!("{n}")))
    })
    .unwrap();
    assert_eq!(written, [numbers.join("a.txt")]);
    assert_eq!(files(&numbers), [("a.txt".into(), "1".into())]);
}

#[test]
fn read_names_an_object_of_another_type() {
    let mut objects = Objects::default();
    objects.insert("numbers/a", 1u32).unwrap();
    let flash = RamFlash::new();
    objects.write_sim(&flash).unwrap();
    let error = read_sim(&flash, |stored| {
        stored.read::<String>("numbers/a")?;
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "numbers/a: WrongType");
}

#[test]
fn play_desktop_checks_the_ports_first() {
    // No store is written: its folder can't exist.
    let store = Path::new("/nonexistent/store");
    for ports in [&["x"][..], &["1", "2", "3"], &["-s", "1", "2", "3", "4"]] {
        let error = play_desktop::<Never>(store, Objects::default(), ports).unwrap_err();
        assert!(
            error.to_string().starts_with("give MIDI port numbers"),
            "{error}"
        );
    }
}

/// An app that is never built: the ports are checked first.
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
