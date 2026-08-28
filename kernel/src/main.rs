//! # Kernel
//!
//! RTIC-based firmware kernel for the MIDI sequencer.
//! Runs on STM32F413CHU6 with a 25 MHz HSE crystal and a 32.768 kHz LSE crystal for the RTC.
//!
//! ## Task summary
//!
//! | Task | Priority | Kind | Description |
//! |---|---|---|---|
//! | `midi_int` | 4 | hardware (USART1) | Receives bytes, assembles MIDI messages, dispatches transport commands or queues note/CC input |
//! | `master_clock` | 3 | hardware (RTC_WKUP) | Drives sequencer ticks from the RTC in master mode |
//! | `slave_clock` | 3 | async | Advances the sequencer by one tick on each incoming MIDI Clock byte (slave mode) |
//! | `slave_start` | 3 | async | Starts the sequencer on MIDI Start (slave mode) |
//! | `slave_stop` | 3 | async | Pauses the sequencer on MIDI Stop (slave mode) |
//! | `slave_continue` | 3 | async | Resumes the sequencer on MIDI Continue (slave mode) |
//! | `midi_dma_tx` | 3 | hardware (DMA2_STREAM7) | Drains the TX software queue and sends bytes to USART1 via DMA |
//! | `handle_input` | 2 | async | Woken by signal, drains the MIDI input queue and forwards messages to the sequencer |
//! | `update_display` | 1 | async | Refreshes the LCD once per beat |
//! | `idle` | 0 | hardware | Busy-loop keeping the debug interface alive |
//!
//! ## MIDI Input
//!
//! ```text
//! USART1 RX byte
//!   └─► midi_int (USART1 IRQ, priority 4)
//!         └─► MidiInputHandler::process_byte()   [accumulates raw bytes into MIDI messages]
//!               ├─ Real-time (Clock/Start/Stop/Continue)
//!               │     └─► slave_clock / slave_start / slave_stop / slave_continue  (priority 3)
//!               │           └─► clock() / mseq_ctx.start|pause|resume()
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
//! `input_queue` is a shared deque. `input_signal` is an overwriting signal (not a
//! channel) so that any number of messages arriving before `handle_input` wakes up
//! result in a single wake-up that drains everything at once.
//!
//! ## MIDI Output
//!
//! ```text
//! master_clock (RTC_WKUP IRQ, priority 3)  ─or─  slave_clock (priority 3)
//!   └─► clock()
//!         └─► mseq_ctx.process_post_tick / process_pre_tick
//!               └─► midi_controller.send_*(...)
//!                     └─► MidiOut::send_bytes()
//!                           ├─► channel.try_send(byte)  ×N   [64-byte software queue]
//!                           └─► NVIC::pend(DMA2_STREAM7)     [wake DMA task]
//!                                 └─► midi_dma_tx (DMA2_STREAM7 IRQ, priority 3)
//!                                       ├─ [handle previous transfer completion if any]
//!                                       ├─ dequeue up to 8 bytes → MIDI_TX_BUF
//!                                       └─ Transfer::init_memory_to_peripheral()
//!                                             └─► DMA2 Stream7 Ch4 → USART1 DR
//!                                                   └─► [on TC IRQ] midi_dma_tx fires again
//!                                                         └─► [send next batch if pending]
//! ```
//!
//! `MidiOut::send_bytes` returns immediately — bytes are queued and transmitted in the
//! background by DMA without stalling the clock task. The DMA fires at most one 8-byte
//! transfer at a time; if more bytes are queued they are sent in subsequent transfers
//! triggered by the transfer-complete interrupt.

#![no_main]
#![no_std]

extern crate alloc;
mod heap;
mod midi_connection;
mod midi_input;
mod rtt_logger;

use panic_rtt_target as _;

// Static buffer for DMA TX — only accessed from the DMA2_STREAM7 task and the DMA controller.
static mut MIDI_TX_BUF: [u8; 8] = [0u8; 8];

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
    use rtic::mutex_prelude::TupleExt02;
    use rtic::mutex_prelude::TupleExt03;
    use rtic_monotonics::systick::prelude::*;
    use rtic_sync::{
        channel::Receiver,
        make_channel, make_signal,
        signal::{SignalReader, SignalWriter},
    };
    use stm32f4xx_hal::{
        dma::{
            DmaFlag, MemoryToPeripheral, StreamX, StreamsTuple, Transfer,
            config::DmaConfig as StreamDmaConfig, traits::DmaFlagExt,
        },
        pac::USART1,
        prelude::*,
        rcc,
        rtc::Rtc,
        serial::{
            Config, Rx, Serial, Tx,
            config::{DmaConfig, StopBits::STOP1},
        },
    };

    type MidiTxTransfer = Transfer<
        StreamX<stm32f4xx_hal::pac::DMA2, 7>,
        4,
        Tx<USART1>,
        MemoryToPeripheral,
        &'static [u8],
    >;

    use crate::MIDI_TX_BUF;
    use crate::app::shared_resources::*;
    use crate::midi_connection::MidiOut;
    use crate::midi_input::MidiInputHandler;
    use crate::rtt_logger;
    use crate::{
        heap,
        rtt_logger::{LOG_LEVEL, RttLogger},
    };
    use user::conductor;

    //TODO: understand and add comment
    systick_monotonic!(Mono, 100);

    #[shared]
    struct Shared {
        conductor: conductor::UserConductor,
        input_queue: InputQueue,
        midi_controller: MidiController<MidiOut>,
        mseq_ctx: mseq_core::Context,
        display_text: driver::DisplayText,
    }

    #[local]
    struct Local {
        rx: Rx<USART1>,
        rtc: Rtc,
        clock_period: u32,
        midi_input_handler: MidiInputHandler,
        input_signal_writer: SignalWriter<'static, ()>,
        display: Option<driver::Lcd>,
        is_master: bool,
        /// USART1 TX handle. `Some` when idle, `None` while a DMA transfer owns it.
        midi_tx: Option<Tx<USART1>>,
        /// DMA2 Stream 7 engine. `Some` when idle, `None` while a DMA transfer owns it.
        midi_tx_stream: Option<StreamX<stm32f4xx_hal::pac::DMA2, 7>>,
        /// Active DMA transfer. `Some` while bytes are being sent, `None` when idle.
        /// Owns `midi_tx` and `midi_tx_stream` for the duration of the transfer.
        midi_tx_transfer: Option<MidiTxTransfer>,
        /// Consumer end of the 64-byte software queue filled by `MidiOut::send_bytes`.
        /// Drained by `midi_dma_tx` to load the next DMA batch.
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
                .stopbits(STOP1)
                .dma(DmaConfig::Tx),
            &mut rcc,
        )
        .expect("Failed to initialize serial");
        let (tx, mut rx) = serial.split();
        rx.listen();

        // DMA2 for USART1 TX (Stream 7, Channel 4)
        let dma2 = StreamsTuple::new(cx.device.DMA2, &mut rcc);
        let midi_tx_stream = dma2.7;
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

        // Input Queue
        let input_queue = InputQueue::new();

        // Input Signal
        let (w, r) = make_signal!(());
        handle_input::spawn(r).unwrap();

        // Conductor Init
        mseq_ctx.init(&mut conductor, &mut midi_controller);

        trace!("Init over");

        (
            Shared {
                conductor,
                input_queue,
                midi_controller,
                mseq_ctx,
                display_text: driver::DisplayText::default(),
            },
            Local {
                rx,
                rtc,
                clock_period,
                midi_input_handler: MidiInputHandler::new(),
                input_signal_writer: w,
                display,
                is_master,
                midi_tx: Some(tx),
                midi_tx_stream: Some(midi_tx_stream),
                midi_tx_transfer: None,
                midi_tx_receiver,
            },
        )
    }

    /// Runs when no other task is ready. Keeps the CPU busy-looping rather than sleeping
    /// so that RTT logging continues to work (WFI would halt the debug interface).
    #[idle]
    fn idle(_: idle::Context) -> ! {
        loop {
            continue;
        }
    }

    /// Master clock tick — fires on every RTC wakeup interrupt (priority 3).
    ///
    /// Only active in master mode. The RTC wakeup period is set to the current sequencer
    /// tick period and updated whenever the tempo changes. On each tick it runs the
    /// sequencer logic (`clock()`) then reconfigures the RTC wakeup for the next period.
    #[task(binds = RTC_WKUP, priority = 3, local = [rtc, clock_period], shared = [conductor, midi_controller, mseq_ctx, display_text])]
    fn master_clock(mut cx: master_clock::Context) {
        // Clear clock interrupt flag
        cx.local
            .rtc
            .clear_interrupt(stm32f4xx_hal::rtc::Event::Wakeup);

        clock(
            &mut cx.shared.mseq_ctx,
            &mut cx.shared.midi_controller,
            &mut cx.shared.conductor,
            &mut cx.shared.display_text,
        );

        // If clock changed, update callback timing
        cx.shared.mseq_ctx.lock(|mseq_ctx| {
            if mseq_ctx.get_period_us() as u32 != *cx.local.clock_period {
                *cx.local.clock_period = mseq_ctx.get_period_us() as u32;
            }

            cx.local
                .rtc
                .enable_wakeup(cx.local.clock_period.micros::<1, 1_000_000>().into());
        })
    }

    /// Core sequencer logic shared by master and slave clock tasks.
    ///
    /// Runs post-tick (note-offs from the previous step) then pre-tick (note-ons for the
    /// current step). Every 24 ticks (one beat) it also updates the display text and
    /// spawns `update_display`.
    fn clock(
        mut mseq_ctx: &mut mseq_ctx_that_needs_to_be_locked,
        mut midi_controller: &mut midi_controller_that_needs_to_be_locked,
        mut conductor: &mut conductor_that_needs_to_be_locked,
        mut display_text: &mut display_text_that_needs_to_be_locked,
    ) {
        trace!("Clock");

        // mseq logic
        // post tick
        (&mut mseq_ctx, &mut midi_controller)
            .lock(|mseq_ctx, midi_controller| mseq_ctx.process_post_tick(midi_controller));

        let mut current_step = 0;
        // pre tick
        (&mut mseq_ctx, &mut midi_controller, &mut conductor).lock(
            |mseq_ctx, midi_controller, conductor| {
                mseq_ctx.process_pre_tick(conductor, midi_controller);
                current_step = mseq_ctx.get_step();
            },
        );

        // Screen is refreshed on each beat
        if current_step % 24 == 1 {
            // Update display text
            (&mut conductor, &mut mseq_ctx, &mut display_text).lock(
                |conductor, ctx, display_text| {
                    *display_text = conductor.display_text(ctx);
                },
            );
            match update_display::spawn() {
                Ok(_) => (),
                Err(_) => warn!("Display update skipped"),
            }
        }
    }

    /// Slave clock tick — spawned by `midi_int` on receipt of a MIDI Clock (0xF8) message.
    ///
    /// Only active in slave mode. Each incoming MIDI clock byte triggers one sequencer
    /// tick, synchronising the sequencer to an external master.
    #[task(priority = 3, shared = [conductor, midi_controller, mseq_ctx, display_text])]
    async fn slave_clock(mut cx: slave_clock::Context) {
        clock(
            &mut cx.shared.mseq_ctx,
            &mut cx.shared.midi_controller,
            &mut cx.shared.conductor,
            &mut cx.shared.display_text,
        );
    }

    /// Starts the sequencer — spawned by `midi_int` on receipt of a MIDI Start (0xFA).
    /// Only active in slave mode.
    #[task(priority = 3, shared = [mseq_ctx, midi_controller])]
    async fn slave_start(mut cx: slave_start::Context) {
        (&mut cx.shared.mseq_ctx, &mut cx.shared.midi_controller).lock(|ctx, controller| {
            ctx.start();
            // The master stops clocking us across transport changes, so flush now rather
            // than waiting for a `process_pre_tick` that may never come.
            ctx.flush_sys_instructions(controller);
        });
    }

    /// Pauses the sequencer — spawned by `midi_int` on receipt of a MIDI Stop (0xFC).
    /// Only active in slave mode.
    #[task(priority = 3, shared = [mseq_ctx, midi_controller])]
    async fn slave_stop(mut cx: slave_stop::Context) {
        (&mut cx.shared.mseq_ctx, &mut cx.shared.midi_controller).lock(|ctx, controller| {
            ctx.pause();
            // Without this the queued StopAllNotes/Stop would never be sent (the master
            // stops sending clock after Stop) and notes would hang on.
            ctx.flush_sys_instructions(controller);
        });
    }

    /// Resumes the sequencer — spawned by `midi_int` on receipt of a MIDI Continue (0xFB).
    /// Only active in slave mode.
    #[task(priority = 3, shared = [mseq_ctx, midi_controller])]
    async fn slave_continue(mut cx: slave_continue::Context) {
        (&mut cx.shared.mseq_ctx, &mut cx.shared.midi_controller).lock(|ctx, controller| {
            ctx.resume();
            ctx.flush_sys_instructions(controller);
        });
    }

    /// USART1 RX interrupt — highest priority task (priority 4).
    ///
    /// Fires on every received byte. Passes the byte to `MidiInputHandler` which
    /// accumulates bytes into complete MIDI messages. Once a message is assembled:
    /// - Real-time messages (Clock, Start, Stop, Continue) are dispatched immediately
    ///   to the corresponding slave task (slave mode only).
    /// - All other messages (NoteOn, NoteOff, CC, PC) are pushed to `input_queue`
    ///   and `input_signal` is written to wake `handle_input`.
    #[task(binds = USART1, priority = 4, local=[rx, midi_input_handler, input_signal_writer, is_master], shared = [input_queue])]
    fn midi_int(mut cx: midi_int::Context) {
        let serial = cx.local.rx;
        match serial.read() {
            Ok(b) => {
                debug!("{b} received");
                cx.local
                    .midi_input_handler
                    .process_byte(b)
                    .map(|midi_message| {
                        match midi_message {
                            MidiMessage::Clock => {
                                if !*cx.local.is_master {
                                    if let Err(()) = slave_clock::spawn() {
                                        error!("Clock cycle skipped")
                                    }
                                } else {
                                    warn!("Received clock signal but mode is set to master")
                                }
                            }
                            MidiMessage::Start => {
                                if !*cx.local.is_master {
                                    if let Err(()) = slave_start::spawn() {
                                        error!("Failed to start sequencer")
                                    }
                                } else {
                                    warn!("Received start signal but mode is set to master")
                                }
                            }
                            MidiMessage::Stop => {
                                if !*cx.local.is_master {
                                    if let Err(()) = slave_stop::spawn() {
                                        error!("Failed to stop sequencer")
                                    }
                                } else {
                                    warn!("Received stop signal but mode is set to master")
                                }
                            }
                            MidiMessage::Continue => {
                                if !*cx.local.is_master {
                                    if let Err(()) = slave_continue::spawn() {
                                        error!("Failed to continue sequencer")
                                    }
                                } else {
                                    warn!("Received continue signal but mode is set to master")
                                }
                            }
                            _ => {
                                cx.shared
                                    .input_queue
                                    .lock(|input_queue| input_queue.push_back(midi_message));
                                cx.local.input_signal_writer.write(());
                            }
                        };
                    });
            }
            Err(_) => error!("Serial error"),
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

            let mut inputs = InputQueue::new();
            input_queue.lock(|input_queue| inputs = core::mem::take(input_queue));
            (&mut *ctx, &mut *conductor, &mut *controller).lock(
                |mseq_ctx, conductor, controller| {
                    mseq_ctx.handle_input(0, conductor, controller, inputs)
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

    /// DMA2 Stream7 ISR — handles USART1 TX DMA transfers.
    ///
    /// Fires when a transfer completes or when pended by MidiOut::send_bytes.
    /// Drains the MIDI TX channel and starts a new DMA transfer if bytes are waiting.
    #[task(
        binds = DMA2_STREAM7,
        priority = 3,
        local = [midi_tx, midi_tx_stream, midi_tx_transfer, midi_tx_receiver]
    )]
    fn midi_dma_tx(cx: midi_dma_tx::Context) {
        // If a transfer was in progress, handle its completion.
        if let Some(mut transfer) = cx.local.midi_tx_transfer.take() {
            let flags = transfer.flags();
            if flags.is_transfer_error() {
                transfer.clear_flags(DmaFlag::TransferError);
                error!("DMA TX error");
                let (stream, tx, _buf, _) = transfer.release();
                *cx.local.midi_tx = Some(tx);
                *cx.local.midi_tx_stream = Some(stream);
                return;
            }
            if !flags.is_transfer_complete() {
                // Spurious pend while DMA is still running — put the transfer back.
                *cx.local.midi_tx_transfer = Some(transfer);
                return;
            }
            transfer.clear_flags(DmaFlag::TransferComplete);
            let (stream, tx, _buf, _) = transfer.release();
            *cx.local.midi_tx = Some(tx);
            *cx.local.midi_tx_stream = Some(stream);
        }

        // Dequeue up to 8 bytes and start a new DMA transfer.
        let mut tmp = [0u8; 8];
        let mut len = 0;
        while len < 8 {
            match cx.local.midi_tx_receiver.try_recv() {
                Ok(b) => tmp[len] = b,
                Err(_) => break,
            }
            len += 1;
        }

        if len == 0 {
            return;
        }

        if let (Some(stream), Some(tx)) = (cx.local.midi_tx_stream.take(), cx.local.midi_tx.take())
        {
            let buf: &'static [u8] = unsafe {
                let dst = core::ptr::addr_of_mut!(MIDI_TX_BUF);
                core::ptr::copy_nonoverlapping(tmp.as_ptr(), dst as *mut u8, len);
                core::slice::from_raw_parts(dst as *const u8, len)
            };
            let transfer = Transfer::init_memory_to_peripheral(
                stream,
                tx,
                buf,
                None,
                StreamDmaConfig::default()
                    .memory_increment(true)
                    .transfer_complete_interrupt(true),
            );
            *cx.local.midi_tx_transfer = Some(transfer);
            cx.local.midi_tx_transfer.as_mut().unwrap().start(|_| {});
        } else {
            error!("DMA TX: stream or TX handle unavailable");
        }
    }
}
