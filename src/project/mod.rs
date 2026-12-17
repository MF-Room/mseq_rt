//! `cargo run` and `cargo load` for an app made from
//! [mseq_rt_template](https://github.com/MF-Room/mseq_rt_template): with the feature `project`, on
//! the desktop.
//!
//! The app's `main` builds both commands from four jobs, one function each:
//!
//! | Job | Function | Used by |
//! |---|---|---|
//! | Build the firmware | [`build_firmware`] | `cargo load`, `cargo load --app` |
//! | Build the store: `res/` into [`Objects`] | the app's own `load/` | `cargo run`, `cargo load`, `cargo load --data` |
//! | Write them to the board, through its USB-C port | [`write_board`] | `cargo load [--app \| --data]` |
//! | Play the app on the desktop | [`play_desktop`] | `cargo run` |
//!
//! [`command`] runs them with the command's arguments. `cargo load` is an alias of
//! `cargo run --release -- load`, in the template's `.cargo/config.toml`:
//!
//! ```ignore
//! #[cfg(not(target_os = "none"))]
//! fn main() -> std::process::ExitCode {
//!     mseq_rt::project::command(|args| match args {
//!         ["load"] => board::write(Some(firmware::build()?), Some(store::build()?)),
//!         ["load", "--app"] => board::write(Some(firmware::build()?), None),
//!         ["load", "--data"] => board::write(None, Some(store::build()?)),
//!         ["load", ..] => Err("usage: cargo load [--app | --data]".into()),
//!         ports => desktop::play(store::build()?, ports),
//!     })
//! }
//! ```
//!
//! Writing the store's objects, into the desktop's store or the board's, replaces all of them but
//! the app's own, named [`APP`]`…`.

mod board;
mod desktop;
mod firmware;
mod objects;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::process::ExitCode;

pub use board::write_board;
pub use desktop::play_desktop;
pub use firmware::build_firmware;
pub use objects::Objects;

/// The start of the names of the app's own objects, which writing the store's objects leaves.
pub const APP: &str = "app/";

/// Runs a command, `run`, with the program's arguments: sets the log up first, and prints its
/// error, if any.
///
/// The log goes to stderr, at `RUST_LOG`'s level, `info` by default.
pub fn command(run: impl FnOnce(&[&str]) -> Result<(), Box<dyn Error>>) -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
