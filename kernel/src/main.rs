//! # Kernel
//!
//! RTIC firmware of the MSeq PCB (STM32F413CHU6, 25 MHz HSE crystal, 32.768 kHz LSE crystal). It
//! runs the app of the `user` crate, an mseq_core `Conductor`, as mseq's desktop platform layer
//! runs one: the same steps in the same order, in master mode (`run_master`) or in slave mode
//! (`run_slave`).
//!
//! ## Tasks
//!
//! | Task | Priority | Kind | Description |
//! |---|---|---|---|
//! | `midi1` | 4 | USART1 | MIDI IN 1: parses the bytes into messages and queues them. MIDI OUT: hands USART1 the queued bytes |
//! | `midi2` | 4 | USART2 | MIDI IN 2: parses the bytes into messages and queues them |
//! | `master_clock` | 3 | RTC_WKUP | Master mode: ticks the sequencer |
//! | `slave_transport` | 3 | async | Slave mode: applies MIDI IN 1's transport, ticks on its Clock, measures its BPM, and clears it 500 ms after its last Clock |
//! | `handle_input` | 2 | async | Hands the conductor the channel messages of both inputs |
//! | `flush` | 1 | DMA1_STREAM1 | Writes the store's changes to the NOR flash. A spare interrupt: no DMA is used |
//! | `screen` | 1 | async | Redraws the screen's canvas when the app's view changes |
//! | `shutdown` | 1 | async | Once the conductor quit: flushes the store, lets MIDI OUT drain, and halts |
//! | `idle` | 0 | | Busy loop keeping the debug interface alive |
//!
//! The conductor, its context and the MIDI controller are one resource, `seq`, as the desktop
//! keeps them behind one lock. Its ceiling is 3: the MIDI interrupts share nothing with the app,
//! so it can never delay them.
//!
//! ## MIDI input
//!
//! ```text
//! USART1 / USART2 RX byte
//!   └─► midi1 / midi2 (priority 4): InPort::on_interrupt
//!         ├─ Transport (Clock, Start, Stop, Continue) of MIDI IN 1, in slave mode
//!         │     └─► transport channel ─► slave_transport (priority 3)
//!         │           └─► seq.transport(): start/pause/resume, then a tick on Clock
//!         ├─ Other transport: dropped, as the desktop drops it from inputs that are not the
//!         │  clock source
//!         └─ Channel messages (note, CC, PC, pitch bend)
//!               └─► input channel, with the input's id ─► handle_input (priority 2)
//!                     └─► seq.handle_input()
//! ```
//!
//! Each consumer takes whatever is queued when it wakes up in one batch, as the desktop takes a
//! whole queue: several Clocks in a batch make one tick.
//!
//! ## MIDI output
//!
//! ```text
//! master_clock (RTC wakeup)  ─or─  slave_transport (MIDI IN 1's Clock)
//!   └─► seq.tick(): post-tick, then pre-tick
//!         └─► MidiController ─► MidiOut: whole messages into a queue, then USART1 pended
//!               └─► midi1 (priority 4): OutPort::on_interrupt, one byte per TXE interrupt
//! ```

#![no_main]
#![no_std]

extern crate alloc;

mod canvas;
mod exit;
mod heap;
mod midi;
mod rtc_clock;
mod rtt_logger;
mod sequencer;
mod shelf;

use panic_rtt_target as _;

/// The app of the `user` crate, on the board's store.
pub type App = user::App<shelf::Backend>;

#[rtic::app(
    device = stm32f4xx_hal::pac,
    peripherals = true,
    dispatchers = [ADC, DMA1_STREAM0, DMA2_STREAM5],
)]
mod app {
    use embedded_graphics_core::{draw_target::DrawTarget, pixelcolor::BinaryColor};
    use log::info;
    use mseq_core::{InputQueue, MidiMessage};
    use rand_core::RngCore;
    use rtic_monotonics::systick::prelude::*;
    use rtic_sync::make_channel;
    use stm32f4xx_hal::{
        dwt::DwtExt,
        gpio::PA1,
        pac::{self, USART1, USART2},
        prelude::*,
        rcc,
        rtc::Rtc,
        serial::{Rx, Serial},
    };

    use crate::canvas::Canvas;
    use crate::midi::input::{
        INPUT_CAPACITY, InPort, InputReceiver, TRANSPORT_CAPACITY, TransportReceiver,
    };
    use crate::midi::output::{self, MidiOut, OutPort, OutQueue};
    use crate::midi::{self, MIDI_IN_1, MIDI_IN_2};
    use crate::rtc_clock::{self, MasterClock, Timestamp};
    use crate::rtt_logger::{LOG_LEVEL, RttLogger};
    use crate::sequencer::{Mode, Sequencer, Step};
    use crate::{App, exit, heap, shelf};

    // SysTick at 100 Hz, for the timeout of `slave_transport` and the screen's refresh, which
    // 10 ms suit. The sequencer's clock runs off the RTC.
    systick_monotonic!(Mono, 100);

    /// The interrupt that the `flush` task binds.
    const FLUSH_INTERRUPT: pac::Interrupt = pac::Interrupt::DMA1_STREAM1;

    /// How long the clock source can go without a Clock before its tempo is unknown again: the
    /// desktop's value.
    const CLOCK_TIMEOUT: <Mono as Timebase>::Duration =
        <Mono as Timebase>::Duration::from_millis(500);

    /// How often the screen task checks the view for a change.
    const SCREEN_PERIOD: <Mono as Timebase>::Duration =
        <Mono as Timebase>::Duration::from_millis(50);

    /// `MODE=master` or `MODE=slave` at build time sets the mode, for tests run without a hand on
    /// the switch. Without it, SW3 decides.
    const MODE_OVERRIDE: Option<Mode> = match option_env!("MODE") {
        None => None,
        Some(mode) => match mode.as_bytes() {
            b"master" => Some(Mode::Master),
            b"slave" => Some(Mode::Slave),
            _ => panic!("MODE must be `master` or `slave`"),
        },
    };

    #[shared]
    struct Shared {
        seq: Sequencer<App>,
    }

    #[local]
    struct Local {
        in1: InPort<USART1>,
        in2: InPort<USART2>,
        out: OutPort,
        /// `Some` in master mode.
        master: Option<MasterClock>,
    }

    #[init(local = [
        logger: RttLogger = RttLogger::new(LOG_LEVEL),
        out_queue: OutQueue = OutQueue::new(),
    ])]
    fn init(cx: init::Context) -> (Shared, Local) {
        RttLogger::init(cx.local.logger);
        heap::init();

        let mut dp = cx.device;
        // With the 48 MHz the RNG needs, 96 MHz is what the PLL makes of the HSE.
        let mut rcc = dp.RCC.freeze(
            rcc::Config::hse(25.MHz())
                .sysclk(96.MHz())
                .require_pll48clk(),
        );
        Mono::start(cx.core.SYST, rcc.clocks.sysclk().raw());
        let gpioa = dp.GPIOA.split(&mut rcc);
        let gpiob = dp.GPIOB.split(&mut rcc);

        let mode = MODE_OVERRIDE.unwrap_or_else(|| switch_mode(gpioa.pa1));
        let seed = dp.RNG.constrain(&mut rcc).next_u64();
        info!("{mode:?} mode, seed {seed:#018x}");

        // MIDI
        let serial: Serial<USART1> = Serial::new(
            dp.USART1,
            (gpioa.pa15.into_alternate(), gpiob.pb3.into_alternate()),
            midi::serial_config(),
            &mut rcc,
        )
        .expect("USART1 for MIDI IN 1 and MIDI OUT");
        let (tx, rx1) = serial.split();
        let rx2: Rx<USART2> = Serial::rx(
            dp.USART2,
            gpioa.pa3.into_alternate(),
            midi::serial_config(),
            &mut rcc,
        )
        .expect("USART2 for MIDI IN 2");
        let (inputs, inputs_rx) = make_channel!((usize, MidiMessage), INPUT_CAPACITY);
        let (transport, transport_rx) = make_channel!(MidiMessage, TRANSPORT_CAPACITY);
        let (out_producer, out_consumer) = cx.local.out_queue.split();

        // The store, which the app takes.
        let mut delay = cx.core.DWT.constrain(cx.core.DCB, &rcc.clocks).delay();
        let shelf = shelf::mount(
            dp.SPI2,
            shelf::Pins {
                sck: gpiob.pb13,
                miso: gpiob.pb14,
                mosi: gpiob.pb15,
                cs: gpiob.pb12,
            },
            &mut rcc,
            &mut delay,
            request_flush,
        );
        let app = App::new(shelf, request_flush, mode == Mode::Master, seed);
        let seq = Sequencer::new(app, MidiOut::new(out_producer), mode);

        // The clock, last: the conductor's `init` may have set the BPM.
        let mut rtc = rtc_clock::new(dp.RTC, &mut rcc, &mut dp.PWR);
        let (master, transport) = match mode {
            Mode::Master => {
                let clock = MasterClock::start(rtc, &mut dp.EXTI, seq.period_us());
                (Some(clock), None)
            }
            Mode::Slave => {
                // The wakeup timer is in the backup domain: a reset leaves it running.
                rtc.disable_wakeup();
                spawned(slave_transport::spawn(transport_rx, rtc));
                (None, Some(transport))
            }
        };
        spawned(handle_input::spawn(inputs_rx));
        spawned(screen::spawn());
        info!("Heap: {} bytes used", heap::used());

        (
            Shared { seq },
            Local {
                in1: InPort::new(rx1, MIDI_IN_1, inputs.clone(), transport),
                in2: InPort::new(rx2, MIDI_IN_2, inputs, None),
                out: OutPort::new(tx, out_consumer),
                master,
            },
        )
    }

    /// The mode SW3 selects: on MST it pulls PA1 low, on SLV high.
    fn switch_mode(pa1: PA1) -> Mode {
        if pa1.is_low() {
            Mode::Master
        } else {
            Mode::Slave
        }
    }

    /// Spawns from `init`, where no task is running yet.
    fn spawned<T>(spawn: Result<(), T>) {
        assert!(spawn.is_ok(), "task spawned twice");
    }

    /// Has the `flush` task write the store's changes: what the app and objshelf call. A pended
    /// interrupt is not lost while a flush runs, and the requests made before it runs make one
    /// flush.
    pub fn request_flush() {
        rtic::pend(FLUSH_INTERRUPT);
    }

    /// Busy-loops rather than sleeping, so that RTT keeps working: WFI would stop the debug
    /// interface.
    #[idle]
    fn idle(_: idle::Context) -> ! {
        loop {
            cortex_m::asm::nop();
        }
    }

    /// Handles both directions of USART1. TX first: it is a handful of instructions, and getting
    /// the next byte into the shift register promptly is what keeps the outgoing clock steady.
    #[task(binds = USART1, priority = 4, local = [in1, out])]
    fn midi1(cx: midi1::Context) {
        cx.local.out.on_interrupt();
        cx.local.in1.on_interrupt();
    }

    #[task(binds = USART2, priority = 4, local = [in2])]
    fn midi2(cx: midi2::Context) {
        cx.local.in2.on_interrupt();
    }

    /// Master mode: one tick per RTC wakeup, at the conductor's BPM.
    #[task(binds = RTC_WKUP, priority = 3, local = [master], shared = [seq])]
    fn master_clock(mut cx: master_clock::Context) {
        let Some(clock) = cx.local.master.as_mut() else {
            return;
        };
        let (step, period_us) = cx.shared.seq.lock(|seq| (seq.tick(), seq.period_us()));
        if step == Step::Quit {
            clock.stop();
            spawned(shutdown::spawn());
        } else {
            clock.on_wakeup(period_us);
        }
    }

    /// Slave mode: applies the transport of MIDI IN 1, in arrival order, and ticks on its Clock.
    ///
    /// The tempo is the master's, measured over each beat of clock. It is unknown until the first
    /// beat is measured, and again `CLOCK_TIMEOUT` after the last Clock.
    #[task(priority = 3, shared = [seq])]
    async fn slave_transport(
        mut cx: slave_transport::Context,
        mut transport: TransportReceiver,
        mut rtc: Rtc,
    ) {
        // When the last Clock arrived, while the clock source runs.
        let mut last_clock = None;
        loop {
            let first = match last_clock {
                None => transport.recv().await,
                Some(at) => match Mono::timeout_at(at + CLOCK_TIMEOUT, transport.recv()).await {
                    Ok(first) => first,
                    Err(_) => {
                        last_clock = None;
                        cx.shared.seq.lock(Sequencer::clock_stopped);
                        continue;
                    }
                },
            };
            // MIDI IN 1 keeps its sender for good.
            let Ok(first) = first else {
                return;
            };
            let woke = Mono::now();
            let received = Timestamp::now(&mut rtc);
            // The batch is what is queued by now.
            let step = cx.shared.seq.lock(|seq| {
                let rest = core::iter::from_fn(|| transport.try_recv().ok());
                seq.transport(core::iter::once(first).chain(rest), received)
            });
            match step {
                Step::Idle => {}
                Step::Ticked => last_clock = Some(woke),
                Step::Quit => {
                    spawned(shutdown::spawn());
                    return;
                }
            }
        }
    }

    /// Hands the conductor the channel messages of both inputs: what each input queued by the
    /// time this runs, in one batch, as the desktop takes an input's whole queue.
    #[task(priority = 2, shared = [seq])]
    async fn handle_input(mut cx: handle_input::Context, mut inputs: InputReceiver) {
        // A message of another input, which ended the last batch.
        let mut next = None;
        loop {
            let (id, first) = match next.take() {
                Some(message) => message,
                // Both inputs keep their senders for good.
                None => match inputs.recv().await {
                    Ok(message) => message,
                    Err(_) => return,
                },
            };
            let mut batch = InputQueue::from([first]);
            while let Ok((other, message)) = inputs.try_recv() {
                if other != id {
                    next = Some((other, message));
                    break;
                }
                batch.push_back(message);
            }
            cx.shared.seq.lock(|seq| seq.handle_input(id, batch));
        }
    }

    #[task(binds = DMA1_STREAM1, priority = 1, shared = [seq])]
    fn flush(mut cx: flush::Context) {
        shelf::flush(&mut cx.shared.seq);
    }

    /// Redraws the canvas when the app's view changes. The view is taken under the lock, and
    /// drawn outside of it.
    #[task(priority = 1, local = [canvas: Canvas = Canvas::new()], shared = [seq])]
    async fn screen(mut cx: screen::Context) {
        let mut shown = None;
        let mut next = Mono::now();
        loop {
            let view = cx.shared.seq.lock(|seq| seq.app().view(seq.context()));
            if shown.as_ref() != Some(&view) {
                let Ok(()) = cx.local.canvas.clear(BinaryColor::Off);
                view.draw(cx.local.canvas);
                // No screen driver yet: the canvas holds what it will send.
                shown = Some(view);
            }
            next += SCREEN_PERIOD;
            Mono::delay_until(next).await;
        }
    }

    /// Once the conductor quit, as the desktop returns from `run`: writes the store's changes,
    /// which a power cut would lose, waits until MIDI OUT has sent the closing messages, then a
    /// tick period, as the desktop does after `finish`, and halts.
    #[task(priority = 1, shared = [seq])]
    async fn shutdown(mut cx: shutdown::Context) {
        shelf::flush(&mut cx.shared.seq);
        while !output::is_idle() {
            Mono::delay(<Mono as Timebase>::Duration::from_millis(10)).await;
        }
        let period_us = cx.shared.seq.lock(|seq| seq.period_us());
        Mono::delay(<Mono as Timebase>::Duration::from_micros(period_us as u32)).await;
        info!("Halted");
        exit::exit();
    }
}
