//! The build options that replace what the board would read, set in the environment at compile
//! time: for runs without a hand on the board, and to replay one. `LOG_LEVEL` is the logger's.

use crate::Mode;

/// `MODE=master` or `MODE=slave` sets the mode, for tests run without a hand on the switch.
/// Without it, SW3 decides.
pub const MODE: Option<Mode> = match option_env!("MODE") {
    None => None,
    Some(mode) => match mode.as_bytes() {
        b"master" => Some(Mode::Master),
        b"slave" => Some(Mode::Slave),
        _ => panic!("MODE must be `master` or `slave`"),
    },
};

/// `SEED` sets the seed, in hexadecimal (`0x…`, as the log shows it) or in decimal: a run with
/// the seed of another makes the same random choices, given the same input. Without it, the
/// hardware RNG draws one.
pub const SEED: Option<u64> = match option_env!("SEED") {
    None => None,
    Some(seed) => match crate::seed::parse(seed.as_bytes()) {
        Some(seed) => Some(seed),
        None => panic!("SEED must be `0x` then hexadecimal digits, or decimal digits, in 64 bits"),
    },
};
