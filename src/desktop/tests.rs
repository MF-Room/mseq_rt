//! The runner without MIDI ports: the session's conductor is driven as mseq drives it, through
//! mseq_core's run loop steps.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Debug;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use std::{env, fs, process};

use mseq_core::{MidiController, MidiNote, MidiOut, Note};
use objshelf::{Handle, backend::Backend};

use super::*;

/// The flush channel is the process's: one session at a time.
static SERIAL: Mutex<()> = Mutex::new(());

const COUNT: &str = "probe/count";
/// CC that adds 1 to the stored count and asks for a flush.
const CC_COUNT_FLUSH: u8 = 1;
/// CC that adds 1 to the stored count, without a flush.
const CC_COUNT: u8 = 2;

/// An app that plays C4 on each beat and keeps a count in its store.
struct Probe {
    count: Handle<u32>,
    mode: Mode,
    seed: u64,
}

impl Probe {
    fn count_up<B: Backend>(&self, store: &mut ObjShelf<B>)
    where
        B::Error: Debug,
    {
        let counted = objshelf::with_mut(store, &self.count, |count| *count += 1);
        assert_eq!(
            counted.unwrap(),
            Some(()),
            "the count is in RAM: never busy"
        );
    }
}

impl<B: Backend> App<B> for Probe
where
    B::Error: Debug,
{
    fn new(store: &mut ObjShelf<B>) -> Self {
        let count = objshelf::get_or_insert_with(store, COUNT, || 0)
            .unwrap()
            .unwrap();
        Self {
            count,
            mode: crate::mode(),
            seed: crate::seed(),
        }
    }

    fn init(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        context.start();
        vec![]
    }

    fn update(&mut self, context: &mut Context, _: &mut ObjShelf<B>) -> Vec<Instruction> {
        if !context.get_step().is_multiple_of(24) {
            return vec![];
        }
        vec![Instruction::PlayNote {
            midi_note: MidiNote::new(Note::C, 4, 100),
            len: 12,
            channel_id: 1,
        }]
    }

    fn handle_input(
        &mut self,
        _: usize,
        input: MidiMessage,
        _: &Context,
        store: &mut ObjShelf<B>,
    ) -> Vec<Instruction> {
        match input {
            MidiMessage::CC {
                controller: CC_COUNT_FLUSH,
                ..
            } => {
                self.count_up(store);
                crate::flush();
            }
            MidiMessage::CC {
                controller: CC_COUNT,
                ..
            } => self.count_up(store),
            _ => {}
        }
        vec![]
    }

    fn screen(&self, context: &Context) -> String {
        format!("Beat {}", context.get_step() / 24)
    }
}

/// MIDI output that records what is sent.
#[derive(Clone, Default)]
struct Wire(Rc<RefCell<Vec<MidiMessage>>>);

impl Wire {
    fn sent(&self) -> Vec<MidiMessage> {
        self.0.borrow().clone()
    }

    fn push(&self, message: MidiMessage) -> Result<(), String> {
        self.0.borrow_mut().push(message);
        Ok(())
    }
}

impl MidiOut for Wire {
    type Error = String;
    fn send_start(&mut self) -> Result<(), String> {
        self.push(MidiMessage::Start)
    }
    fn send_continue(&mut self) -> Result<(), String> {
        self.push(MidiMessage::Continue)
    }
    fn send_stop(&mut self) -> Result<(), String> {
        self.push(MidiMessage::Stop)
    }
    fn send_clock(&mut self) -> Result<(), String> {
        self.push(MidiMessage::Clock)
    }
    fn send_note_on(&mut self, channel: u8, note: u8, velocity: u8) -> Result<(), String> {
        let note = MidiNote::from_midi_value(note, velocity);
        self.push(MidiMessage::NoteOn { channel, note })
    }
    fn send_note_off(&mut self, channel: u8, note: u8) -> Result<(), String> {
        let note = MidiNote::from_midi_value(note, 0);
        self.push(MidiMessage::NoteOff { channel, note })
    }
    fn send_cc(&mut self, channel: u8, controller: u8, value: u8) -> Result<(), String> {
        self.push(MidiMessage::CC {
            channel,
            controller,
            value,
        })
    }
    fn send_pc(&mut self, channel: u8, value: u8) -> Result<(), String> {
        self.push(MidiMessage::PC { channel, value })
    }
    fn send_pitch_bend(&mut self, channel: u8, value: u16) -> Result<(), String> {
        self.push(MidiMessage::PitchBend { channel, value })
    }
}

/// mseq's master loop, without the clock's timing: the conductor, its context and the MIDI output.
struct Loop {
    conductor: Locked<Probe>,
    context: Context,
    controller: MidiController<Wire>,
    wire: Wire,
}

impl Loop {
    /// Initializes the conductor, and prepares the first step, as `run_master` does.
    fn new(session: &Session<Probe>) -> Self {
        let wire = Wire::default();
        let mut this = Self {
            conductor: session.conductor(),
            context: Context::default(),
            controller: MidiController::new(wire.clone()),
            wire,
        };
        this.context.init(&mut this.conductor, &mut this.controller);
        this.context
            .process_pre_tick(&mut this.conductor, &mut this.controller);
        this
    }

    fn ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.context.process_post_tick(&mut self.controller);
            self.context
                .process_pre_tick(&mut self.conductor, &mut self.controller);
        }
    }

    fn cc(&mut self, controller: u8) {
        let message = MidiMessage::CC {
            channel: 1,
            controller,
            value: 127,
        };
        self.context.handle_input(
            0,
            &mut self.conductor,
            &mut self.controller,
            VecDeque::from([message]),
        );
    }
}

/// A store directory of its own, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("mseq_rt-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn config(&self) -> Config {
        Config {
            show_screen: false,
            ..Config::new(self.0.clone())
        }
    }

    fn mount(&self) -> Result<ObjShelf<FsBackend>, objshelf::Error<FsError>> {
        let config = FsConfig {
            dir: self.0.clone(),
            capacity: STORE_BYTES,
            direct_io: false,
        };
        ObjShelf::mount(config, CACHE_BYTES, || {})
    }

    /// The count in the store, read by mounting it again.
    fn stored_count(&self) -> Option<u32> {
        let mut store = self.mount().unwrap();
        let count = match objshelf::get::<u32, _>(&mut store, COUNT) {
            Err(objshelf::Error::NotFound) => return None,
            count => count.unwrap(),
        };
        objshelf::with(&mut store, &count, |count| *count).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn serial() -> MutexGuard<'static, ()> {
    lock(&SERIAL)
}

fn start(dir: &Dir) -> Session<Probe> {
    Session::start(dir.config(), Mode::Master).unwrap()
}

/// The objects the store holds on disk, as of its last write.
fn objects_on_disk(session: &Session<Probe>) -> usize {
    objshelf::usage(&mut StoreLock(&session.hosted)).objects
}

#[test]
fn ready_is_told_once_the_app_is_initialized() {
    let _serial = serial();
    let dir = Dir::new("ready");
    let (ready, told) = mpsc::channel();
    let config = Config {
        ready: Some(ready),
        ..dir.config()
    };
    let session = Session::<Probe>::start(config, Mode::Master).unwrap();
    assert!(
        told.try_recv().is_err(),
        "not before mseq initializes the app"
    );
    let _run = Loop::new(&session);
    assert!(told.try_recv().is_ok(), "once it has");
    session.finish();
}

#[test]
fn the_apps_notes_reach_the_wire() {
    let _serial = serial();
    let dir = Dir::new("notes");
    let session = start(&dir);
    let mut run = Loop::new(&session);
    // Steps 0 to 24: a beat and a clock.
    run.ticks(25);

    let sent = run.wire.sent();
    let c4 = MidiNote::new(Note::C, 4, 100).midi_value();
    let note_ons = sent
        .iter()
        .filter(
            |m| matches!(m, MidiMessage::NoteOn { channel: 1, note } if note.midi_value() == c4),
        )
        .count();
    let note_offs = sent
        .iter()
        .filter(|m| matches!(m, MidiMessage::NoteOff { channel: 1, .. }))
        .count();
    assert_eq!(sent.first(), Some(&MidiMessage::Start));
    assert_eq!(
        sent.iter().filter(|m| **m == MidiMessage::Clock).count(),
        25
    );
    assert_eq!((note_ons, note_offs), (2, 1));
    session.finish();
}

#[test]
fn the_app_gets_the_configs_seed() {
    let _serial = serial();
    let dir = Dir::new("seed");
    let config = Config {
        seed: Some(42),
        ..dir.config()
    };
    let session = Session::<Probe>::start(config, Mode::Master).unwrap();
    let seed = lock(&session.hosted).as_ref().unwrap().app().seed;
    assert_eq!(seed, 42);
    session.finish();
}

#[test]
fn the_seed_is_the_configs_then_seeds_then_random() {
    let unset = || Err(VarError::NotPresent);
    let set = |text: &str| Ok(text.to_owned());
    assert_eq!(seed(Some(7), set("0x2a")).unwrap(), (7, "the config"));
    assert_eq!(seed(None, set("0x2a")).unwrap(), (42, "MSEQ_SEED"));
    assert_eq!(seed(None, set("42")).unwrap(), (42, "MSEQ_SEED"));
    assert!(matches!(seed(None, set("0xg")), Err(Error::Seed(text)) if text == "0xg"));
    let (first, from) = seed(None, unset()).unwrap();
    assert_eq!(from, "the OS");
    assert_ne!(seed(None, unset()).unwrap().0, first);
}

#[test]
fn the_platform_tells_the_mode() {
    let _serial = serial();
    let dir = Dir::new("mode");
    let session = Session::<Probe>::start(dir.config(), Mode::Slave).unwrap();
    let mode = lock(&session.hosted).as_ref().unwrap().app().mode;
    assert_eq!(mode, Mode::Slave);
    session.finish();

    let input = |slave| MidiInParam {
        ignore: Ignore::None,
        port: None,
        slave,
    };
    assert_eq!(super::mode(&[]), Mode::Master);
    assert_eq!(super::mode(&[input(false)]), Mode::Master);
    assert_eq!(super::mode(&[input(false), input(true)]), Mode::Slave);
}

#[test]
fn a_flush_request_is_written_in_the_background() {
    let _serial = serial();
    let dir = Dir::new("flush");
    let session = start(&dir);
    let mut run = Loop::new(&session);
    // The count is new, in RAM only.
    assert_eq!(objects_on_disk(&session), 0);

    run.cc(CC_COUNT_FLUSH);
    let deadline = Instant::now() + Duration::from_secs(5);
    while objects_on_disk(&session) == 0 {
        assert!(Instant::now() < deadline, "the flush thread wrote nothing");
        thread::sleep(Duration::from_millis(5));
    }
    session.finish();
    assert_eq!(dir.stored_count(), Some(1));
}

#[test]
fn finishing_writes_what_was_not_flushed() {
    let _serial = serial();
    let dir = Dir::new("finish");
    let session = start(&dir);
    let mut run = Loop::new(&session);
    run.cc(CC_COUNT);
    run.cc(CC_COUNT);
    run.ticks(3);
    session.finish();
    // The store is unmounted, so it can be mounted again.
    assert_eq!(dir.stored_count(), Some(2));

    // And the next run reads it back.
    let session = start(&dir);
    let mut run = Loop::new(&session);
    run.cc(CC_COUNT);
    session.finish();
    assert_eq!(dir.stored_count(), Some(3));
}

#[test]
fn one_run_at_a_time() {
    let _serial = serial();
    let (first, second) = (Dir::new("first"), Dir::new("second"));
    let session = start(&first);
    assert!(matches!(
        Session::<Probe>::start(second.config(), Mode::Master),
        Err(Error::Running)
    ));
    session.finish();
    start(&second).finish();
}

#[test]
fn a_store_in_use_is_refused_and_frees_the_run() {
    let _serial = serial();
    let dir = Dir::new("in_use");
    // Mounted by someone else.
    let other = dir.mount().unwrap();
    assert!(matches!(
        Session::<Probe>::start(dir.config(), Mode::Master),
        Err(Error::Store(_))
    ));
    drop(other);
    // The failed start gave its claim back.
    start(&dir).finish();
}

#[test]
fn the_screen_is_taken_after_each_call() {
    let _serial = serial();
    let dir = Dir::new("screen");
    let session = start(&dir);
    let (screens, received) = mpsc::channel();
    let mut run = Loop::new(&session);
    run.conductor.screen = Some(screens);
    // 24 steps, each with an update: the beat changes on step 24.
    run.ticks(24);
    run.cc(CC_COUNT);
    session.finish();

    let shown = received
        .try_iter()
        .map(|screen| match screen {
            ScreenMsg::Show(screen) => screen,
            ScreenMsg::Stop => panic!("the session's own screen thread is off"),
        })
        .collect::<Vec<_>>();
    let mut expected = vec!["Beat 0"; 23];
    expected.extend(["Beat 1", "Beat 1"]);
    assert_eq!(shown, expected);
}

#[test]
fn calls_after_the_end_do_nothing() {
    let _serial = serial();
    let dir = Dir::new("after");
    let session = start(&dir);
    let mut run = Loop::new(&session);
    // Sends the note of step 0, prepared before the end.
    run.ticks(1);
    session.finish();
    let sent = run.wire.sent().len();
    // As mseq's input threads may still call the conductor it keeps.
    run.ticks(30);
    run.cc(CC_COUNT);
    assert!(
        !run.wire
            .sent()
            .iter()
            .skip(sent)
            .any(|m| matches!(m, MidiMessage::NoteOn { .. })),
        "no note: the app is gone"
    );
    // And the store is free, with the count as it was at the end.
    assert_eq!(dir.stored_count(), Some(0));
}
