//! The same app, run by desktop mseq: what the board must play. It runs as any app does on the
//! desktop, through mseq_app's desktop runner, which tells when mseq has initialized it.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use demo::Demo;
use mseq_app::desktop::{self, Config, Ignore, MidiInParam};

use crate::midi;

/// Desktop mseq, running the app, until it quits.
pub struct Desktop {
    thread: JoinHandle<Result<()>>,
    store: PathBuf,
}

impl Desktop {
    /// Runs the app on a new store, sending to the port named `out` and reading the port named
    /// `input`, as its clock source if `slave`, with `seed`. Returns once mseq has initialized the
    /// app: its ports are open by then, so that nothing sent to it after is lost.
    pub fn start(out: &str, input: &str, slave: bool, seed: u64) -> Result<Self> {
        let out = midi::output_index(out)?;
        let input = midi::input_index(input)?;
        let store = std::env::temp_dir().join(format!("mseq-tester-{}", std::process::id()));
        let _ = fs::remove_dir_all(&store);
        let (ready, initialized) = mpsc::channel();
        let config = Config {
            show_screen: false,
            ready: Some(ready),
            seed: Some(seed),
            ..Config::new(store.clone())
        };
        let input = MidiInParam {
            ignore: Ignore::None,
            port: Some(input),
            slave,
        };
        // `desktop::Error` is not `Sync`, as anyhow wants: its message is kept.
        let thread = thread::spawn(move || {
            desktop::run::<Demo>(config, Some(out), vec![input])
                .map_err(|e| anyhow!("Desktop mseq: {e}"))
        });
        initialized
            .recv_timeout(Duration::from_secs(2))
            .context("Desktop mseq did not start")?;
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
