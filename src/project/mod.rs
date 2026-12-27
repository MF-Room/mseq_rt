//! `cargo run`, `cargo load` and `cargo dump` for an app made from
//! [mseq_app_template](https://github.com/MF-Room/mseq_app_template): with the feature `project`,
//! on the desktop.
//!
//! The app's `main` builds the commands from these jobs, one function each:
//!
//! | Job | Function | Used by |
//! |---|---|---|
//! | Build the firmware | [`build_firmware`] | `cargo load` |
//! | Build the store: `res/` into [`Objects`] | the app's own `load/` | `cargo run`, `cargo load`, `cargo load --data` |
//! | Write them to the board, through its USB-C port | [`write_board`] | `cargo load [--data]` |
//! | Play the app on the desktop | [`play_desktop`] | `cargo run` |
//! | Read a store back: what the app made, into `res/` | [`read_board`], [`read_desktop`], with the app's own `load/` | `cargo dump [--desktop]` |
//!
//! [`command`] runs them with the command's arguments. `cargo load` and `cargo dump` are aliases
//! of `cargo run --release -- load` and `-- dump`, in the template's `.cargo/config.toml`:
//!
//! ```ignore
//! #[cfg(not(target_os = "none"))]
//! fn main() -> std::process::ExitCode {
//!     mseq_rt::project::command(|args| match args {
//!         ["load"] => board::write(Some(firmware::build()?), store::build()?),
//!         ["load", "--data"] => board::write(None, store::build()?),
//!         ["load", ..] => Err("usage: cargo load [--data]".into()),
//!         ["dump"] => board::dump(),
//!         ["dump", "--desktop"] => desktop::dump(),
//!         ["dump", ..] => Err("usage: cargo dump [--desktop]".into()),
//!         ports => desktop::play(store::build()?, ports),
//!     })
//! }
//! ```
//!
//! **Writing the store's objects empties the store first**, the desktop's or the board's: what the
//! app saved while it ran goes too. So the store only ever holds objects of the firmware that reads
//! them, whatever their types were before, and their names are free. What the app made and should
//! keep, `cargo dump` reads first, into files of `res/`: see [`Stored`].
//!
//! In a test, [`load_sim`] runs the app's own `load/` on `res/`, and writes the objects into the
//! board's flash in the [`sim`](crate::sim), as `cargo load` does. [`read_sim`] reads it back, as
//! `cargo dump` does.

mod board;
mod desktop;
mod firmware;
mod objects;
mod stored;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::process::ExitCode;

pub use board::{read_board, write_board};
pub use desktop::{play_desktop, read_desktop};
pub use firmware::build_firmware;
pub use objects::{Objects, load_sim};
pub use stored::{Stored, read_sim};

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
