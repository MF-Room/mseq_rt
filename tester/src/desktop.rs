//! The same app, run by desktop mseq: what the board must play. It runs as mseq_app's desktop
//! runner runs an app, through `Hosted`, and tells when mseq has initialized it.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use demo::Demo;
use mseq::{Conductor, Context, Ignore, Instruction, MidiInParam, MidiMessage};
use mseq_app::platform::{Hosted, Platform};
use mseq_app::{CACHE_BYTES, Mode, STORE_BYTES};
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
    /// `input`, as its clock source if `slave`. Returns once mseq has initialized the app: its
    /// ports are open by then, so that nothing sent to it after is lost.
    pub fn start(out: &str, input: &str, slave: bool) -> Result<Self> {
        let out = midi::output_index(out)?;
        let input = midi::input_index(input)?;
        let store = std::env::temp_dir().join(format!("mseq-tester-{}", std::process::id()));
        let _ = fs::remove_dir_all(&store);
        // The size of the board's store.
        let config = FsConfig {
            dir: store.clone(),
            capacity: STORE_BYTES,
            direct_io: false,
        };
        let shelf = ObjShelf::<FsBackend>::mount(config, CACHE_BYTES, || {})
            .map_err(|e| anyhow!("Desktop store: {e:?}"))?;
        // The store is thrown away: its changes need no flush.
        let mode = if slave { Mode::Slave } else { Mode::Master };
        let (ready, initialized) = mpsc::channel();
        let app = Initialized {
            app: Hosted::<Demo, FsBackend>::new(shelf, Platform::new(|| {}, mode, 0)),
            ready: Some(ready),
        };
        let input = MidiInParam {
            ignore: Ignore::None,
            port: Some(input),
            slave,
        };
        // `MSeqError` is not `Sync`, as anyhow wants: its message is kept.
        let thread = thread::spawn(move || {
            mseq::run(app, Some(out), vec![input]).map_err(|e| anyhow!("Desktop mseq: {e}"))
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

/// The app, telling the tester when mseq initializes it.
struct Initialized<C> {
    app: C,
    ready: Option<Sender<()>>,
}

impl<C: Conductor> Conductor for Initialized<C> {
    fn init(&mut self, context: &mut Context) -> Vec<Instruction> {
        let instructions = self.app.init(context);
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        instructions
    }

    fn update(&mut self, context: &mut Context) -> Vec<Instruction> {
        self.app.update(context)
    }

    fn handle_input(
        &mut self,
        input_id: usize,
        input: MidiMessage,
        context: &Context,
    ) -> Vec<Instruction> {
        self.app.handle_input(input_id, input, context)
    }

    fn context_changed(&mut self, context: &Context) {
        self.app.context_changed(context)
    }
}
