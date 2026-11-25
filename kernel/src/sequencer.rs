//! The sequencer's run loop: the conductor, its context and the MIDI controller, driven as mseq's
//! desktop `run_master` and `run_slave` drive them.

use log::{debug, info};
use mseq_core::{Conductor, Context, InputQueue, MidiController, MidiMessage};

use crate::midi::output::MidiOut;
use crate::rtc_clock::Timestamp;

/// Whether the sequencer makes its own clock or follows MIDI IN 1's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Master,
    Slave,
}

/// What a call that can tick the sequencer did.
#[derive(Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Step {
    /// No tick: the sequencer has finished.
    Idle,
    /// One tick.
    Ticked,
    /// One tick, on which the conductor quit: `MidiController::finish` has queued the closing
    /// messages, and nothing happens from then on.
    Quit,
}

/// Number of MIDI clocks in a beat (quarter note): the interval the BPM is measured over.
const CLOCKS_PER_BEAT: u32 = 24;

pub struct Sequencer<A> {
    context: Context,
    app: A,
    controller: MidiController<MidiOut>,
    /// The tempo of the clock source, in slave mode.
    meter: BpmMeter,
    finished: bool,
}

impl<A: Conductor> Sequencer<A> {
    /// Initializes the conductor, as both desktop loops do.
    ///
    /// - In master mode, the first pre-tick runs too, before the first tick: the first `update`
    ///   then sees step 0.
    /// - In slave mode, the sequencer waits paused for the clock source's Start, with the tempo
    ///   unknown, and updates on each of its Clocks.
    pub fn new(mut app: A, out: MidiOut, mode: Mode) -> Self {
        let mut context = Context::default();
        let mut controller = MidiController::new(out);
        match mode {
            Mode::Master => {
                context.init(&mut app, &mut controller);
                context.process_pre_tick(&mut app, &mut controller);
            }
            Mode::Slave => context.init_slave(&mut app, &mut controller),
        }
        Self {
            context,
            app,
            controller,
            meter: BpmMeter::default(),
            finished: false,
        }
    }

    pub fn app(&self) -> &A {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    pub fn context(&self) -> &Context {
        &self.context
    }

    /// The tick period at the current BPM.
    pub fn period_us(&self) -> u64 {
        self.context.get_period_us()
    }

    /// Master mode: one tick of the clock: the post-tick of the current step, then the pre-tick of
    /// the next, unless the conductor quit. The desktop loop checks for quit between the two as
    /// well, so the step on which the conductor quits still plays.
    pub fn tick(&mut self) -> Step {
        if self.finished {
            return Step::Idle;
        }
        self.context.process_post_tick(&mut self.controller);
        if self.quit() {
            return Step::Quit;
        }
        self.context
            .process_pre_tick(&mut self.app, &mut self.controller);
        Step::Ticked
    }

    /// Slave mode: a Clock of the clock source, received at `received`: the BPM of the last beat,
    /// if this Clock ends one, then the step it plays.
    pub fn clock(&mut self, received: Timestamp) -> Step {
        if self.finished {
            return Step::Idle;
        }
        // Before the step, as on the desktop, so that its update sees it.
        if let Some(bpm) = self.meter.clock(received) {
            if self.context.get_bpm() != Some(bpm) {
                info!("Clock source at {bpm} BPM");
            }
            self.context.set_bpm(bpm);
        }
        self.context
            .process_transport(&mut self.app, &mut self.controller, MidiMessage::Clock);
        if self.quit() {
            return Step::Quit;
        }
        Step::Ticked
    }

    /// Slave mode: a Start, Stop or Continue of the clock source, applied and sent on at once.
    pub fn transport(&mut self, message: MidiMessage) {
        if self.finished {
            return;
        }
        self.context
            .process_transport(&mut self.app, &mut self.controller, message);
    }

    /// The clock source sent no Clock for a while: its tempo is unknown until it runs for a beat
    /// again. No update runs until it does, so the conductor is told now.
    pub fn clock_stopped(&mut self) {
        if self.finished {
            return;
        }
        info!("Clock source stopped: tempo unknown");
        self.meter.reset();
        self.context.clear_bpm();
        self.app.context_changed(&self.context);
    }

    /// Once the conductor quit, sends the closing messages and finishes the sequencer: nothing
    /// happens from then on.
    fn quit(&mut self) -> bool {
        if self.context.is_running() {
            return false;
        }
        info!("Sequencer stopped by the conductor");
        self.controller.finish();
        self.finished = true;
        true
    }

    /// Hands the conductor a batch of channel messages from the input `input_id`.
    pub fn handle_input(&mut self, input_id: usize, batch: InputQueue) {
        if self.finished {
            return;
        }
        debug!("MIDI IN {}: {batch:?}", input_id + 1);
        self.context
            .handle_input(input_id, &mut self.app, &mut self.controller, batch);
    }
}

/// Measures the BPM of the clock source from the time one beat takes, as the desktop slave loop
/// does: the first Clock opens a beat, and the one `CLOCKS_PER_BEAT` later closes it with a
/// reading.
#[derive(Default)]
struct BpmMeter {
    /// When the Clock that opened the current beat arrived, if one did.
    start: Option<Timestamp>,
    /// Number of Clocks received since `start`.
    clocks: u32,
}

impl BpmMeter {
    /// Records a Clock received at `now`. Returns the BPM on the Clock that ends a beat, if it is
    /// in range (1 to 255): an out-of-range reading leaves the BPM as it was.
    fn clock(&mut self, now: Timestamp) -> Option<u8> {
        let Some(start) = self.start else {
            // The first Clock only opens the beat.
            self.start = Some(now);
            self.clocks = 0;
            return None;
        };
        self.clocks += 1;
        if self.clocks < CLOCKS_PER_BEAT {
            return None;
        }
        self.start = Some(now);
        self.clocks = 0;
        // bpm = 60000 ms / beat
        60_000_u32
            .checked_div(now.millis_since(start))
            .and_then(|bpm| u8::try_from(bpm).ok())
            .filter(|&bpm| bpm >= 1)
    }

    /// Forgets the current beat: the next Clock opens a new one.
    fn reset(&mut self) {
        *self = Self::default();
    }
}
