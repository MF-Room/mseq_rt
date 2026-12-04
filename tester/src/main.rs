//! Hardware-in-the-loop tests of mseq_app's board kernel.
//!
//! The tester drives the board's MIDI IN 1 and captures its MIDI OUT through the host's MIDI
//! interface. It also runs the board's app through desktop mseq, on virtual ports, and feeds both
//! the same input: the board must play what the desktop plays.

mod board;
mod desktop;
mod midi;
mod transcript;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};

use board::Board;
use desktop::Desktop;
use midi::{CONTINUE, Capture, Outputs, START, STOP};
use transcript::Transcript;

/// The virtual ports of desktop mseq.
const DESKTOP_OUT: &str = "mseq desktop out";
const DESKTOP_IN: &str = "mseq desktop in";

/// From probe-rs's start to the end of the flash.
const BOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// From the quit CC to the halt.
const QUIT_TIMEOUT: Duration = Duration::from_secs(5);
/// What probe-rs logs once it has flashed the firmware, before starting it.
const FLASHED_LOG: &str = "Finished in";
/// What the firmware logs last in its init, once its tasks can take input.
const BOOTED_LOG: &str = "Heap:";

/// The demo app's CCs.
const KEY_UP: [u8; 3] = [0xB0, 20, 127];
const QUIT: [u8; 3] = [0xB0, 108, 127];

/// The demo's track, an arpeggio of C major 7 from C4, and its notes in the key a semitone up.
const IN_C: [u8; 4] = [48, 52, 55, 59];
const IN_C_SHARP: [u8; 4] = [49, 53, 56, 60];

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    scenario: Scenario,
    /// Host MIDI output wired to the board's MIDI IN 1 (part of its name).
    #[arg(long, env = "MIDI_IN1", default_value = "ESI MIDIMATE eX MIDI 1")]
    in1: String,
    /// Host MIDI input wired to the board's MIDI OUT (part of its name).
    #[arg(long, env = "MIDI_OUT", default_value = "ESI MIDIMATE eX MIDI 2")]
    out: String,
    /// Where the board's RTT logs go.
    #[arg(long, default_value = "target/hil")]
    logs: PathBuf,
}

#[derive(Subcommand)]
enum Scenario {
    /// Lists the host's MIDI ports.
    Ports,
    /// Master mode: the board plays, echoes the notes it receives, then quits; as desktop mseq.
    Master {
        /// Firmware built with `MODE=master`.
        elf: PathBuf,
    },
    /// Slave mode: the board follows MIDI IN 1's clock and transport, then quits; as desktop mseq.
    Slave {
        /// Firmware built with `MODE=slave`.
        elf: PathBuf,
    },
    /// The store: a key saved at runtime is played again after a reboot.
    Store {
        /// Firmware built with `MODE=master`.
        elf: PathBuf,
    },
}

fn main() -> Result<ExitCode> {
    let cli = Cli::parse();
    let mut report = Report::default();
    match &cli.scenario {
        Scenario::Ports => return midi::list().map(|()| ExitCode::SUCCESS),
        Scenario::Master { elf } => master(&cli, elf, &mut report)?,
        Scenario::Slave { elf } => slave(&cli, elf, &mut report)?,
        Scenario::Store { elf } => store(&cli, elf, &mut report)?,
    }
    Ok(report.exit_code())
}

/// The board and the desktop play the app on their own clocks. Both get the same notes, on
/// channel 2, then the quit CC.
fn master(cli: &Cli, elf: &Path, report: &mut Report) -> Result<()> {
    let board_out = Capture::port(&cli.out)?;
    let desktop_out = Capture::new_virtual(DESKTOP_OUT)?;
    let mut inputs = Outputs::open(&cli.in1, Some(DESKTOP_IN))?;
    let mut board = boot(elf, &cli.logs.join("master.log"), &board_out)?;
    ensure!(
        board_out.wait_for(&[START], Duration::from_secs(2)),
        "The board sent no Start"
    );
    let desktop = Desktop::start(DESKTOP_OUT, DESKTOP_IN, false)?;
    ensure!(
        desktop_out.wait_for(&[START], Duration::from_secs(2)),
        "Desktop mseq sent no Start"
    );

    thread::sleep(Duration::from_secs(2));
    let notes = [60, 62, 64, 65, 67, 69, 71, 72];
    for note in notes {
        inputs.send(&[0x91, note, 100])?;
        thread::sleep(Duration::from_millis(100));
        inputs.send(&[0x81, note, 0])?;
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_secs(4));
    inputs.send(&QUIT)?;
    report.check("The board halts after quitting", halts(&mut board));
    desktop.join(QUIT_TIMEOUT)?;
    thread::sleep(Duration::from_millis(200));

    board_out.save(&cli.logs.join("master-board.txt"))?;
    desktop_out.save(&cli.logs.join("master-desktop.txt"))?;
    let board = Transcript::new(&board_out.events());
    let desktop = Transcript::new(&desktop_out.events());
    report.check("Start before the first Clock", {
        let first = board.transport().first().copied();
        expect_eq(first, Some((0, START)))
    });
    report.check("Tempo of 120 BPM, within the RTC's 61 µs steps", {
        let bpm = board.bpm().unwrap_or(0.0);
        let jitter = board.worst_jitter_ms().unwrap_or(f64::NAN);
        println!(
            "    Board {bpm:.3} BPM (worst gap {jitter:.2} ms off), desktop {:.3} BPM",
            desktop.bpm().unwrap_or(0.0)
        );
        expect((bpm / 120.0 - 1.0).abs() < 0.0015, format!("{bpm:.3} BPM"))
    });
    report.check("The track, tick by tick, as on the desktop", {
        let until = board.clocks().min(desktop.clocks());
        println!("    Compared over {until} ticks");
        expect_eq(
            board.channel_messages(until, Some(1)),
            desktop.channel_messages(until, Some(1)),
        )
    });
    report.check(
        "The notes received, sent on a minor third up, as on the desktop",
        {
            let expected: Vec<_> = notes
                .iter()
                .flat_map(|note| [vec![0x91, note + 3, 100], vec![0x81, note + 3, 0]])
                .collect();
            let echoes = |t: &Transcript| -> Vec<_> {
                let all = t.channel_messages(usize::MAX, Some(2));
                all.into_iter().map(|(_, bytes)| bytes).collect()
            };
            expect_eq(echoes(&board), expected.clone()).and(expect_eq(echoes(&desktop), expected))
        },
    );
    report.check(
        "Ends on Stop, with every note stopped",
        ends_stopped(&board),
    );
    report.check("Desktop mseq ends the same", ends_stopped(&desktop));
    Ok(())
}

/// The board and the desktop follow the same clock and transport: they must play the same,
/// tick for tick, and play the track as written whatever the transport does.
fn slave(cli: &Cli, elf: &Path, report: &mut Report) -> Result<()> {
    let board_out = Capture::port(&cli.out)?;
    let desktop_out = Capture::new_virtual(DESKTOP_OUT)?;
    let mut inputs = Outputs::open(&cli.in1, Some(DESKTOP_IN))?;
    let mut board = boot(elf, &cli.logs.join("slave.log"), &board_out)?;
    let desktop = Desktop::start(DESKTOP_OUT, DESKTOP_IN, true)?;
    thread::sleep(Duration::from_millis(200));
    report.check(
        "Sends nothing before the clock source's Start, as the desktop",
        {
            let sent = |capture: &Capture| -> Vec<_> {
                capture
                    .events()
                    .into_iter()
                    .map(|event| event.bytes)
                    .collect()
            };
            expect_eq(sent(&board_out), vec![]).and(expect_eq(sent(&desktop_out), vec![]))
        },
    );

    // The track plays a note of 12 Clocks every 24, from step 0 of each bar of 96.
    inputs.send(&[START])?;
    inputs.clocks(96, 120)?;
    // Stopped on a downbeat: the Continue resumes on one.
    inputs.send(&[STOP])?;
    inputs.clocks(24, 120)?;
    inputs.send(&[CONTINUE])?;
    // Stops with a note playing, for longer than the timeout: the tempo is unknown again.
    inputs.clocks(30, 120)?;
    thread::sleep(Duration::from_secs(1));
    // Restarts while that note plays.
    inputs.send(&[START])?;
    inputs.clocks(48, 140)?;
    // Quits on the next tick. The CC is handled apart from the clock, on the desktop as on the
    // board: it must be in before the next Clock for both to quit on the same tick.
    inputs.send(&QUIT)?;
    thread::sleep(Duration::from_millis(5));
    inputs.clocks(4, 140)?;
    report.check("The board halts after quitting", halts(&mut board));
    desktop.join(QUIT_TIMEOUT)?;
    thread::sleep(Duration::from_millis(200));

    board_out.save(&cli.logs.join("slave-board.txt"))?;
    desktop_out.save(&cli.logs.join("slave-desktop.txt"))?;
    let board = Transcript::new(&board_out.events());
    let desktop = Transcript::new(&desktop_out.events());
    report.check(
        "One Clock out per Clock in, as on the desktop",
        expect_eq(board.clocks(), desktop.clocks()),
    );
    report.check(
        "Start, Stop and Continue on the same ticks as on the desktop",
        expect_eq(board.transport(), desktop.transport()),
    );
    report.check("The notes, tick by tick, as on the desktop", {
        let all = usize::MAX;
        expect_eq(
            board.channel_messages(all, None),
            desktop.channel_messages(all, None),
        )
    });
    report.check(
        "The first Clock after each Start and Continue plays the downbeat",
        both(&board, &desktop, |transcript| {
            let downbeats: Vec<_> = transcript
                .transport()
                .into_iter()
                .filter(|(_, status)| [START, CONTINUE].contains(status))
                .map(|(clock, _)| (clock + 1, (0, IN_C[0])))
                .collect();
            let played: Vec<_> = transcript
                .notes()
                .into_iter()
                .map(|note| (note.clock, note.key))
                .filter(|played| downbeats.contains(played))
                .collect();
            expect_eq(played, downbeats)
        }),
    );
    report.check(
        "Every note lasts its 12 Clocks, across Stop, Continue and Start",
        both(&board, &desktop, |transcript| {
            let notes = transcript.notes();
            let cut: Vec<_> = notes
                .iter()
                .filter(|note| note.clocks != Some(12))
                .collect();
            expect(
                !notes.is_empty() && cut.is_empty(),
                format!("{} notes, these not of 12 Clocks: {cut:?}", notes.len()),
            )
        }),
    );
    report.check(
        "No note-off of a note not playing",
        both(&board, &desktop, |transcript| {
            expect_eq(transcript.stray_note_offs(), vec![])
        }),
    );
    report.check(
        "Measures the clock source's tempo, unknown once it stops",
        {
            let log = std::fs::read_to_string(cli.logs.join("slave.log")).unwrap_or_default();
            let tempi: Vec<_> = log
                .lines()
                .filter_map(|line| {
                    if line.contains("Clock source stopped") {
                        Some(None)
                    } else {
                        let bpm = line.split("Clock source at ").nth(1)?;
                        Some(bpm.split(' ').next()?.parse::<i32>().ok())
                    }
                })
                .collect();
            // Within the truncation of a beat to whole milliseconds, which the desktop shares. The last
            // beat, stretched by the pause after the quit CC, is not checked.
            let near = |bpm: Option<&Option<i32>>, target: i32| {
                bpm.is_some_and(|bpm| bpm.is_some_and(|bpm| (bpm - target).abs() <= 1))
            };
            let restart = tempi.iter().position(Option::is_none);
            let ok = near(tempi.first(), 120)
                && restart.is_some_and(|stop| near(tempi.get(stop + 1), 140));
            expect(ok, format!("tempi in the log: {tempi:?}"))
        },
    );
    report.check(
        "Ends on Stop, with every note stopped, as on the desktop",
        both(&board, &desktop, ends_stopped),
    );
    Ok(())
}

/// A key changed at runtime is saved by the flush task, and played again after a reboot. The
/// scenario leaves the store as it found it, in C.
fn store(cli: &Cli, elf: &Path, report: &mut Report) -> Result<()> {
    let mut inputs = Outputs::open(&cli.in1, None)?;
    for (run, (plays, key_ups, then)) in [
        (IN_C, 1, IN_C_SHARP),
        (IN_C_SHARP, 11, IN_C),
        (IN_C, 0, IN_C),
    ]
    .into_iter()
    .enumerate()
    {
        let board_out = Capture::port(&cli.out)?;
        let mut board = boot(elf, &cli.logs.join(format!("store-{run}.log")), &board_out)?;
        ensure!(
            board_out.wait_for(&[START], Duration::from_secs(2)),
            "The board sent no Start"
        );
        thread::sleep(Duration::from_millis(1500));
        let before = Transcript::new(&board_out.events()).notes_on(1);
        for _ in 0..key_ups {
            inputs.send(&KEY_UP)?;
            thread::sleep(Duration::from_millis(50));
        }
        let changed = board_out.events().len();
        thread::sleep(Duration::from_millis(1500));
        inputs.send(&QUIT)?;
        report.check(
            &format!("Boot {}: halts after quitting", run + 1),
            halts(&mut board),
        );
        let after = Transcript::new(&board_out.events()[changed..]).notes_on(1);
        report.check(
            &format!("Boot {}: plays in the key the last boot saved", run + 1),
            in_key(&before, &plays),
        );
        report.check(
            &format!("Boot {}: plays in the key it changed to", run + 1),
            in_key(&after, &then),
        );
    }
    Ok(())
}

/// Flashes and runs `elf`, with its RTT log in `log`, until its init is done.
///
/// probe-rs resets the board before flashing it, so the firmware that ran before boots again for a
/// moment: `board_out` forgets what it sent, and captures the new firmware only.
fn boot(elf: &Path, log: &Path, board_out: &Capture) -> Result<Board> {
    let board = Board::run(elf, log)?;
    ensure!(
        board.wait_log(FLASHED_LOG, BOOT_TIMEOUT),
        "probe-rs did not flash the board"
    );
    board_out.clear();
    ensure!(
        board.wait_log(BOOTED_LOG, Duration::from_secs(5)),
        "The board did not boot"
    );
    Ok(board)
}

fn halts(board: &mut Board) -> Result<(), String> {
    match board.wait_halt(QUIT_TIMEOUT) {
        Ok(true) => Ok(()),
        Ok(false) => Err("still running".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn ends_stopped(transcript: &Transcript) -> Result<(), String> {
    let hanging = transcript.hanging_notes();
    expect(
        hanging.is_empty(),
        format!("notes left playing: {hanging:?}"),
    )?;
    let tail = transcript.tail();
    expect(
        tail.last() == Some(&vec![STOP]),
        format!("after the last Clock: {tail:02X?}"),
    )
}

/// Runs `check` on the board's transcript, then on the desktop's.
fn both(
    board: &Transcript,
    desktop: &Transcript,
    check: impl Fn(&Transcript) -> Result<(), String>,
) -> Result<(), String> {
    check(board).map_err(|failure| format!("board: {failure}"))?;
    check(desktop).map_err(|failure| format!("desktop: {failure}"))
}

fn in_key(notes: &[u8], key: &[u8; 4]) -> Result<(), String> {
    expect(
        !notes.is_empty() && notes.iter().all(|note| key.contains(note)),
        format!("notes {notes:?}, expected among {key:?}"),
    )
}

fn expect(ok: bool, failure: String) -> Result<(), String> {
    if ok { Ok(()) } else { Err(failure) }
}

fn expect_eq<T: PartialEq + std::fmt::Debug>(board: T, expected: T) -> Result<(), String> {
    expect(
        board == expected,
        format!("got\n      {board:02X?}\n    expected\n      {expected:02X?}"),
    )
}

/// The outcome of each check, printed as it comes.
#[derive(Default)]
struct Report {
    failed: usize,
    passed: usize,
}

impl Report {
    fn check(&mut self, name: &str, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.passed += 1;
                println!("PASS {name}");
            }
            Err(failure) => {
                self.failed += 1;
                println!("FAIL {name}: {failure}");
            }
        }
    }

    fn exit_code(&self) -> ExitCode {
        println!("{} passed, {} failed", self.passed, self.failed);
        if self.failed == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }
}
