//! Hardware-in-the-loop tests of mseq_rt's board kernel.
//!
//! The tester drives the board's MIDI IN and captures its MIDI OUT through the host's MIDI
//! interface. It also runs the board's app through desktop mseq, on virtual ports, and feeds both
//! the same input: the board must play what the desktop plays.
//!
//! Each scenario starts with the board's store in C, as the desktop's new store is: if a run that
//! failed or a session by hand left another key, the tester moves it to C first. The desktop gets
//! the seed the board logs, so that the app's random choices are the same on both:
//! `MSEQ_SEED=0x… make hil` builds the board with a run's seed, to replay it. Logs and captures go to `target/hil/`.
//!
//! - **master:** both play on their own clocks, echo the same notes, then quit. Checks: the track
//!   tick for tick against the desktop, the echoes, the tempo within the RTC's steps, Start first,
//!   Stop last with no note left playing, and the halt.
//! - **slave:** the tester clocks both with Start, Stop, Continue, a stopped clock, a restart while
//!   a note plays and a tempo change, sends two CC 22, then quits them. Checks: nothing sent
//!   before the clock source's Start; the same Clocks, transport and notes, tick for tick; the
//!   downbeat on the first Clock after each Start and Continue; CC 22 moving both to the same
//!   random keys; every note lasting its length, with no note-off of a note not playing; the tempo
//!   measured, and unknown once the clock stops; Stop last, with no note left playing.
//! - **store:** over four boots, a key changed at runtime is saved by the flush task and played
//!   after the next boot: a semitone up, back to C, at random by CC 22, then back to C.
//!
//! It needs access to the MIDI devices (on Linux, the `audio` group: `scripts/hil.sh` uses `sg
//! audio` when the session lacks it). MIDI SYNC and USB MIDI are only built, not tested: in slave
//! mode, the board follows the first input to send a clock, here MIDI IN.

mod board;
mod desktop;
mod midi;
mod transcript;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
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
const BOOTED_LOG: &str = "Ready";

/// The demo app's CCs.
const KEY_UP: [u8; 3] = [0xB0, 20, 127];
const RANDOM_KEY: [u8; 3] = [0xB0, 22, 127];
const QUIT: [u8; 3] = [0xB0, 108, 127];

/// The keys, by semitones above C, as the demo logs them.
const KEYS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// The demo's track, an arpeggio of C major 7, by semitones above its key: C, E, G, B in C.
const ARPEGGIO: [u8; 4] = [0, 4, 7, 11];
/// The track's first note, in C: C4.
const DOWNBEAT: u8 = 48;

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    scenario: Scenario,
    /// Host MIDI output wired to the board's MIDI IN (part of its name).
    #[arg(long, env = "MIDI_IN", default_value = "ESI MIDIMATE eX MIDI 1")]
    midi_in: String,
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
        /// Firmware built with `MSEQ_MODE=master`.
        elf: PathBuf,
    },
    /// Slave mode: the board follows MIDI IN's clock and transport, then quits; as desktop mseq.
    Slave {
        /// Firmware built with `MSEQ_MODE=slave`.
        elf: PathBuf,
    },
    /// The store: a key saved at runtime is played again after a reboot.
    Store {
        /// Firmware built with `MSEQ_MODE=master`.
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
    let mut inputs = Outputs::open(&cli.midi_in, Some(DESKTOP_IN))?;
    let mut board = boot_in_c(cli, elf, "master", &board_out, &mut inputs)?;
    ensure!(
        board_out.wait_for(&[START], Duration::from_secs(2)),
        "The board sent no Start"
    );
    let desktop = Desktop::start(DESKTOP_OUT, DESKTOP_IN, false, seed_of(&board)?)?;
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
    let mut inputs = Outputs::open(&cli.midi_in, Some(DESKTOP_IN))?;
    let mut board = boot(elf, &cli.logs.join("slave.log"), &board_out)?;
    // A slave plays nothing before its clock source starts: it can move to C now.
    move_to_c(&board, &mut inputs)?;
    let seed = seed_of(&board)?;
    let desktop = Desktop::start(DESKTOP_OUT, DESKTOP_IN, true, seed)?;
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
    // Restarts while that note plays. Before the third beat and before the fourth, CC 22 moves
    // the key at random, between two Clocks, for both to change it on the same tick: the same
    // seed, the same keys. Not before: the first beat after the restart, 25 Clocks, measures the
    // tempo.
    inputs.send(&[START])?;
    inputs.clocks(48, 140)?;
    for _ in 0..2 {
        inputs.send(&RANDOM_KEY)?;
        thread::sleep(Duration::from_millis(5));
        inputs.clocks(24, 140)?;
    }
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
                .map(|(clock, _)| (clock + 1, (0, DOWNBEAT)))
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
    report.check("CC 22 moves both to the same random keys", {
        // The beats after the last Start: two in C, then one after each CC 22.
        let beats = |transcript: &Transcript| -> Vec<u8> {
            let restart = transcript
                .transport()
                .into_iter()
                .filter(|&(_, status)| status == START)
                .map(|(clock, _)| clock)
                .next_back()
                .unwrap_or(0);
            let notes = transcript.notes().into_iter();
            notes
                .filter(|note| note.clock > restart)
                .map(|note| note.key.1)
                .collect()
        };
        let (board_beats, desktop_beats) = (beats(&board), beats(&desktop));
        // Beat `i` of the bar plays its degree of the arpeggio, above the key.
        let keys: Vec<u8> = board_beats
            .iter()
            .zip(ARPEGGIO.iter().cycle())
            .map(|(note, degree)| (note + 12 - degree) % 12)
            .collect();
        let names: Vec<_> = keys.iter().map(|&key| KEYS[usize::from(key)]).collect();
        println!("    Seed {seed:#018x}: beats in {}", names.join(", "));
        let moved = keys.len() == 4
            && board_beats[0] == DOWNBEAT
            && keys[1] == 0
            && keys[2] != keys[1]
            && keys[3] != keys[2];
        expect(moved, format!("beats {board_beats:?}, in {names:?}"))
            .and(expect_eq(board_beats, desktop_beats))
    });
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

/// A key changed at runtime is saved by the flush task, and played again after a reboot: up a
/// semitone, then 11 more, back to C, then at random by CC 22, then back to C. The scenario leaves
/// the store in C.
fn store(cli: &Cli, elf: &Path, report: &mut Report) -> Result<()> {
    let mut inputs = Outputs::open(&cli.midi_in, None)?;
    // The key the last boot saved.
    let mut saved = 0;
    for (run, change) in [
        Change::KeyUps(1),
        Change::KeyUps(11),
        Change::Random,
        Change::BackToC,
    ]
    .into_iter()
    .enumerate()
    {
        let board_out = Capture::port(&cli.out)?;
        let name = format!("store-{run}");
        let mut board = if run == 0 {
            boot_in_c(cli, elf, &name, &board_out, &mut inputs)?
        } else {
            boot(elf, &cli.logs.join(format!("{name}.log")), &board_out)?
        };
        ensure!(
            board_out.wait_for(&[START], Duration::from_secs(2)),
            "The board sent no Start"
        );
        thread::sleep(Duration::from_millis(1500));
        let before = Transcript::new(&board_out.events()).notes_on(1);
        let (cc, count) = match change {
            Change::KeyUps(count) => (KEY_UP, count),
            Change::Random => (RANDOM_KEY, 1),
            Change::BackToC => (KEY_UP, (12 - saved) % 12),
        };
        for _ in 0..count {
            inputs.send(&cc)?;
            thread::sleep(Duration::from_millis(50));
        }
        let changed = board_out.events().len();
        thread::sleep(Duration::from_millis(1500));
        // A random key is known once drawn: the board logs it.
        let key = match change {
            Change::Random => logged_key(&board)?,
            _ => (saved + count) % 12,
        };
        inputs.send(&QUIT)?;
        report.check(
            &format!("Boot {}: halts after quitting", run + 1),
            halts(&mut board),
        );
        let after = Transcript::new(&board_out.events()[changed..]).notes_on(1);
        report.check(
            &format!(
                "Boot {}: plays in the key the last boot saved, {}",
                run + 1,
                KEYS[usize::from(saved)]
            ),
            in_key(&before, saved),
        );
        let changed_to = match change {
            Change::Random => "moves to a random key",
            _ => "plays in the key it changed to",
        };
        report.check(
            &format!("Boot {}: {changed_to}, {}", run + 1, KEYS[usize::from(key)]),
            in_key(&after, key).and(expect(key != saved, "the key did not change".into())),
        );
        saved = key;
    }
    Ok(())
}

/// What a boot of the store scenario does to the key.
#[derive(Clone, Copy)]
enum Change {
    /// Moves it up this many semitones.
    KeyUps(u8),
    /// Moves it at random, by CC 22.
    Random,
    /// Moves it up to C.
    BackToC,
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

/// Boots the board as [`boot`] does, in C: if its store holds another key, moves it to C, then
/// boots it again, so that it plays in C from its first tick. A board in master mode starts
/// playing as it boots.
fn boot_in_c(
    cli: &Cli,
    elf: &Path,
    name: &str,
    board_out: &Capture,
    inputs: &mut Outputs,
) -> Result<Board> {
    let log = cli.logs.join(format!("{name}.log"));
    let mut board = boot(elf, &log, board_out)?;
    if !move_to_c(&board, inputs)? {
        return Ok(board);
    }
    // The app quits once the key is saved, and the board flushes the store before it halts.
    inputs.send_board(&QUIT)?;
    ensure!(board.wait_halt(QUIT_TIMEOUT)?, "The board did not quit");
    drop(board);
    fs::rename(&log, cli.logs.join(format!("{name}-to-c.log")))?;
    let board = boot(elf, &log, board_out)?;
    let key = logged_key(&board)?;
    ensure!(
        key == 0,
        "The board plays in {} after moving to C",
        KEYS[usize::from(key)]
    );
    Ok(board)
}

/// Moves the key of the board, booted, to C, by CC 20: whether it had to.
fn move_to_c(board: &Board, inputs: &mut Outputs) -> Result<bool> {
    let key = logged_key(board)?;
    if key == 0 {
        return Ok(false);
    }
    println!(
        "    The board's store holds {}: moving it to C",
        KEYS[usize::from(key)]
    );
    for _ in key..12 {
        inputs.send_board(&KEY_UP)?;
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_millis(100));
    let key = logged_key(board)?;
    ensure!(
        key == 0,
        "The board is in {} after moving to C",
        KEYS[usize::from(key)]
    );
    Ok(true)
}

/// The key the demo on the board last logged: the one it boots in, or the last it moved to.
fn logged_key(board: &Board) -> Result<u8> {
    let log = board.log();
    let key = log
        .lines()
        .filter_map(|line| {
            // The source, then the message, which may say "demo" too.
            let (_, message) = line.split_once(" demo ")?;
            let message = message.trim_start();
            let rest = message
                .strip_prefix("Playing demo in ")
                .or_else(|| message.strip_prefix("Key "))?;
            rest.split([' ', ',']).next()
        })
        .next_back()
        .context("The board logged no key")?;
    let index = KEYS
        .iter()
        .position(|name| *name == key)
        .with_context(|| format!("The board logged the key {key:?}"))?;
    Ok(index as u8)
}

/// The seed the board logs at boot.
fn seed_of(board: &Board) -> Result<u64> {
    let log = board.log();
    let hex = log
        .split(", seed 0x")
        .nth(1)
        .and_then(|rest| rest.get(..16))
        .context("The board logged no seed")?;
    u64::from_str_radix(hex, 16).with_context(|| format!("The board logged the seed {hex:?}"))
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

/// Whether `notes`, some at least, are the track's in `key`, in semitones above C, in any octave.
fn in_key(notes: &[u8], key: u8) -> Result<(), String> {
    let in_key = |note: &u8| {
        ARPEGGIO
            .iter()
            .any(|degree| (degree + key) % 12 == note % 12)
    };
    expect(
        !notes.is_empty() && notes.iter().all(in_key),
        format!(
            "notes {notes:?}, expected the arpeggio in {}",
            KEYS[usize::from(key)]
        ),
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
