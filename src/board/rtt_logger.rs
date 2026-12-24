//! The logger: the `log` records of the kernel, of mseq_core and of the app, on RTT, one line
//! each:
//!
//! ```text
//!     0.004 INFO  kernel    Ready, heap 2076 of 131072 bytes used
//! ```
//!
//! The seconds since boot, the level, the source, then the message. The source is the first part
//! of the record's target: the kernel's records name their part (`kernel`, `clock`, `midi`, `usb`,
//! `store`, `screen`), and the others show their crate (`mseq_core`, the app's).
//!
//! The kernel's levels:
//!
//! - `error`: a store write failed, MIDI OUT dropped a message (logged by mseq_core), or a panic;
//! - `warn`: something went wrong and the kernel carried on: an input's losses, a USB MIDI device that fails, a preempted flush;
//! - `info`: the session's milestones: boot, the store, the clock source and its tempo, a USB MIDI device, quitting;
//! - `debug`: the flash's ID, each input batch, and each flush with its duration;
//! - `trace`: each MIDI message sent, and each screen update with its size.
//!
//! The DIN inputs' errors (overrun, framing, noise) and messages dropped for lack of room are
//! counted in the interrupts, which don't log, and reported once a second at most. A panic is
//! logged with its place and message, then shown on the OLED; probe-rs catches a HardFault and
//! prints its backtrace.

use log::{LevelFilter, Log, Metadata, Record};
use rtt_target::{rprintln, rtt_init_print};

use crate::board::time;

/// `MSEQ_LOG_LEVEL` at build time: `off`, `error`, `warn`, `info` (the default), `debug` or
/// `trace`.
pub const LOG_LEVEL: LevelFilter = match option_env!("MSEQ_LOG_LEVEL") {
    None => LevelFilter::Info,
    Some(level) => match level.as_bytes() {
        b"off" => LevelFilter::Off,
        b"error" => LevelFilter::Error,
        b"warn" => LevelFilter::Warn,
        b"info" => LevelFilter::Info,
        b"debug" => LevelFilter::Debug,
        b"trace" => LevelFilter::Trace,
        _ => panic!("MSEQ_LOG_LEVEL must be `off`, `error`, `warn`, `info`, `debug` or `trace`"),
    },
};

pub struct RttLogger {
    level: LevelFilter,
}

impl RttLogger {
    pub const fn new(level: LevelFilter) -> Self {
        RttLogger { level }
    }

    pub fn init(&'static self) {
        rtt_init_print!();
        log::set_logger(self).expect("Failed to set logger");
        log::set_max_level(self.level);
    }
}

impl Log for RttLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let ms = time::uptime_us() / 1000;
        let target = record.target();
        let source = target.split("::").next().unwrap_or(target);
        rprintln!(
            "{:>5}.{:03} {:<5} {:<9} {}",
            ms / 1000,
            ms % 1000,
            record.level(),
            source,
            record.args()
        );
    }

    fn flush(&self) {}
}
