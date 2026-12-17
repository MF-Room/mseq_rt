//! `cargo run`: the store's objects into the desktop's store, then the app on desktop mseq.

use std::error::Error;
use std::path::Path;

use objshelf::{ObjShelf, backend::fs::FsConfig};

use super::Objects;
use crate::desktop::{self, Config, FsBackend, Ignore, MidiInParam};
use crate::{App, CACHE_BYTES, STORE_BYTES};

/// Writes `objects` into the desktop's store, the folder `store`, in place of all but the app's
/// own, then plays the app `A` on desktop mseq, its screen in the terminal.
///
/// `ports` are `cargo run`'s arguments: `[<out port> <in port>]`, or in slave mode
/// `-s [<out port> <clock port> <in port>]`, which follows the clock port's clock and transport. As
/// on the board, the clock port is input 0 and the in port input 1. Without port numbers, mseq
/// lists the ports and asks. They are checked before the store is written.
pub fn play_desktop<A>(store: &Path, objects: Objects, ports: &[&str]) -> Result<(), Box<dyn Error>>
where
    A: App<FsBackend> + Send + 'static,
{
    let usage = "give MIDI port numbers: cargo run -- [<out port> <in port>], or in slave mode \
                 cargo run -- -s [<out port> <clock port> <in port>]";
    let (slave, ports) = match ports {
        ["-s", ports @ ..] => (true, ports),
        ports => (false, ports),
    };
    let ports = ports
        .iter()
        .map(|port| port.parse())
        .collect::<Result<Vec<u32>, _>>()
        .map_err(|_| usage)?;
    // The output, then the inputs: the controls, after the clock in slave mode.
    let most = if slave { 3 } else { 2 };
    if ports.len() > most {
        return Err(usage.into());
    }
    let port = |i: usize| ports.get(i).copied();

    // The objects into the store, mounted as the desktop runner mounts it.
    let config = FsConfig {
        dir: store.to_owned(),
        capacity: STORE_BYTES,
        direct_io: false,
    };
    let mut shelf = ObjShelf::<FsBackend>::mount(config, CACHE_BYTES, || {})
        .map_err(|e| format!("Store: {e:?}"))?;
    objects
        .write_desktop(&mut shelf)
        .map_err(|e| format!("Store: {e:?}"))?;
    shelf.unmount().map_err(|e| format!("Store: {e:?}"))?;

    // The inputs as the board numbers them: the controls are MIDI IN 1 in master mode. In slave
    // mode, MIDI IN 1 is the clock source, whose clock and transport mseq follows, and the
    // controls are MIDI IN 2.
    let controls = |port| MidiInParam {
        ignore: Ignore::Time,
        port,
        slave: false,
    };
    let inputs = if slave {
        let clock = MidiInParam {
            ignore: Ignore::None,
            port: port(1),
            slave: true,
        };
        vec![clock, controls(port(2))]
    } else {
        vec![controls(port(1))]
    };
    desktop::run::<A>(Config::new(store), port(0), inputs)?;
    Ok(())
}
