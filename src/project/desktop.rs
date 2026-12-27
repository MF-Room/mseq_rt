//! The desktop's store: `cargo run` writes the store's objects into it, then plays the app, and
//! `cargo dump --desktop` reads it back.

use std::error::Error;
use std::path::Path;

use objshelf::{ObjShelf, backend::fs::FsConfig};

use super::Objects;
use super::stored::{Store, Stored, print_written};
use crate::desktop::{self, Config, FsBackend, Ignore, MidiInParam};
use crate::{App, CACHE_BYTES, STORE_BYTES};

/// Writes `objects` into the desktop's store, the folder `store`, in place of all it holds, then
/// plays the app `A`, its screen in the terminal.
///
/// `ports` are `cargo run`'s arguments: `[<out port> <in port>]`, or in slave mode
/// `-s [<out port> <in port> <sync port>]`, which follows the sync port's clock and transport. As
/// on the board, the in port is input 0, [`MIDI_IN`](crate::input::MIDI_IN), and the sync port
/// input 1, [`MIDI_SYNC`](crate::input::MIDI_SYNC). Without port numbers, it lists the ports and
/// asks. Their numbers are checked before the store is written, and whether
/// they exist only after.
pub fn play_desktop<A>(store: &Path, objects: Objects, ports: &[&str]) -> Result<(), Box<dyn Error>>
where
    A: App<FsBackend> + Send + 'static,
{
    let usage = "give MIDI port numbers: cargo run -- [<out port> <in port>], or in slave mode \
                 cargo run -- -s [<out port> <in port> <sync port>]";
    let (slave, ports) = match ports {
        ["-s", ports @ ..] => (true, ports),
        ports => (false, ports),
    };
    let ports = ports
        .iter()
        .map(|port| port.parse())
        .collect::<Result<Vec<u32>, _>>()
        .map_err(|_| usage)?;
    // The output, then the inputs: the controls, then the clock in slave mode.
    let most = if slave { 3 } else { 2 };
    if ports.len() > most {
        return Err(usage.into());
    }
    let port = |i: usize| ports.get(i).copied();

    let mut shelf = mount(store)?;
    objects
        .write_desktop(&mut shelf)
        .map_err(|e| format!("Store: {e:?}"))?;
    shelf.unmount().map_err(|e| format!("Store: {e:?}"))?;

    // The inputs as the board numbers them: the controls are MIDI IN, and in slave mode the clock
    // source, whose clock and transport mseq follows, is MIDI SYNC. Desktop mseq follows one
    // input: the board's other inputs can be the clock source too.
    let controls = |port| MidiInParam {
        ignore: Ignore::Time,
        port,
        slave: false,
    };
    let inputs = if slave {
        let sync = MidiInParam {
            ignore: Ignore::None,
            port: port(2),
            slave: true,
        };
        vec![controls(port(1)), sync]
    } else {
        vec![controls(port(1))]
    };
    desktop::run::<A>(Config::new(store), port(0), inputs)?;
    Ok(())
}

/// Reads the desktop's store, the folder `store`, that `cargo run` wrote and its app changed: hands
/// it to `dump`, the app's own `load/`, which writes into `res/` what it keeps, then prints the
/// files written. `cargo dump --desktop`.
pub fn read_desktop(
    store: &Path,
    dump: impl FnOnce(&mut Stored) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    if !store.is_dir() {
        return Err(format!("{}: no store, `cargo run` writes it", store.display()).into());
    }
    let mut stored = Stored::new(Store::Desktop(mount(store)?));
    dump(&mut stored)?;
    print_written(&stored.unmount()?);
    Ok(())
}

/// The desktop's store, the folder `store`, mounted as the desktop runner mounts it.
fn mount(store: &Path) -> Result<ObjShelf<FsBackend>, Box<dyn Error>> {
    let config = FsConfig {
        dir: store.to_owned(),
        capacity: STORE_BYTES,
        direct_io: false,
    };
    Ok(ObjShelf::mount(config, CACHE_BYTES, || {}).map_err(|e| format!("Store: {e:?}"))?)
}
