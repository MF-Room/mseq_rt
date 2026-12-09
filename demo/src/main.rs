//! The demo's `main`, for both targets:
//!
//! - **On the desktop,** mseq_rt's runner plays it on desktop mseq, with its store in
//!   `target/store` and its screen in the terminal: `cargo run -- [<out port> <in port>]`. Without
//!   port numbers, mseq lists the ports and asks. The log goes to stderr, at `RUST_LOG`'s level,
//!   `info` by default, and `MSEQ_SEED` sets the seed.
//! - **On the board,** mseq_rt's kernel runs it. `make program`, from mseq_rt's root, writes it
//!   through the board's USB-C port, with mseq_link. With an STLink, `cargo board` builds the
//!   firmware, flashes it and shows its RTT log.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mseq_rt::run!(demo::Demo);

#[cfg(not(target_os = "none"))]
fn main() -> Result<(), mseq_rt::desktop::Error> {
    use demo::Demo;
    use mseq_rt::desktop::{self, Config, Ignore, MidiInParam};

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let ports = std::env::args()
        .skip(1)
        .map(|arg| arg.parse().expect("a MIDI port number"))
        .collect::<Vec<u32>>();
    // One input, as MIDI IN 1 in master mode: the desktop makes its own clock.
    let input = MidiInParam {
        ignore: Ignore::Time,
        port: ports.get(1).copied(),
        slave: false,
    };
    let config = Config::new(concat!(env!("CARGO_MANIFEST_DIR"), "/target/store"));
    desktop::run::<Demo>(config, ports.first().copied(), vec![input])
}
