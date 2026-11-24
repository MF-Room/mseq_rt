//! # Kernel
//!
//! RTIC-based firmware kernel for the MIDI sequencer.
//! Runs on STM32F413CHU6 with a 25 MHz HSE crystal and a 32.768 kHz LSE crystal for the RTC.
//!
//! ## Task summary
//!
//! | Task | Priority | Kind | Description |
//! |---|---|---|---|
//! | `midi_int` | 4 | hardware (USART1) | Receives bytes and assembles MIDI messages; also feeds the TX queue to the wire |
//! | `master_clock` | 3 | hardware (RTC_WKUP) | Drives sequencer ticks from the RTC in master mode |
//! | `slave_transport` | 3 | async | Drains the transport queue in arrival order: applies Start/Stop/Continue, ticks on Clock, measures the BPM and clears it 500 ms after the last Clock (slave mode) |
//! | `handle_input` | 2 | async | Woken by signal, drains the MIDI input queue and forwards messages to the sequencer |
//! | `update_display` | 1 | async | Refreshes the LCD once per beat, and on a slave's transport and clock changes |
//! | `idle` | 0 | hardware | Busy-loop keeping the debug interface alive |
//!
//! ## MIDI Input
//!
//! ```text
//! USART1 RX byte
//!   └─► midi_int (USART1 IRQ, priority 4)
//!         └─► MidiInputHandler::process_byte()   [accumulates raw bytes into MIDI messages]
//!               ├─ Transport (Clock/Start/Stop/Continue), slave mode only
//!               │     ├─► sys_queue.push_back(message)
//!               │     └─► sys_signal.write(())            [wakes slave_transport]
//!               │           └─► slave_transport (priority 3, async)
//!               │                 ├─► mseq_ctx.start|pause|resume() / clock()
//!               │                 └─► conductor.context_changed()   [no tick follows]
//!               └─ Other (NoteOn, NoteOff, CC, PC)
//!                     ├─► input_queue.push_back(message)
//!                     └─► input_signal.write(())          [wakes handle_input]
//!                           └─► handle_input (priority 2, async)
//!                                 └─► mseq_ctx.handle_input()
//! ```
//!
//! `MidiInputHandler` keeps a 3-byte rolling buffer and assembles multi-byte messages
//! before dispatching. Real-time messages (single byte, 0xF8–0xFF) bypass the buffer
//! and are dispatched immediately.
//!
//! Both queues are shared deques drained in one pass by a single consumer, and both
//! signals are overwriting (not channels) so that any number of messages arriving
//! before the consumer wakes result in a single wake-up that drains everything at
//! once. This mirrors the condvar-plus-unbounded-queue structure of the desktop
//! platform layer, and in particular keeps transport in one FIFO so it can neither be
//! reordered nor dropped.
//!
//! ## MIDI Output
//!
//! ```text
//! master_clock (RTC_WKUP IRQ, priority 3)  ─or─  slave_transport (priority 3)
//!   └─► clock()
//!         └─► mseq_ctx.process_post_tick / process_pre_tick
//!               └─► midi_controller.send_*(...)
//!                     └─► MidiOut::send_bytes()
//!                           ├─► channel.try_send(byte)  ×N   [64-byte software queue]
//!                           └─► NVIC::pend(USART1)           [wake the handler]
//!                                 └─► midi_int (USART1 IRQ, priority 4)
//!                                       └─ [TXE set] dequeue one byte → USART1 DR
//!                                             └─► [on TXE IRQ] midi_int fires again
//!                                                   └─► [queue empty] unlisten TXE
//! ```
//!
//! `MidiOut::send_bytes` returns immediately — bytes are queued and shifted out one per
//! TXE interrupt without stalling the clock task. At 31250 baud a byte takes 320 µs, so
//! even a saturated wire is ~3125 interrupts per second; DMA would batch those away for a
//! fraction of a percent of the core, which is why the TX path is plain interrupts.

#![no_main]
#![no_std]

extern crate alloc;
mod exit;
mod heap;
mod midi_connection;
mod midi_input;
mod rtt_logger;

use core::sync::atomic::{AtomicBool, Ordering};

use panic_rtt_target as _;

/// Set once the conductor has called `Context::quit` and the closing MIDI messages have
/// been queued. `idle` halts the firmware as soon as those bytes have gone out.
static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

#[rtic::app(
    device = stm32f4xx_hal::pac,
    // TODO: Replace the `FreeInterrupt1, ...` with free interrupt vectors if software tasks are used
    // You can usually find the names of the interrupt vectors in the some_hal::pac::interrupt enum.
    dispatchers = [ADC, DMA1_STREAM0, DMA2_STREAM5],
    peripherals = true,
)]

mod app {
    use log::{debug, error, info, trace, warn};
    use mseq_core::MidiMessage;
    use mseq_core::*;
    use rtic::mutex::prelude::*;
    use rtic_monotonics::systick::prelude::*;
    use rtic_sync::{
        channel::Receiver,
        make_channel, make_signal,
        signal::{SignalReader, SignalWriter},
    };
    use stm32f4xx_hal::{
        pac::USART1,
        prelude::*,
        rcc,
        rtc::Rtc,
        serial::{Config, Rx, Serial, Tx, config::StopBits::STOP1},
    };

    use crate::midi_connection::{MidiOut, TX_IDLE};
    use crate::midi_input::MidiInputHandler;
    use crate::rtt_logger;
    use crate::{EXIT_REQUESTED, Ordering, exit};
    use crate::{
        heap,
        rtt_logger::{LOG_LEVEL, RttLogger},
    };
    use user::conductor;

    // SysTick as a timer for async tasks, ticking at 100 Hz: `slave_transport` uses it to
    // notice that the external clock stopped. 10 ms is plenty for that, and the MIDI clock
    // itself runs off the RTC.
    systick_monotonic!(Mono, 100);

    #[shared]
    struct Shared {
        conductor: conductor::UserConductor,
        /// Channel messages (note, CC, PC, pitch bend) awaiting `handle_input`.
        input_queue: InputQueue,
        /// Transport messages (Clock/Start/Stop/Continue) awaiting `slave_transport`.
        /// A single FIFO, so transport is applied in arrival order and is never dropped.
        sys_queue: InputQueue,
        midi_controller: MidiController<MidiOut>,
        mseq_ctx: mseq_core::Context,
        display_text: driver::DisplayText,
        /// Owned by `master_clock` to drive the wakeup timer, and read by
        /// `slave_transport` as the time base for BPM. Both are priority 3.
        rtc: Rtc,
    }

    #[local]
    struct Local {
        rx: Rx<USART1>,
        clock_period: u32,
        midi_input_handler: MidiInputHandler,
        input_signal_writer: SignalWriter<'static, ()>,
        sys_signal_writer: SignalWriter<'static, ()>,
        display: Option<driver::Lcd>,
        is_master: bool,
        /// USART1 TX handle, fed one byte per TXE interrupt by `midi_int`.
        midi_tx: Tx<USART1>,
        /// Consumer end of the 64-byte software queue filled by `MidiOut::send_bytes`.
        midi_tx_receiver: Receiver<'static, u8, 64>,
    }

    #[init(local = [logger: RttLogger = RttLogger::new(LOG_LEVEL)])]
    fn init(mut cx: init::Context) -> (Shared, Local) {
        rtt_logger::RttLogger::init(cx.local.logger);
        trace!("Init");

        // Initilialize allocator
        heap::allocator_init();

        // Clocks and GPIO
        let mut rcc = cx.device.RCC.freeze(rcc::Config::hse(25.MHz()).sysclk(100.MHz()));
        Mono::start(cx.core.SYST, rcc.clocks.sysclk().raw());
        let gpioa = cx.device.GPIOA.split(&mut rcc);
        let gpiob = cx.device.GPIOB.split(&mut rcc);

        // Serial connection
        let rx_1 = gpiob.pb3.into_alternate();
        let tx_1 = gpioa.pa15.into_alternate();
        let pa1 = gpioa.pa1.into_floating_input();
        let is_master = pa1.is_high();
        if pa1.is_high() {
            info!("Master mode");
        } else {
            info!("Slave mode");
        }

        let serial: Serial<USART1> = Serial::new(
            cx.device.USART1,
            (tx_1, rx_1),
            Config::default()
                .baudrate(31250.bps())
                .wordlength_8()
                .parity_none()
                .stopbits(STOP1),
            &mut rcc,
        )
        .expect("Failed to initialize serial");
        let (midi_tx, mut rx) = serial.split();
        rx.listen();

        // TX side: `send_bytes` fills this queue, `midi_int` drains it a byte at a time.
        // TXE stays unlistened until there is something to send.
        let (midi_tx_sender, midi_tx_receiver) = make_channel!(u8, 64);

        // lcd screen
        let i2c = stm32f4xx_hal::i2c::I2c::new(
            cx.device.I2C1,
            (gpiob.pb6, gpiob.pb7),
            stm32f4xx_hal::i2c::Mode::standard(50.kHz()),
            &mut rcc,
        );
        let delay = cx.device.TIM3.delay_us(&mut rcc);
        let display = driver::Lcd::new(i2c, delay);
        //let display = None;

        // MidiOut
        let midi_out = MidiOut::new(midi_tx_sender);

        let mut conductor = conductor::UserConductor::default();
        let mut midi_controller = MidiController::new(midi_out);
        let mut mseq_ctx = mseq_core::Context::default();

        // Clock
        let mut rtc = Rtc::new(cx.device.RTC, &mut rcc, &mut cx.device.PWR);
        let clock_period = mseq_ctx.get_period_us() as u32;
        if is_master {
            rtc.enable_wakeup(clock_period.micros::<1, 1_000_000>().into());
            rtc.listen(&mut cx.device.EXTI, stm32f4xx_hal::rtc::Event::Wakeup);
        }

        // Input queues and their wake-up signals. Both consumers drain in one pass,
        // so an overwriting signal is enough: any number of messages queued between
        // wake-ups is handled by a single wake-up.
        let input_queue = InputQueue::new();
        let sys_queue = InputQueue::new();

        let (input_signal_writer, input_signal_reader) = make_signal!(());
        handle_input::spawn(input_signal_reader).unwrap();

        let (sys_signal_writer, sys_signal_reader) = make_signal!(());
        slave_transport::spawn(sys_signal_reader).unwrap();

        // Conductor Init
        mseq_ctx.init(&mut conductor, &mut midi_controller);

        // A slave waits for the master's Start rather than playing from power-on, as the
        // desktop slave loop does immediately after `init`. The conductor's own `init`
        // will typically have called `Context::start`.
        if !is_master {
            mseq_ctx.pause();
            // A BPM set in init is not the master's: it is unknown until a beat is measured.
            mseq_ctx.clear_bpm();
            // Both override what init left in the context.
            conductor.context_changed(&mseq_ctx);
        }

        // The desktop loops run `process_pre_tick` once before waiting for the first
        // tick, so the conductor's first `update` sees step 0. `clock()` runs post-tick
        // first — which is right for every subsequent tick — so without this the first
        // step the conductor ever saw would be 1, silently dropping whatever it plays on
        // the downbeat.
        mseq_ctx.process_pre_tick(&mut conductor, &mut midi_controller);

        // Show something from power-on rather than from the first beat, which a slave only
        // reaches once its master sends clock.
        let display_text = conductor.display_text(&mseq_ctx);
        if update_display::spawn().is_err() {
            warn!("Display update skipped");
        }

        trace!("Init over");

        (
            Shared {
                conductor,
                input_queue,
                sys_queue,
                midi_controller,
                mseq_ctx,
                display_text,
                rtc,
            },
            Local {
                rx,
                clock_period,
                midi_input_handler: MidiInputHandler::new(),
                input_signal_writer,
                sys_signal_writer,
                display,
                is_master,
                midi_tx,
                midi_tx_receiver,
            },
        )
    }

    /// Runs when no other task is ready. Keeps the CPU busy-looping rather than sleeping
    /// so that RTT logging continues to work (WFI would halt the debug interface).
    ///
    /// Also where the firmware stops after `Context::quit`. Halting at the lowest priority
    /// lets the all-notes-off and Stop queued by `MidiController::finish` reach the wire
    /// first, which is what the desktop's final `clock.tick` after `finish` is for. The
    /// one or two bytes still inside USART1 when the queue empties shift out on their
    /// own — `exit` only parks the core, it does not stop the peripheral.
    #[idle]
    fn idle(_: idle::Context) -> ! {
        loop {
            if EXIT_REQUESTED.load(Ordering::Acquire) && TX_IDLE.load(Ordering::Acquire) {
                exit::exit();
            }
        }
    }

    /// Master clock tick — fires on every RTC wakeup interrupt (priority 3).
    ///
    /// Only active in master mode. The RTC wakeup period is set to the current sequencer
    /// tick period and updated whenever the tempo changes. On each tick it runs the
    /// sequencer logic (`clock()`) then reconfigures the RTC wakeup for the next period.
    #[task(binds = RTC_WKUP, priority = 3, local = [clock_period], shared = [conductor, midi_controller, mseq_ctx, display_text, rtc])]
    fn master_clock(mut cx: master_clock::Context) {
        // Clear clock interrupt flag
        cx.shared
            .rtc
            .lock(|rtc| rtc.clear_interrupt(stm32f4xx_hal::rtc::Event::Wakeup));

        clock(
            &mut cx.shared.mseq_ctx,
            &mut cx.shared.midi_controller,
            &mut cx.shared.conductor,
            &mut cx.shared.display_text,
        );

        // If clock changed, update callback timing
        (&mut cx.shared.mseq_ctx, &mut cx.shared.rtc).lock(|mseq_ctx, rtc| {
            if mseq_ctx.get_period_us() as u32 != *cx.local.clock_period {
                *cx.local.clock_period = mseq_ctx.get_period_us() as u32;
            }

            rtc.enable_wakeup(cx.local.clock_period.micros::<1, 1_000_000>().into());
        })
    }

    /// Core sequencer logic shared by master and slave clock tasks.
    ///
    /// Runs post-tick (note-offs from the previous step) then pre-tick (note-ons for the
    /// current step). Every 24 ticks (one beat) it also updates the display text and
    /// spawns `update_display`.
    ///
    /// Generic over the `Mutex` proxies rather than naming the types RTIC generates for
    /// them, so both tick paths pass their own `cx.shared` handles straight through.
    fn clock(
        mseq_ctx: &mut impl Mutex<T = mseq_core::Context>,
        midi_controller: &mut impl Mutex<T = MidiController<MidiOut>>,
        conductor: &mut impl Mutex<T = conductor::UserConductor>,
        display_text: &mut impl Mutex<T = driver::DisplayText>,
    ) {
        trace!("Clock");

        // The conductor has asked to stop and the closing messages are already queued;
        // `idle` is waiting for them to drain.
        if EXIT_REQUESTED.load(Ordering::Acquire) {
            return;
        }

        // mseq logic
        // post tick
        (&mut *mseq_ctx, &mut *midi_controller)
            .lock(|mseq_ctx, midi_controller| mseq_ctx.process_post_tick(midi_controller));

        let mut current_step = 0;
        // pre tick
        (&mut *mseq_ctx, &mut *midi_controller, &mut *conductor).lock(
            |mseq_ctx, midi_controller, conductor| {
                mseq_ctx.process_pre_tick(conductor, midi_controller);
                current_step = mseq_ctx.get_step();
            },
        );

        // Screen is refreshed on each beat
        if current_step % 24 == 1 {
            show(conductor, mseq_ctx, display_text);
        }

        // `Context::quit` stops the sequencer. Both desktop loops break on `is_running`
        // and call `MidiController::finish` (all notes off, then Stop); `idle` halts once
        // those bytes have reached the wire.
        let quitting = (&mut *mseq_ctx, &mut *midi_controller).lock(|mseq_ctx, midi_controller| {
            if mseq_ctx.is_running() {
                return false;
            }
            info!("Sequencer stopped by the conductor");
            midi_controller.finish();
            true
        });
        if quitting {
            EXIT_REQUESTED.store(true, Ordering::Release);
        }
    }

    /// Asks the conductor for the LCD text and spawns `update_display` to show it.
    fn show(
        conductor: &mut impl Mutex<T = conductor::UserConductor>,
        mseq_ctx: &mut impl Mutex<T = mseq_core::Context>,
        display_text: &mut impl Mutex<T = driver::DisplayText>,
    ) {
        (conductor, mseq_ctx, display_text).lock(|conductor, ctx, display_text| {
            *display_text = conductor.display_text(ctx);
        });
        if update_display::spawn().is_err() {
            warn!("Display update skipped");
        }
    }

    /// Number of MIDI clocks in a beat (quarter note): the interval BPM is derived from.
    const CLOCKS_PER_BEAT: u32 = 24;

    /// Number of messages each queue's heap allocation is sized to hold.
    ///
    /// `handle_input` and `slave_transport` drain by building a fresh
    /// `InputQueue::with_capacity(QUEUE_CAPACITY)` and swapping it into the shared queue,
    /// so the priority-4 USART1 ISR pushes into capacity that already exists rather than
    /// calling the allocator. The queues stay unbounded: past this many messages between
    /// drains the ISR grows the allocation as it did before.
    ///
    /// Each swap leaves two allocations live for its queue, and `slave_transport` can
    /// preempt `handle_input` mid-drain, so at worst four overlap -- a small fraction of
    /// `heap::HEAP_SIZE`. 64 is generous: filling one would mean its consumer had not run
    /// for tens of milliseconds, which a larger capacity would not fix.
    const QUEUE_CAPACITY: usize = 64;

    /// Reads the RTC as a tick count within the current minute, with the number of ticks
    /// in a second.
    ///
    /// `RTC_SSR` counts down from `prediv_s` once per second, so pairing it with the
    /// seconds field gives a count that rises monotonically and wraps every minute. The
    /// register sequence mirrors `Rtc::get_datetime`: the HAL leaves `BYPSHAD` clear, so
    /// the shadow registers must be synchronised (RSF) before reading, `RTC_DR` must be
    /// read to release the lock that reading `RTC_SSR` takes on them, and RSF must be
    /// cleared so the next call samples afresh.
    fn rtc_ticks(rtc: &mut Rtc) -> (u32, u32) {
        while rtc.regs.isr().read().rsf().bit_is_clear() {}
        let ss = u32::from(rtc.regs.ssr().read().ss().bits());
        let tr = rtc.regs.tr().read();
        let _ = rtc.regs.dr().read();
        rtc.regs.isr().modify(|_, w| w.rsf().clear_bit());

        let prediv_s = u32::from(rtc.regs.prer().read().prediv_s().bits());
        let ticks_per_second = prediv_s + 1;
        let seconds = u32::from(tr.st().bits()) * 10 + u32::from(tr.su().bits());
        (
            seconds * ticks_per_second + (prediv_s - ss.min(prediv_s)),
            ticks_per_second,
        )
    }

    /// Slave-mode transport and clock handling (priority 3, async).
    ///
    /// Waits on `sys_signal`, drains `sys_queue` in a single pass and applies the batch in
    /// arrival order, mirroring the slave run loop of the desktop platform layer.
    /// Start/Stop/Continue are flushed immediately: the master stops clocking us across a
    /// transport change, so waiting for the next `process_pre_tick` would strand the queued
    /// Stop and leave notes hanging.
    ///
    /// One queue with one consumer is what keeps transport ordered. RTIC polls the tasks of
    /// a dispatcher in a fixed compile-time order rather than arrival order, so a
    /// task-per-message design can apply a Stop/Start pair backwards, and `spawn` onto a
    /// task that is still allocated drops the message outright.
    ///
    /// Several Clocks in one batch collapse to a single tick, as they do on the desktop.
    ///
    /// The tempo is the master's, measured over each beat of clock (see [`BpmMeter`]). It is
    /// unknown until the first beat is measured, and again `CLOCK_TIMEOUT` after the last
    /// Clock. Changes to the context that no tick follows (a transport message, the clock
    /// stopping) are reported through `Conductor::context_changed`, and shown on the LCD.
    #[task(
        priority = 3,
        shared = [conductor, midi_controller, mseq_ctx, display_text, sys_queue, rtc],
    )]
    async fn slave_transport(
        mut cx: slave_transport::Context,
        mut sys_signal_reader: SignalReader<'static, ()>,
    ) {
        let mut meter = BpmMeter::default();
        // When the last Clock arrived, while the external clock is running.
        let mut last_clock: Option<<Mono as Monotonic>::Instant> = None;
        loop {
            match last_clock {
                None => sys_signal_reader.wait().await,
                Some(clock) => {
                    let deadline = clock + CLOCK_TIMEOUT;
                    if Mono::timeout_at(deadline, sys_signal_reader.wait())
                        .await
                        .is_err()
                    {
                        // The external clock stopped: the BPM is unknown until it runs for a
                        // beat again.
                        last_clock = None;
                        meter.reset();
                        (&mut cx.shared.mseq_ctx, &mut cx.shared.conductor).lock(
                            |ctx, conductor| {
                                ctx.clear_bpm();
                                // No update runs until the clock is back, so tell the
                                // conductor now.
                                conductor.context_changed(ctx);
                            },
                        );
                        show(
                            &mut cx.shared.conductor,
                            &mut cx.shared.mseq_ctx,
                            &mut cx.shared.display_text,
                        );
                        continue;
                    }
                }
            }

            // Allocate before taking the lock: locking `sys_queue` raises to the ceiling of
            // the priority-4 ISR that shares it, so allocating inside would run masked.
            let mut batch = InputQueue::with_capacity(QUEUE_CAPACITY);
            cx.shared
                .sys_queue
                .lock(|queue| core::mem::swap(queue, &mut batch));

            let mut applied_transport = false;
            let mut saw_clock = false;

            (
                &mut cx.shared.mseq_ctx,
                &mut cx.shared.midi_controller,
                &mut cx.shared.conductor,
            )
                .lock(|ctx, controller, conductor| {
                    for message in batch {
                        match message {
                            MidiMessage::Clock => saw_clock = true,
                            MidiMessage::Start => {
                                ctx.start();
                                applied_transport = true;
                            }
                            MidiMessage::Stop => {
                                ctx.pause();
                                applied_transport = true;
                            }
                            MidiMessage::Continue => {
                                ctx.resume();
                                applied_transport = true;
                            }
                            _ => warn!("Non-transport message in the transport queue"),
                        }
                    }
                    if applied_transport {
                        ctx.flush_sys_instructions(controller);
                        // A master that stops its clock on stop sends no Clock after it, so
                        // no update would see the transport change.
                        conductor.context_changed(ctx);
                    }
                });
            if applied_transport {
                show(
                    &mut cx.shared.conductor,
                    &mut cx.shared.mseq_ctx,
                    &mut cx.shared.display_text,
                );
            }

            if !saw_clock {
                continue;
            }
            last_clock = Some(Mono::now());

            // Derive the master's tempo from the wall time of one beat, off the same
            // LSE-backed RTC that generates the clock in master mode. Set before the tick, as
            // the desktop does, so that this tick's update sees it.
            let (ticks, ticks_per_second) = cx.shared.rtc.lock(rtc_ticks);
            if let Some(bpm) = meter.clock(ticks, ticks_per_second) {
                cx.shared.mseq_ctx.lock(|ctx| ctx.set_bpm(bpm));
            }

            clock(
                &mut cx.shared.mseq_ctx,
                &mut cx.shared.midi_controller,
                &mut cx.shared.conductor,
                &mut cx.shared.display_text,
            );
        }
    }

    /// How long the external clock can go without a pulse before its tempo is unknown again:
    /// the desktop's value.
    const CLOCK_TIMEOUT: <Mono as Monotonic>::Duration = <Mono as Monotonic>::Duration::millis(500);

    /// Measures the master's tempo over each beat of clock, as the desktop slave loop does:
    /// the first Clock opens a beat, and the one `CLOCKS_PER_BEAT` later closes it with a
    /// reading.
    #[derive(Default)]
    struct BpmMeter {
        /// RTC ticks (see [`rtc_ticks`]) at the Clock that opened the current beat, if one
        /// did.
        start: Option<u32>,
        /// Number of Clocks received since `start`.
        clocks: u32,
    }

    impl BpmMeter {
        /// Records a Clock received at `ticks`. Returns the BPM on the Clock that ends a beat,
        /// if it is in range (1 to 255): an out-of-range reading leaves the BPM as it was.
        fn clock(&mut self, ticks: u32, ticks_per_second: u32) -> Option<u8> {
            let Some(start) = self.start else {
                // The first Clock only opens the beat.
                self.start = Some(ticks);
                self.clocks = 0;
                return None;
            };
            self.clocks += 1;
            if self.clocks < CLOCKS_PER_BEAT {
                return None;
            }
            self.start = Some(ticks);
            self.clocks = 0;
            // The RTC count wraps every minute, and a beat in range is shorter than that.
            let wrap = 60 * ticks_per_second;
            let elapsed_ms = ((ticks + wrap - start) % wrap) * 1000 / ticks_per_second;
            60_000u32
                .checked_div(elapsed_ms)
                .and_then(|bpm| u8::try_from(bpm).ok())
                .filter(|&bpm| bpm >= 1)
        }

        /// Forgets the current beat: the next Clock opens a new one.
        fn reset(&mut self) {
            *self = Self::default();
        }
    }

    /// USART1 interrupt — highest priority task (priority 4).
    ///
    /// Handles both directions of USART1.
    ///
    /// On RX it passes each received byte to `MidiInputHandler`, which accumulates bytes
    /// into complete MIDI messages. Once a message is assembled it is queued and its
    /// consumer woken:
    /// - Transport (Clock, Start, Stop, Continue) goes to `sys_queue`, drained by
    ///   `slave_transport`. In master mode we generate our own clock and transport, so
    ///   incoming ones are dropped with a warning — the desktop platform layer likewise
    ///   discards transport arriving on an input that is not the clock source.
    /// - Everything else (NoteOn, NoteOff, CC, PC) goes to `input_queue` for
    ///   `handle_input`.
    ///
    /// On TX it hands USART1 the next byte from the queue `MidiOut::send_bytes` fills,
    /// one per TXE interrupt, and unlistens TXE when the queue runs dry so the handler
    /// stops firing. All of `CR1` is written from here and nowhere else: `listen` and
    /// `unlisten` are a read-modify-write, and `send_bytes` runs at a lower priority, so
    /// it only queues and pends this handler.
    #[task(binds = USART1, priority = 4, local=[rx, midi_tx, midi_tx_receiver, midi_input_handler, input_signal_writer, sys_signal_writer, is_master], shared = [input_queue, sys_queue])]
    fn midi_int(mut cx: midi_int::Context) {
        // TX first: it is a fixed handful of instructions, and getting the next byte into
        // the shift register promptly is what keeps the outgoing clock steady.
        if cx.local.midi_tx.is_tx_empty() {
            match cx.local.midi_tx_receiver.try_recv() {
                Ok(byte) => {
                    // Infallible here: the only error `write` can return is `WouldBlock`,
                    // which means TXE is clear, and we have just checked that it is set.
                    let _ = cx.local.midi_tx.write(byte);
                    cx.local.midi_tx.listen();
                }
                Err(_) => {
                    // Nothing left to send. The byte just written is still shifting out,
                    // but it leaves on its own from here.
                    cx.local.midi_tx.unlisten();
                    TX_IDLE.store(true, Ordering::Release);
                }
            }
        }

        // `send_bytes` pends this handler, so a byte has not necessarily arrived.
        if !cx.local.rx.is_rx_not_empty() {
            return;
        }

        let byte = match cx.local.rx.read() {
            Ok(b) => b,
            Err(_) => {
                error!("Serial error");
                return;
            }
        };
        debug!("{byte} received");

        let Some(midi_message) = cx.local.midi_input_handler.process_byte(byte) else {
            return;
        };

        if midi_message.is_transport() {
            if *cx.local.is_master {
                warn!("Received {midi_message:?} but mode is set to master");
                return;
            }
            cx.shared
                .sys_queue
                .lock(|sys_queue| sys_queue.push_back(midi_message));
            cx.local.sys_signal_writer.write(());
        } else {
            cx.shared
                .input_queue
                .lock(|input_queue| input_queue.push_back(midi_message));
            cx.local.input_signal_writer.write(());
        }
    }

    /// Processes queued MIDI input messages (priority 2, async).
    ///
    /// Waits on `input_signal`, then atomically drains the entire `input_queue` in one
    /// pass and forwards all messages to `mseq_ctx.handle_input`. Using a signal rather
    /// than a channel ensures that any number of messages queued between wake-ups are
    /// always processed in a single invocation.
    #[task(priority = 2, shared = [mseq_ctx, conductor, midi_controller, input_queue])]
    async fn handle_input(
        mut cx: handle_input::Context,
        mut input_signal_reader: SignalReader<'static, ()>,
    ) {
        let ctx = &mut cx.shared.mseq_ctx;
        let conductor = &mut cx.shared.conductor;
        let controller = &mut cx.shared.midi_controller;
        let input_queue = &mut cx.shared.input_queue;

        loop {
            input_signal_reader.wait().await;

            // Allocate before taking the lock: locking `input_queue` raises to the
            // ceiling of the priority-4 ISR that shares it. Swapping rather than taking
            // leaves the ISR a queue that already has capacity, so `push_back` does not
            // call the allocator from inside the interrupt.
            let mut batch = InputQueue::with_capacity(QUEUE_CAPACITY);
            input_queue.lock(|queue| core::mem::swap(queue, &mut batch));
            (&mut *ctx, &mut *conductor, &mut *controller).lock(
                |mseq_ctx, conductor, controller| {
                    mseq_ctx.handle_input(0, conductor, controller, batch)
                },
            );
        }
    }

    /// Refreshes the LCD display (priority 1, async).
    ///
    /// Spawned by `clock()` once per beat (every 24 ticks). Reads the latest
    /// `display_text` computed by the conductor and pushes it to the I2C LCD driver.
    /// Runs at the lowest priority so it never delays time-critical tasks; if a spawn
    /// is missed because a previous update is still running it is silently skipped.
    #[task(priority = 1, local = [display], shared = [display_text])]
    async fn update_display(mut cx: update_display::Context) {
        if let Some(display) = cx.local.display.as_mut() {
            cx.shared
                .display_text
                .lock(|display_text| display.update(display_text))
        }
    }
}
