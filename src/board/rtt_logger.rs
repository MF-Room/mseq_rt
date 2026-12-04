//! The logger: the `log` records of the kernel, of mseq_core and of the app, on RTT, one line
//! each:
//!
//! ```text
//!     0.004 INFO  kernel    Ready, heap 2076 of 131072 bytes used
//! ```
//!
//! The seconds since boot, the level, the source, then the message. The source is the first part
//! of the record's target: the kernel's records name their part (`kernel`, `clock`, `midi`,
//! `store`), and the others show their crate (`mseq_core`, the app's).

use log::{LevelFilter, Log, Metadata, Record};
use rtt_target::{rprintln, rtt_init_print};

use crate::board::time;

/// `LOG_LEVEL` at build time: `off`, `error`, `warn`, `info` (the default), `debug` or `trace`.
pub const LOG_LEVEL: LevelFilter = match option_env!("LOG_LEVEL") {
    None => LevelFilter::Info,
    Some(level) => match level.as_bytes() {
        b"off" => LevelFilter::Off,
        b"error" => LevelFilter::Error,
        b"warn" => LevelFilter::Warn,
        b"info" => LevelFilter::Info,
        b"debug" => LevelFilter::Debug,
        b"trace" => LevelFilter::Trace,
        _ => panic!("LOG_LEVEL must be `off`, `error`, `warn`, `info`, `debug` or `trace`"),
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
