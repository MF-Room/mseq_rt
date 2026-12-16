//! `cargo load`: writes the app and `res/` to the MSeq board, through its USB-C port alone, then
//! starts the app.
//!
//! - `cargo load`: both.
//! - `cargo load --app`: the app only, built here for the board.
//! - `cargo load --data`: `res/` only.
//!
//! When the board doesn't answer, it asks for its bootloader: hold BOOT, press and release RESET,
//! release BOOT.

use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mseq_link::{Board, Options};

use super::{Read, read_res};

/// The board's target.
const TARGET: &str = "thumbv7em-none-eabihf";

/// Runs `cargo load` with `args`.
pub(crate) fn run(root: &Path, read: Read, args: &[String]) -> Result<(), Box<dyn Error>> {
    let (write_app, write_data) = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => (true, true),
        ["--app"] => (true, false),
        ["--data"] => (false, true),
        _ => return Err("usage: cargo load [--app | --data]".into()),
    };

    // Both ready before the board is asked for: a build error or a bad file stops here.
    let elf = write_app.then(|| firmware(root)).transpose()?;
    let objects = write_data.then(|| read_res(root, read)).transpose()?;

    let board = connect()?;
    if let Some(elf) = elf {
        let start = Instant::now();
        board.program_app(&std::fs::read(&elf)?)?;
        println!(
            "Wrote the app in {:.1} s: {}",
            start.elapsed().as_secs_f32(),
            elf.display()
        );
    }
    if let Some(objects) = objects {
        let start = Instant::now();
        let written = match objects.len() {
            1 => "1 object".into(),
            n => format!("{n} objects"),
        };
        let mut shelf = board.mount(None)?;
        objects.write_board(&mut shelf)?;
        shelf.unmount()?;
        println!("Wrote {written} in {:.1} s", start.elapsed().as_secs_f32());
    }
    board.restart()?;
    println!("The board runs the app.");
    Ok(())
}

/// Builds the app for the board, and gives its ELF: the executable that cargo reports.
fn firmware(root: &Path) -> Result<PathBuf, Box<dyn Error>> {
    // The cargo that runs the loader.
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["build", "--bin", "app"])
        .args(["--target", TARGET, "--profile", "board"])
        .arg("--message-format=json-render-diagnostics")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err("the app doesn't build for the board".into());
    }
    let mut elf = None;
    for line in output.stdout.split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let message: serde_json::Value = serde_json::from_slice(line)?;
        if message["reason"] == "compiler-artifact"
            && let Some(path) = message["executable"].as_str()
        {
            elf = Some(PathBuf::from(path));
        }
    }
    elf.ok_or_else(|| "cargo built no executable for the board".into())
}

/// The board: its bootloader, or a server left running, else its bootloader once the user starts
/// it, asked only then, as `connect` then sends nothing that could mislead a bootloader starting.
fn connect() -> Result<Board, mseq_link::Error> {
    match Board::connect(&Options::default()) {
        Err(mseq_link::Error::NoBoard(_)) => {
            println!(
                "Start the board's bootloader: hold BOOT, press and release RESET, release BOOT."
            );
            println!("If nothing happens within 5 seconds, do it again.");
            Board::connect(&Options {
                wait: Duration::from_secs(60),
                ..Options::default()
            })
        }
        result => result,
    }
}
