//! The MSeq board's kernel: runs an app on the board (STM32F413CHU6, 25 MHz HSE crystal,
//! 32.768 kHz LSE crystal), as the desktop runner runs it on desktop mseq: the same steps of
//! mseq_core in the same order, in master mode (`run_master`) or in slave mode (`run_slave`), with
//! the app's store on the NOR flash and its screen text on the OLED.
//!
//! Built for the board's target only. The app's firmware names the app with [`run!`](crate::run),
//! and the kernel brings the rest: the RTIC tasks below, the allocator, the logger (RTT) and the
//! panic handler, which logs a panic, turns the notes off and shows the panic on the OLED.
//!
//! ## Hardware
//!
//! | Function | Pins | Peripheral |
//! |---|---|---|
//! | MIDI IN, input 0 | PA3 | USART2 RX |
//! | MIDI SYNC, input 1 | PB3 | USART1 RX |
//! | USB MIDI, input 2: USB-C host port USB2, from the v1.1 board | PA11 D-, PA12 D+, PB9 power on, PB5 power fault, PB8 device plugged in, PA5 LED | OTG_FS |
//! | MIDI OUT | PA15 | USART1 TX |
//! | MIDI THRU | | Copies MIDI SYNC in hardware |
//! | Master/slave switch (SW3) | PA1 | MST pulls it low, SLV high |
//! | NOR flash (W25Q16JV, 2 MiB), the store | PB13 SCK, PB14 MISO, PB15 MOSI, PB12 CS | SPI2 |
//! | FRAM (MB85RS256B), unused | PB10 CS, pulled up | SPI2 |
//! | Screen (SSD1309 OLED, 128 × 64, header J1) | PB6 SCL, PB7 SDA | I2C1, 400 kHz, pulled up on the module |
//! | USB-C serial (CP2102N), to flash through the bootloader | PA9 TX, PA10 RX | USART1 |
//!
//! Clocks: the 25 MHz HSE crystal makes the 96 MHz system clock (and the 48 MHz of the RNG and of
//! USB), and the 32.768 kHz LSE crystal drives the RTC, the sequencer's time base. TIM5 times the
//! log and embassy's USB host.
//!
//! ## Boot
//!
//! `init`, with interrupts disabled, sets up the clocks and the logs, and reads the mode and the
//! seed. It then sets up the OLED and plays the boot animation on it, about 1.2 s: a Lissajous
//! figure that turns into the nut of the MF Room logo, over the app's name and version. Its last
//! frame stays up while `init` mounts the store, builds the app and calls its `init`, and starts
//! the clock, until the `screen` task replaces it with the app's screen.
//!
//! ## Tasks
//!
//! | Task | Priority | Kind | Description |
//! |---|---|---|---|
//! | `midi1` | 4 | USART1 | MIDI SYNC: parses the bytes into messages and queues them. MIDI OUT: hands USART1 the queued bytes |
//! | `midi2` | 4 | USART2 | MIDI IN: parses the bytes into messages and queues them |
//! | `master_clock` | 3 | RTC_WKUP | Master mode: ticks the sequencer |
//! | `slave_transport` | 3 | async | Slave mode: picks the clock source, applies its transport, ticks on its Clock, measures its BPM, and clears it 500 ms after its last Clock |
//! | `usb_interrupt` | 3 | OTG_FS | USB MIDI: embassy's OTG_FS driver |
//! | `handle_input` | 2 | async | Hands the app the channel messages of the inputs |
//! | `usb_midi` | 2 | async | USB MIDI: enumerates the device, parses its packets into messages and queues them, and flashes its LED |
//! | `clock` | 2 | TIM5 | Counts the overflows of the logs' clock, every 71.6 minutes, and wakes embassy-time's timers |
//! | `flush` | 1 | DMA1_STREAM1 | Writes the store's changes to the NOR flash. A spare interrupt: no DMA is used |
//! | `screen` | 1 | async | Draws the app's screen text when it changes, and sends the OLED the bytes that changed |
//! | `report_losses` | 1 | async | Logs what the MIDI inputs lost (bad bytes, dropped messages), once a second at most |
//! | `shutdown` | 1 | async | Once the app quit: flushes the store, lets MIDI OUT drain, and halts |
//! | `idle` | 0 | | Busy loop keeping the debug interface alive |
//!
//! The app, its store, its context and the MIDI controller are one resource, `seq`, as the desktop
//! keeps them behind one lock. Its ceiling is 3: the MIDI interrupts share nothing with the app,
//! so it can never delay them.
//!
//! ## MIDI input
//!
//! ```text
//! USART1 / USART2 RX byte                 USB MIDI packet
//!   └─► midi1 / midi2 (priority 4)          └─► usb_midi (priority 2)
//!         └─ the bytes parsed into messages, queued with the input's id
//!               ├─ Transport (Clock, Start, Stop, Continue), in slave mode
//!               │     └─► transport channel ─► slave_transport (priority 3)
//!               │           ├─ of the clock source: the first input to send transport, until
//!               │           │  500 ms after its last Clock
//!               │           │     └─► seq.clock() on a Clock, seq.transport() on Start, Stop,
//!               │           │         Continue
//!               │           └─ of the other inputs: dropped
//!               ├─ Transport in master mode: dropped, as the desktop drops it from inputs that
//!               │  are not the clock source
//!               └─ Channel messages (note, CC, PC, pitch bend)
//!                     └─► input channel ─► handle_input (priority 2)
//!                           └─► seq.handle_input()
//! ```
//!
//! `handle_input` takes whatever is queued when it wakes up, in batches of one input's messages, as
//! the desktop takes a whole queue. `slave_transport` takes the transport one message at a time,
//! so that each Clock plays a step.
//!
//! ## MIDI output
//!
//! ```text
//! master_clock (RTC wakeup)  ─or─  slave_transport (the clock source's Clock)
//!   └─► seq.tick(): post-tick, then pre-tick  ─or─  seq.clock(): the Clock, update, its notes
//!         └─► MidiController ─► MidiOut: whole messages into a queue, then USART1 pended
//!               └─► midi1 (priority 4): OutPort::on_interrupt, one byte per TXE interrupt
//! ```

mod chip;
mod exit;
mod heap;
mod hosting;
// The MIDI data's path, from the inputs through its buffers and tasks to MIDI OUT, is drawn
// in docs/data_path.tex.
mod midi;
mod oled;
mod options;
mod panic;
mod rtc_clock;
mod rtt_logger;
mod sequencer;
mod shelf;
mod splash;
mod time;
mod usb;

/// Runs the app `$app`, a type that implements [`App`](crate::App) for any backend, on the board:
/// in place of `main`, in a `no_std`, `no_main` binary.
///
/// The app must be `Send` and `'static`, as on the desktop.
///
/// An app is one crate, for both targets: its library implements [`App`](crate::App), and its
/// `main.rs` runs it on either. The library is built without std for the board: `#![no_std]`, with
/// `extern crate alloc;` for `String`, `Vec` and `format!`.
///
/// ```ignore
/// #![cfg_attr(target_os = "none", no_std, no_main)]
///
/// #[cfg(target_os = "none")]
/// mseq_rt::run!(my_seq::MySeq);
///
/// #[cfg(not(target_os = "none"))]
/// fn main() -> Result<(), mseq_rt::desktop::Error> {
///     use mseq_rt::desktop::{self, Config, Ignore, MidiInParam};
///     let input = MidiInParam { ignore: Ignore::Time, port: None, slave: false };
///     let config = Config::new("store");
///     desktop::run::<my_seq::MySeq>(config, None, vec![input])
/// }
/// ```
///
/// For the board, the app's `.cargo/config.toml` links the firmware with flip-link and `-Tlink.x`
/// (this crate provides `memory.x`), and a profile of its own builds it with LTO: cargo takes
/// neither from a dependency. [mseq_app_template](https://github.com/MF-Room/mseq_app_template)
/// has both, and writes the firmware to the board through its USB-C port. The repository's
/// [`demo/`](https://github.com/MF-Room/mseq_rt/tree/main/demo) is such an app.
#[macro_export]
macro_rules! run {
    ($app:ty) => {
        /// What the kernel calls, by this name, to build the app.
        #[unsafe(no_mangle)]
        fn __mseq_rt_new(
            store: $crate::board::__private::Shelf,
            platform: $crate::host::Platform,
        ) -> $crate::board::__private::BoardApp {
            $crate::board::__private::host::<$app>(store, platform)
        }

        /// What the kernel calls, by this name, for its boot banner: expanded here, `env!` reads
        /// the app's package.
        #[unsafe(no_mangle)]
        fn __mseq_rt_package() -> $crate::board::__private::Package {
            $crate::board::__private::Package {
                name: env!("CARGO_PKG_NAME"),
                version: env!("CARGO_PKG_VERSION"),
            }
        }
    };
}

/// For [`run!`] only.
#[doc(hidden)]
pub mod __private {
    pub use crate::board::hosting::{BoardApp, DynApp, Package, host};
    pub use crate::board::shelf::Shelf;
}

#[rtic::app(
    device = stm32f4xx_hal::pac,
    peripherals = true,
    dispatchers = [ADC, DMA1_STREAM0, DMA2_STREAM5],
)]
mod app {
    use alloc::format;

    use log::{info, trace, warn};
    use mseq_core::{InputQueue, MidiMessage};
    use mseq_drivers::canvas::Canvas;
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

    use crate::board::hosting::{self, BoardApp};
    use crate::board::midi;
    use crate::board::midi::input::{
        self, INPUT_CAPACITY, InPort, InputReceiver, InputSender, TRANSPORT_CAPACITY,
        TransportReceiver, TransportSender,
    };
    use crate::board::midi::output::{self, MidiOut, OutPort, OutQueue};
    use crate::board::rtc_clock::{self, MasterClock, Timestamp};
    use crate::board::rtt_logger::{LOG_LEVEL, RttLogger};
    use crate::board::sequencer::{Sequencer, Step};
    use crate::board::splash::Splash;
    use crate::board::{chip, exit, heap, oled, options, panic, shelf, time, usb};
    use crate::host::Platform;
    use crate::input::{MIDI_IN, MIDI_SYNC};
    use crate::{Mode, text_lines};

    // SysTick at 100 Hz, for the timeout of `slave_transport` and the screen's refresh, which
    // 10 ms suit. The sequencer's clock runs off the RTC, and the logs' off TIM5.
    systick_monotonic!(Mono, 100);

    /// The interrupt that the `flush` task binds.
    const FLUSH_INTERRUPT: pac::Interrupt = pac::Interrupt::DMA1_STREAM1;

    /// How long the clock source can go without a Clock before its tempo is unknown again, and
    /// another input can be the clock source: the desktop's value.
    const CLOCK_TIMEOUT: <Mono as Timebase>::Duration =
        <Mono as Timebase>::Duration::from_millis(500);

    /// How often the screen task checks the app's screen for a change.
    const SCREEN_PERIOD: <Mono as Timebase>::Duration =
        <Mono as Timebase>::Duration::from_millis(50);

    /// How often, at most, what the MIDI inputs lost is reported.
    const LOSS_REPORT_PERIOD: <Mono as Timebase>::Duration =
        <Mono as Timebase>::Duration::from_secs(1);

    #[shared]
    struct Shared {
        seq: Sequencer<BoardApp>,
    }

    #[local]
    struct Local {
        in1: InPort<USART1>,
        in2: InPort<USART2>,
        out: OutPort,
        /// `Some` in master mode.
        master: Option<MasterClock>,
        /// `None` without an OLED module.
        panel: Option<oled::Panel>,
    }

    #[init(local = [
        logger: RttLogger = RttLogger::new(LOG_LEVEL),
        out_queue: OutQueue = OutQueue::new(),
    ])]
    fn init(cx: init::Context) -> (Shared, Local) {
        RttLogger::init(cx.local.logger);
        heap::init();

        let mut dp = cx.device;
        let reset_cause = chip::take_reset_cause(&dp.RCC);
        // With the 48 MHz the RNG needs, 96 MHz is what the PLL makes of the HSE.
        let mut rcc = dp.RCC.freeze(
            rcc::Config::hse(25.MHz())
                .sysclk(96.MHz())
                .require_pll48clk(),
        );
        time::start(dp.TIM5, &mut rcc);
        Mono::start(cx.core.SYST, rcc.clocks.sysclk().raw());
        let app = hosting::package();
        info!(
            target: "kernel",
            "{} {} running {} {}",
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
            app.name,
            app.version
        );
        info!(
            target: "kernel",
            "STM32F413 {}, reset: {reset_cause}",
            chip::UniqueId
        );
        let gpioa = dp.GPIOA.split(&mut rcc);
        let gpiob = dp.GPIOB.split(&mut rcc);

        let (mode, mode_from) = match options::MODE {
            Some(mode) => (mode, "MSEQ_MODE"),
            None => (switch_mode(gpioa.pa1), "SW3"),
        };
        let (seed, seed_from) = match options::SEED {
            Some(seed) => (seed, "MSEQ_SEED"),
            None => (dp.RNG.constrain(&mut rcc).next_u64(), "the RNG"),
        };
        info!(
            target: "kernel",
            "{mode:?} mode from {mode_from}, seed {seed:#018x} from {seed_from}"
        );

        // The screen, and the boot animation, whose last frame stays up while the store mounts.
        let mut delay = cx.core.DWT.constrain(cx.core.DCB, &rcc.clocks).delay();
        let mut panel =
            oled::bus(dp.I2C1, gpiob.pb6, gpiob.pb7, &mut rcc, &mut delay).and_then(oled::connect);
        if let Some(panel) = panel.as_mut() {
            let caption = format!("{} {}", app.name, app.version);
            oled::play(panel, Splash::new(seed, &caption));
            // From here, a panic shows on the screen.
            panic::screen_ready(rcc.clocks);
        }

        // MIDI
        let serial: Serial<USART1> = Serial::new(
            dp.USART1,
            (gpioa.pa15.into_alternate(), gpiob.pb3.into_alternate()),
            midi::serial_config(),
            &mut rcc,
        )
        .expect("USART1 for MIDI SYNC and MIDI OUT");
        let (tx, rx1) = serial.split();
        let rx2: Rx<USART2> = Serial::rx(
            dp.USART2,
            gpioa.pa3.into_alternate(),
            midi::serial_config(),
            &mut rcc,
        )
        .expect("USART2 for MIDI IN");
        let usb = usb::init(
            usb::Pins {
                dm: gpioa.pa11,
                dp: gpioa.pa12,
                power: gpiob.pb9,
                fault: gpiob.pb5,
                sink: gpiob.pb8,
                led: gpioa.pa5,
            },
            &rcc.clocks,
        );
        let (inputs, inputs_rx) = make_channel!((usize, MidiMessage), INPUT_CAPACITY);
        let (transport, transport_rx) = make_channel!((usize, MidiMessage), TRANSPORT_CAPACITY);
        let (out_producer, out_consumer) = cx.local.out_queue.split();

        // The store, which the app takes.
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
        let app = hosting::new_app(shelf, Platform::new(request_flush, mode, seed));
        let seq = Sequencer::new(app, MidiOut::new(out_producer), mode);

        // The clock, last: the app's `init` may have set the BPM.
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
        spawned(usb_midi::spawn(usb, inputs.clone(), transport.clone()));
        spawned(screen::spawn());
        spawned(report_losses::spawn());
        info!(
            target: "kernel",
            "Ready, heap {} of {} bytes used",
            heap::used(),
            crate::HEAP_SIZE
        );

        (
            Shared { seq },
            Local {
                in1: InPort::new(rx1, MIDI_SYNC, inputs.clone(), transport.clone()),
                in2: InPort::new(rx2, MIDI_IN, inputs, transport),
                out: OutPort::new(tx, out_consumer),
                master,
                panel,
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

    /// Master mode: one tick per RTC wakeup, at the app's BPM.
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

    /// Slave mode: applies the transport of the clock source message by message, in arrival
    /// order: each Clock plays a step.
    ///
    /// The clock source is the first input to send transport. It stays the source until
    /// `CLOCK_TIMEOUT` after its last Clock, or after its first transport if no Clock follows. The
    /// transport of the other inputs is dropped meanwhile.
    ///
    /// The tempo is the master's, measured over each beat of clock. It is unknown until the first
    /// beat is measured, and again `CLOCK_TIMEOUT` after the last Clock.
    #[task(priority = 3, shared = [seq])]
    async fn slave_transport(
        mut cx: slave_transport::Context,
        mut transport: TransportReceiver,
        mut rtc: Rtc,
    ) {
        // The clock source, and when it was chosen.
        let mut source = None;
        // When its last Clock arrived, while it runs.
        let mut last_clock = None;
        loop {
            let received = match last_clock.or(source.map(|(_, at)| at)) {
                None => transport.recv().await,
                Some(at) => match Mono::timeout_at(at + CLOCK_TIMEOUT, transport.recv()).await {
                    Ok(received) => received,
                    Err(_) => {
                        if last_clock.take().is_some() {
                            cx.shared.seq.lock(Sequencer::clock_stopped);
                        }
                        source = None;
                        continue;
                    }
                },
            };
            // The inputs keep their senders for good.
            let Ok((input_id, message)) = received else {
                return;
            };
            match source {
                Some((id, _)) if id != input_id => continue,
                Some(_) => {}
                None => {
                    info!(target: "clock", "Clock source: {}", midi::name(input_id));
                    source = Some((input_id, Mono::now()));
                }
            }
            if message != MidiMessage::Clock {
                cx.shared.seq.lock(|seq| seq.transport(message));
                continue;
            }
            last_clock = Some(Mono::now());
            let received = Timestamp::now(&mut rtc);
            if cx.shared.seq.lock(|seq| seq.clock(received)) == Step::Quit {
                spawned(shutdown::spawn());
                return;
            }
        }
    }

    /// Hands the app the channel messages of the inputs: what each input queued by the time this
    /// runs, in one batch, as the desktop takes an input's whole queue.
    #[task(priority = 2, shared = [seq])]
    async fn handle_input(mut cx: handle_input::Context, mut inputs: InputReceiver) {
        // A message of another input, which ended the last batch.
        let mut next = None;
        loop {
            let (id, first) = match next.take() {
                Some(message) => message,
                // The inputs keep their senders for good.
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

    /// Draws the app's screen text on the canvas when it changes, and sends the OLED the bytes
    /// that changed. The text is taken under the lock, and drawn and sent outside of it. A failed
    /// send is tried again every period. The first send replaces the boot animation's last frame.
    #[task(priority = 1, local = [canvas: Canvas = Canvas::new(), panel], shared = [seq])]
    async fn screen(mut cx: screen::Context) {
        // In place: the panel holds a copy of the controller's RAM, 1 KiB.
        let panel = cx.local.panel;
        let mut shown = None;
        let mut sent = false;
        let mut failing = false;
        let mut next = Mono::now();
        loop {
            let text = cx.shared.seq.lock(|seq| seq.app().screen(seq.context()));
            if shown.as_ref() != Some(&text) {
                cx.local.canvas.draw_lines(text_lines(&text));
                shown = Some(text);
                sent = false;
            }
            if let Some(panel) = panel.as_mut()
                && !sent
            {
                match panel.show(cx.local.canvas.frame()) {
                    Ok(bytes) => {
                        trace!(target: "screen", "Sent {bytes} bytes");
                        if failing {
                            info!(target: "screen", "Sending again");
                        }
                        sent = true;
                        failing = false;
                    }
                    Err(e) => {
                        if !failing {
                            warn!(target: "screen", "Send failed: {e:?}, trying again");
                        }
                        failing = true;
                    }
                }
            }
            next += SCREEN_PERIOD;
            Mono::delay_until(next).await;
        }
    }

    /// Once the app quit, as the desktop returns from `run`: writes the store's changes,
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
        input::report_losses();
        info!(target: "kernel", "Halted");
        exit::exit();
    }

    /// Counts the overflows of the uptime clock, which timestamps the logs, and wakes the timers
    /// of embassy's USB host. Above the store's flush, which would delay them.
    #[task(binds = TIM5, priority = 2)]
    fn clock(_: clock::Context) {
        time::on_interrupt();
    }

    /// USB MIDI's OTG_FS interrupt, for embassy's driver.
    #[task(binds = OTG_FS, priority = 3)]
    fn usb_interrupt(_: usb_interrupt::Context) {
        usb::on_interrupt();
    }

    /// Serves USB MIDI, its devices one after the other: queues their messages as the input
    /// `USB_MIDI`, and their transport in slave mode.
    #[task(priority = 2)]
    async fn usb_midi(
        _: usb_midi::Context,
        port: usb::Port,
        inputs: InputSender,
        transport: Option<TransportSender>,
    ) {
        usb::run(port, inputs, transport).await
    }

    /// Reports what the MIDI inputs lost, once a second at most: their interrupts only count it,
    /// since logging there would delay every other interrupt.
    #[task(priority = 1)]
    async fn report_losses(_: report_losses::Context) {
        let mut next = Mono::now();
        loop {
            next += LOSS_REPORT_PERIOD;
            Mono::delay_until(next).await;
            input::report_losses();
        }
    }
}
