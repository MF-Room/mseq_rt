//! The same app, run by desktop mseq: what the board must play.

use std::fs;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use mseq::{Ignore, MidiInParam};
use objshelf::ObjShelf;
use objshelf::backend::fs::{FsBackend, FsConfig};

use crate::midi;

/// Desktop mseq, running the app, until it quits.
pub struct Desktop {
    thread: JoinHandle<Result<()>>,
    store: PathBuf,
}

impl Desktop {
    /// Runs the app on a new store, sending to the port named `out` and reading the port named
    /// `input`, as its clock source if `slave`.
    pub fn start(out: &str, input: &str, slave: bool) -> Result<Self> {
        let out = midi::output_index(out)?;
        let input = midi::input_index(input)?;
        let store = std::env::temp_dir().join(format!("mseq-tester-{}", std::process::id()));
        let _ = fs::remove_dir_all(&store);
        let config = FsConfig {
            dir: store.clone(),
            capacity: 1 << 20,
            direct_io: false,
        };
        let shelf = ObjShelf::<FsBackend>::mount(config, 64 * 1024, || {})
            .map_err(|e| anyhow!("Desktop store: {e:?}"))?;
        // The store is thrown away: its changes need no flush.
        let app = user::App::new(shelf, || {}, !slave, 0);
        let input = MidiInParam {
            ignore: Ignore::None,
            port: Some(input),
            slave,
        };
        // `MSeqError` is not `Sync`, as anyhow wants: its message is kept.
        let thread = thread::spawn(move || {
            mseq::run(app, Some(out), vec![input]).map_err(|e| anyhow!("Desktop mseq: {e}"))
        });
        Ok(Self { thread, store })
    }

    /// Waits until the app quits, for at most `timeout`.
    pub fn join(self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        while !self.thread.is_finished() {
            if Instant::now() > deadline {
                bail!("Desktop mseq did not quit");
            }
            thread::sleep(Duration::from_millis(50));
        }
        let result = self
            .thread
            .join()
            .map_err(|_| anyhow!("Desktop mseq panicked"))?;
        let _ = fs::remove_dir_all(&self.store);
        result
    }
}
