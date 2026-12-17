//! `cargo load`'s writing: the firmware and the store's objects, to the MSeq board through its
//! USB-C port alone, with mseq_link.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use mseq_link::{Board, Options};

use super::Objects;

/// Writes `firmware`, an ELF built by [`build_firmware`](super::build_firmware), and `objects`,
/// in place of all the store's objects but the app's own, to the board, then restarts it into the
/// app. Either may be `None`, to leave what the board has.
///
/// When the board doesn't answer, it asks for its bootloader: hold BOOT, press and release RESET,
/// release BOOT.
pub fn write_board(
    firmware: Option<&Path>,
    objects: Option<Objects>,
) -> Result<(), Box<dyn Error>> {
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
