//! The MSeq board, through its USB-C port alone, with mseq_link: `cargo load` writes the firmware
//! and the store's objects to it, and `cargo dump` reads its store back.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use mseq_link::{Board, Options};

use super::Objects;
use super::stored::{Store, Stored, print_written};

/// Writes `firmware`, an ELF built by [`build_firmware`](super::build_firmware), and `objects`, in
/// place of all the store holds, to the board, then restarts it into the app. `firmware` may be
/// `None`, to keep the board's: `cargo load --data`.
///
/// The store is always written: what the last firmware loaded or saved may be of types that a new
/// one reads otherwise. So the store only ever holds objects of the firmware that reads them.
///
/// When the board doesn't answer, it asks for its bootloader: hold BOOT, press and release RESET,
/// release BOOT.
pub fn write_board(firmware: Option<&Path>, objects: Objects) -> Result<(), Box<dyn Error>> {
    let board = connect()?;
    if let Some(elf) = firmware {
        let start = Instant::now();
        board.program_app(&std::fs::read(elf)?)?;
        println!(
            "Wrote the app in {:.1} s: {}",
            start.elapsed().as_secs_f32(),
            elf.display()
        );
    }
    let start = Instant::now();
    let written = match objects.len() {
        1 => "1 object".into(),
        n => format!("{n} objects"),
    };
    let mut shelf = board.mount(None)?;
    objects.write_board(&mut shelf)?;
    shelf.unmount()?;
    println!("Wrote {written} in {:.1} s", start.elapsed().as_secs_f32());
    board.restart()?;
    println!("The board runs the app.");
    Ok(())
}

/// Reads the board's store: hands it to `dump`, the app's own `load/`, which writes into `res/`
/// what it keeps, prints the files written, then restarts the board into the app. `cargo dump`.
///
/// When the board doesn't answer, it asks for its bootloader, as [`write_board`] does.
pub fn read_board(
    dump: impl FnOnce(&mut Stored) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    let board = connect()?;
    let start = Instant::now();
    let mut stored = Stored::new(Store::Board(board.mount(None)?));
    dump(&mut stored)?;
    let written = stored.unmount()?;
    println!("Read the store in {:.1} s", start.elapsed().as_secs_f32());
    print_written(&written);
    board.restart()?;
    println!("The board runs the app.");
    Ok(())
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
