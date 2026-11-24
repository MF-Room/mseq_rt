//! This build script copies the `memory.x` file from the crate root into
//! a directory where the linker can always find it at build time.
//! For many projects this is optional, as the linker always searches the
//! project root directory (wherever `Cargo.toml` is). However, if you
//! are using a workspace or have a more complicated build setup, this
//! build script becomes required. Additionally, by requesting that
//! Cargo re-run the build script whenever `memory.x` is changed,
//! a rebuild of the application with new memory settings is ensured after updating `memory.x`.

use mseq_core::{DeteTrack, MidiNote, Note, Track};
use mseq_tracks::{acid, arp, arp::ArpDiv, div, midi};
use postcard::to_stdvec;
use serde::Deserialize;
use std::env;
use std::fs::{self, File, create_dir, remove_dir_all};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The tracks listed in `res/index.toml`, by kind. Each file is relative to the index.
///
/// The format of the index loader mseq_tracks had until 3.0.0, which dropped it.
#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    acid: Vec<Acid>,
    #[serde(default)]
    arp: Vec<Arp>,
    #[serde(default)]
    div: Vec<Div>,
    #[serde(default)]
    midi: Vec<Midi>,
}

#[derive(Deserialize)]
struct Acid {
    name: String,
    file: String,
    root: Note,
    channel: u8,
}

#[derive(Deserialize)]
struct Arp {
    name: String,
    file: String,
    root: Note,
    channel: u8,
    div: ArpDiv,
}

#[derive(Deserialize)]
struct Div {
    name: String,
    file: String,
    note: Note,
    octave: u8,
    vel: u8,
    channel: u8,
}

#[derive(Deserialize)]
struct Midi {
    name: String,
    file: String,
    root: Note,
    channel: u8,
}

/// Loads every track `index` lists, each with the path of its file.
fn load_index(index: &Path) -> Vec<(DeteTrack, PathBuf)> {
    let text =
        fs::read_to_string(index).unwrap_or_else(|error| panic!("{}: {error}", index.display()));
    let parsed: Index =
        toml::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", index.display()));
    let dir = index.parent().expect("the index has a parent directory");

    let path = |file: &str| dir.join(file);
    let acids = parsed.acid.iter().map(|a| {
        let track = acid::load_from_file(path(&a.file), a.root, a.channel, &a.name);
        (track, path(&a.file))
    });
    let arps = parsed.arp.iter().map(|a| {
        let track = arp::load_from_file(path(&a.file), a.div, a.root, a.channel, &a.name);
        (track, path(&a.file))
    });
    let divs = parsed.div.iter().map(|d| {
        let note = MidiNote::new(d.note, d.octave, d.vel);
        let track = div::load_from_file(path(&d.file), note, d.channel, &d.name);
        (track, path(&d.file))
    });
    let midis = parsed.midi.iter().map(|m| {
        let track = midi::load_from_file(path(&m.file), m.root, m.channel, &m.name);
        (track, path(&m.file))
    });
    acids
        .chain(arps)
        .chain(divs)
        .chain(midis)
        .map(|(track, path)| {
            let track = track.unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            (track, path)
        })
        .collect()
}

fn main() {
    // Put `memory.x` in our output directory and ensure it's
    // on the linker search path.
    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());

    // By default, Cargo will re-run a build script whenever
    // any file in the project changes. By specifying `memory.x`
    // here, we ensure the build script is only re-run when
    // `memory.x` is changed.
    println!("cargo:rerun-if-changed=memory.x");

    let tracks = load_index(Path::new("../res/index.toml"));
    println!("cargo:rerun-if-changed=../res/index.toml");

    if !tracks.is_empty() {
        let path = Path::new("../track_bin");

        if path.exists() {
            remove_dir_all(path).unwrap(); // Removes the directory and all its contents
        }

        create_dir(path).unwrap();
    }

    for (t, n) in tracks {
        let bytes = to_stdvec(&t).unwrap();
        let mut bin_file = File::create(format!("../track_bin/{}.bin", t.get_name())).unwrap();
        bin_file.write_all(&bytes).unwrap();
        println!("cargo:rerun-if-changed={}", n.display());
    }

    println!("cargo:rerun-if-changed=build.rs");
}
