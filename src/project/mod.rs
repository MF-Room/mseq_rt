//! `cargo run` and `cargo load` for an app made from
//! [mseq_rt_template](https://github.com/MF-Room/mseq_rt_template): with the feature `project`, on
//! the desktop.
//!
//! The app's `main` calls [`main`] on the desktop, with the app, and with its loading: what reads
//! the folder `res/` into the objects of the app's store ([`Read`]).
//!
//! ```ignore
//! #[cfg(not(target_os = "none"))]
//! fn main() -> std::process::ExitCode {
//!     mseq_rt::project::main::<my_seq::MySeq>(env!("CARGO_MANIFEST_DIR").as_ref(), load::read)
//! }
//! ```
//!
//! - `cargo run -- [<out port> <in port>]`: writes `res/` into the desktop's store, the folder
//!   `target/store`, then plays the app on desktop mseq, its screen in the terminal. Without port
//!   numbers, mseq lists the ports and asks.
//! - `cargo run -- -s [<out port> <clock port> <in port>]`: the same in slave mode, following the
//!   clock port's clock and transport. As on the board, the clock port is input 0 and the in port
//!   input 1.
//! - `cargo load [--app | --data]`, which is `cargo run --release -- load …`: builds the app for
//!   the board, then writes it and `res/` to the board through its USB-C port, with
//!   [mseq_link](https://crates.io/crates/mseq_link), then restarts it.
//!
//! Loading `res/` replaces every object of the store, but the app's own, named [`APP`]`…`.
//!
//! `cargo load` builds the package's binary `app` with the profile `board`, for the board's target.
//! The template's `Cargo.toml` names both, and its `.cargo/config.toml` has the `load` alias and the
//! board's linker: cargo takes neither from a dependency.
//!
//! The log goes to stderr, at `RUST_LOG`'s level, `info` by default.

mod load;
mod objects;
mod run;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

use crate::App;
use crate::desktop::FsBackend;

pub use objects::Objects;

/// The start of the names of the app's own objects, which loading `res/` leaves.
pub const APP: &str = "app/";

/// The app's loading: reads `res/`, the folder, into the objects to store.
pub type Read = fn(&Path, &mut Objects) -> Result<(), Box<dyn Error>>;

/// Runs `cargo run` or `cargo load`, for the app `A`, whose package is in `root`, with its loading,
/// `read`.
pub fn main<A>(root: &Path, read: Read) -> ExitCode
where
    A: App<FsBackend> + Send + 'static,
{
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("load") => load::run(root, read, &args[1..]),
        _ => run::run::<A>(root, read, &args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Reads `res/` in `root`, as `read` does.
fn read_res(root: &Path, read: Read) -> Result<Objects, Box<dyn Error>> {
    let mut objects = Objects::default();
    read(&root.join("res"), &mut objects)?;
    Ok(objects)
}
