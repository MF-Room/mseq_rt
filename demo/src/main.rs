//! The demo's `main`, for both targets:
//!
//! - **On the desktop,** mseq_app's runner plays it on desktop mseq, with its store in
//!   `target/store` and its screen in the terminal: `cargo run -- [<out port> <in port>]`. Without
//!   port numbers, mseq lists the ports and asks.
//! - **On the board,** mseq_app's kernel runs it: `cargo board` builds the firmware, flashes
//!   it and shows its RTT log.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mseq_app::run!(demo::Demo);

#[cfg(not(target_os = "none"))]
fn main() -> Result<(), mseq_app::desktop::Error> {
    use demo::Demo;
    use mseq_app::desktop::{self, Config, Ignore, MidiInParam};

    env_logger::init();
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
    let config = Config {
        store: concat!(env!("CARGO_MANIFEST_DIR"), "/target/store").into(),
        show_screen: true,
    };
    desktop::run::<Demo>(config, ports.first().copied(), vec![input])
}
