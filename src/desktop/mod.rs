//! The desktop runner: runs an app on desktop [mseq](https://crates.io/crates/mseq), as the board's
//! kernel runs it.
//!
//! [`run`] does on the desktop what the board does:
//!
//! - **The store** is a directory, mounted with the board's size ([`STORE_BYTES`]) and RAM budget
//!   ([`CACHE_BYTES`]), and passed to each of the app's calls.
//! - **Its changes** are written by a thread of their own when the app calls [`flush`](crate::flush),
//!   while the app keeps running: an object being written reads as busy, as on the board. What is
//!   left is written when the run ends, as the board does before it halts. The run ends when the
//!   app quits ([`Context::quit`]): Ctrl-C stops the process at once, without writing it.
//! - **The screen** is printed in the terminal whenever it changes, as the board shows it (see
//!   [`Config::show_screen`]).
//! - **The rest** is desktop mseq's: the MIDI ports, the clock, master or slave mode.
//!
//! # Example
//!
//! ```no_run
//! # use mseq_rt::App;
//! # use mseq_rt::mseq_core::{Context, Instruction};
//! # use mseq_rt::objshelf::{ObjShelf, backend::Backend};
//! # struct MyApp;
//! # impl<B: Backend> App<B> for MyApp {
//! #     fn new(_: &mut ObjShelf<B>) -> Self { MyApp }
//! #     fn init(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> { vec![] }
//! #     fn update(&mut self, _: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> { vec![] }
//! # }
//! use mseq_rt::desktop::{self, Config, Ignore, MidiInParam};
//!
//! fn main() -> Result<(), desktop::Error> {
//!     // One input, for the app's controls: master mode, on the desktop's own clock.
//!     let controls = MidiInParam { ignore: Ignore::Time, port: None, slave: false };
//!     let config = Config::new("store");
//!     // `None`: mseq lists the MIDI outputs and asks for one.
//!     desktop::run::<MyApp>(config, None, vec![controls])
//! }
//! ```

mod terminal;

use std::env::{self, VarError};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use log::{error, info, warn};
use mseq_core::{Conductor, Context, Instruction, MidiMessage};
use objshelf::{ObjShelf, backend::fs::FsConfig};

pub use mseq::{Ignore, MSeqError, MidiInParam};
pub use objshelf::backend::fs::{FsBackend, FsError};

use crate::host::{Hosted, Platform};
use crate::{App, CACHE_BYTES, Mode, STORE_BYTES};
use terminal::ScreenMsg;

/// How [`run`] runs the app: [`Config::new`], then any field to change.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Config {
    /// Directory of the store, created if missing: what the NOR flash is on the board. Nothing else
    /// may use it, and a run keeps it locked.
    pub store: PathBuf,
    /// Whether to print the app's screen in the terminal, at the top of it, whenever it changes.
    /// Output that is not a terminal gets each new screen after the last one.
    pub show_screen: bool,
    /// Told once mseq has opened the MIDI ports and initialized the app: from then on, nothing sent
    /// to its inputs is lost. For a caller that drives the inputs itself, as a test does.
    pub ready: Option<Sender<()>>,
    /// What [`seed`](crate::seed) gives the app, to replay a run: the log gives each run's. If
    /// `None`, the `MSEQ_SEED` environment variable, in hexadecimal (`0x…`) or decimal, as the
    /// board's build option; without it, a random one.
    pub seed: Option<u64>,
}

impl Config {
    /// The store in `store`, the screen shown, no one told when the app is ready, and the seed
    /// from `MSEQ_SEED` or random.
    pub fn new(store: impl Into<PathBuf>) -> Self {
        Self {
            store: store.into(),
            show_screen: true,
            ready: None,
            seed: None,
        }
    }
}

/// Why [`run`] failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Another run is going on in this process: there can be one at a time, as what the platform
    /// gives the app ([`flush`](crate::flush), [`mode`](crate::mode), [`seed`](crate::seed)) is
    /// the process's.
    #[error("Another app is running in this process")]
    Running,
    /// The `MSEQ_SEED` environment variable is set, to something that is not a seed.
    #[error("MSEQ_SEED must be `0x` then hexadecimal digits, or decimal digits, in 64 bits: {0:?}")]
    Seed(String),
    /// The store could not be mounted: its directory is used by another run, or holds something
    /// else.
    #[error("Store: {0:?}")]
    Store(objshelf::Error<FsError>),
    /// mseq failed: a MIDI port could not be opened, or MIDI failed.
    #[error(transparent)]
    MSeq(#[from] MSeqError),
}

/// Runs the app until it quits ([`Context::quit`]), on desktop mseq: see the [module](self).
///
/// `out_port` and `midi_in` are [`mseq::run`]'s: the MIDI output, and the inputs, whose order gives
/// their ids in [`App::handle_input`]. The app runs in [`Mode::Slave`] if an input is marked
/// `slave`, as mseq then follows that input's clock, else in [`Mode::Master`].
///
/// The store is written once more when the app quits, and left unmounted.
pub fn run<A>(config: Config, out_port: Option<u32>, midi_in: Vec<MidiInParam>) -> Result<(), Error>
where
    A: App<FsBackend> + Send + 'static,
{
    let session = Session::<A>::start(config, mode(&midi_in))?;
    let result = mseq::run(session.conductor(), out_port, midi_in);
    session.finish();
    Ok(result?)
}

/// The mode mseq runs in with these inputs.
fn mode(midi_in: &[MidiInParam]) -> Mode {
    if midi_in.iter().any(|input| input.slave) {
        Mode::Slave
    } else {
        Mode::Master
    }
}

/// The flush thread of the run going on, if any: where [`request_flush`] asks it to write the store.
static FLUSH: Mutex<Option<Sender<()>>> = Mutex::new(None);

/// The platform's [`flush`](crate::flush), and objshelf's `on_full`.
fn request_flush() {
    if let Some(flush) = lock(&FLUSH).as_ref() {
        // Only fails once the run is over: nothing left to write to.
        let _ = flush.send(());
    }
}

/// Locks `mutex`, even if a thread panicked while it held it: the store can then still be written.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The seed of the run, and where it comes from: `config`'s, else the `MSEQ_SEED` environment
/// variable (`env`), else a random one, from the keys the operating system gives the standard library's
/// hash maps.
fn seed(config: Option<u64>, env: Result<String, VarError>) -> Result<(u64, &'static str), Error> {
    match (config, env) {
        (Some(seed), _) => Ok((seed, "the config")),
        (None, Ok(text)) => match crate::seed::parse(text.as_bytes()) {
            Some(seed) => Ok((seed, "MSEQ_SEED")),
            None => Err(Error::Seed(text)),
        },
        (None, Err(VarError::NotUnicode(text))) => {
            Err(Error::Seed(text.to_string_lossy().into_owned()))
        }
        (None, Err(VarError::NotPresent)) => {
            Ok((RandomState::new().build_hasher().finish(), "the OS"))
        }
    }
}

/// The app with its store, shared by mseq's threads, the flush thread and the session. `None` once
/// the session has finished.
type Shared<A> = Arc<Mutex<Option<Hosted<A, FsBackend>>>>;

/// A run, apart from mseq: the app with its store, and the threads that write the store and print
/// the screen.
pub(crate) struct Session<A: App<FsBackend>> {
    hosted: Shared<A>,
    flusher: JoinHandle<()>,
    screen: Option<ScreenThread>,
    ready: Option<Sender<()>>,
    /// Last, so that it is released last.
    claim: Claim,
}

impl<A: App<FsBackend> + Send + 'static> Session<A> {
    /// Mounts the store, builds the app on it, and starts the threads.
    pub(crate) fn start(config: Config, mode: Mode) -> Result<Self, Error> {
        let (seed, seed_from) = seed(config.seed, env::var("MSEQ_SEED"))?;
        info!("{mode:?} mode, seed {seed:#018x} from {seed_from}");
        let (flush, requests) = mpsc::channel();
        let claim = Claim::new(flush)?;
        let store_config = FsConfig {
            dir: config.store,
            capacity: STORE_BYTES,
            direct_io: false,
        };
        let store =
            ObjShelf::mount(store_config, CACHE_BYTES, request_flush).map_err(Error::Store)?;
        // A flush that `new` asks for waits in the channel for the thread.
        let hosted = Hosted::new(store, Platform::new(request_flush, mode, seed));
        let hosted = Arc::new(Mutex::new(Some(hosted)));

        let flusher = {
            let hosted = hosted.clone();
            thread::spawn(move || flush_on_request(&hosted, requests))
        };
        let screen = config.show_screen.then(|| {
            let (screens, received) = mpsc::channel();
            let thread = thread::spawn(move || terminal::show_on_stdout(received));
            ScreenThread { screens, thread }
        });
        Ok(Self {
            hosted,
            flusher,
            screen,
            ready: config.ready,
            claim,
        })
    }

    /// The conductor to give mseq.
    pub(crate) fn conductor(&self) -> Locked<A> {
        Locked {
            hosted: self.hosted.clone(),
            screen: self.screen.as_ref().map(|screen| screen.screens.clone()),
            ready: self.ready.clone(),
        }
    }

    /// Ends the run, once mseq has returned: writes what is left of the store's changes, unmounts it,
    /// and stops the threads.
    pub(crate) fn finish(self) {
        let Self {
            hosted,
            flusher,
            screen,
            ready: _,
            claim,
        } = self;
        // Closes the channel: the thread ends once the requests made are served.
        drop(claim);
        let _ = flusher.join();
        // What changed since, as the board writes it before it halts.
        flush(&hosted);
        // Taken back from mseq, which keeps its conductor: dropping the store unmounts it.
        drop(lock(&hosted).take());
        if let Some(ScreenThread { screens, thread }) = screen {
            let _ = screens.send(ScreenMsg::Stop);
            let _ = thread.join();
        }
    }
}

/// The thread that prints the screen in the terminal, and where to send it the screens.
struct ScreenThread {
    screens: Sender<ScreenMsg>,
    thread: JoinHandle<()>,
}

/// The run's hold on [`FLUSH`], given back when dropped, however the run ends.
struct Claim;

impl Claim {
    fn new(flush: Sender<()>) -> Result<Self, Error> {
        let mut slot = lock(&FLUSH);
        if slot.is_some() {
            return Err(Error::Running);
        }
        *slot = Some(flush);
        Ok(Self)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        lock(&FLUSH).take();
    }
}

/// The flush thread: writes the store on each request, until the channel closes.
fn flush_on_request<A: App<FsBackend>>(
    hosted: &Mutex<Option<Hosted<A, FsBackend>>>,
    requests: Receiver<()>,
) {
    while requests.recv().is_ok() {
        // The requests made until now are all served by this flush.
        while requests.try_recv().is_ok() {}
        flush(hosted);
    }
}

/// Writes the store's changes, as the board's flush task does. objshelf takes the lock only for short
/// steps, and writes outside of it: the app keeps running, and reads an object being written as busy.
fn flush<A: App<FsBackend>>(hosted: &Mutex<Option<Hosted<A, FsBackend>>>) {
    match objshelf::flush(&mut StoreLock(hosted)) {
        Ok(Some(())) => {}
        // Flushes run one at a time: only the last one, once the thread has ended, follows another.
        Ok(None) => warn!("Store: flush preempted by another"),
        Err(e) => error!("Store: {e:?}"),
    }
}

/// The store, locked through the lock that holds it with the app.
struct StoreLock<'a, A: App<FsBackend>>(&'a Mutex<Option<Hosted<A, FsBackend>>>);

impl<A: App<FsBackend>> objshelf::Mutex for StoreLock<'_, A> {
    type T = ObjShelf<FsBackend>;

    fn lock<R>(&mut self, f: impl FnOnce(&mut ObjShelf<FsBackend>) -> R) -> R {
        let mut hosted = lock(self.0);
        let hosted = hosted
            .as_mut()
            .expect("the app is there until the session finishes, after its last flush");
        f(hosted.store())
    }
}

/// The conductor that mseq runs: the app with its store, locked for each call, then asked for its
/// screen.
pub(crate) struct Locked<A: App<FsBackend>> {
    hosted: Shared<A>,
    screen: Option<Sender<ScreenMsg>>,
    /// [`Config::ready`], told after the first `init`.
    ready: Option<Sender<()>>,
}

impl<A: App<FsBackend>> Locked<A> {
    /// Sends the screen to the screen thread, if it runs: taken under the lock, as the board takes
    /// it.
    fn show(&self, hosted: &Hosted<A, FsBackend>, context: &Context) {
        if let Some(screens) = &self.screen {
            let _ = screens.send(ScreenMsg::Show(hosted.screen(context)));
        }
    }
}

// Each call finds `None` once the session has finished: mseq has returned, and only a thread it
// left behind can still call.
impl<A: App<FsBackend>> Conductor for Locked<A> {
    fn init(&mut self, context: &mut Context) -> Vec<Instruction> {
        let mut hosted = lock(&self.hosted);
        let Some(hosted) = hosted.as_mut() else {
            return vec![];
        };
        let instructions = hosted.init(context);
        self.show(hosted, context);
        // mseq opens the ports before it initializes the app.
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        instructions
    }

    fn update(&mut self, context: &mut Context) -> Vec<Instruction> {
        let mut hosted = lock(&self.hosted);
        let Some(hosted) = hosted.as_mut() else {
            return vec![];
        };
        let instructions = hosted.update(context);
        self.show(hosted, context);
        instructions
    }

    fn handle_input(
        &mut self,
        input_id: usize,
        input: MidiMessage,
        context: &Context,
    ) -> Vec<Instruction> {
        let mut hosted = lock(&self.hosted);
        let Some(hosted) = hosted.as_mut() else {
            return vec![];
        };
        let instructions = hosted.handle_input(input_id, input, context);
        self.show(hosted, context);
        instructions
    }

    fn context_changed(&mut self, context: &Context) {
        let mut hosted = lock(&self.hosted);
        let Some(hosted) = hosted.as_mut() else {
            return;
        };
        hosted.context_changed(context);
        self.show(hosted, context);
    }
}

#[cfg(test)]
mod tests;
