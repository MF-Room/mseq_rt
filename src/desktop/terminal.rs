//! The app's screen, printed in the terminal as the board shows it: [`TEXT_LINES`] lines of
//! [`TEXT_COLUMNS`] characters, in a frame the size of the screen.

use std::io::{self, IsTerminal, Write};
use std::iter;
use std::sync::mpsc::Receiver;

use crate::{TEXT_COLUMNS, TEXT_LINES, text_lines};

/// What the screen thread receives.
pub(crate) enum ScreenMsg {
    /// The screen after a call into the app.
    Show(String),
    /// The run is over.
    Stop,
}

/// A frame's top or bottom border.
fn border(left: char, right: char) -> impl Iterator<Item = char> {
    iter::once(left)
        .chain(iter::repeat_n('─', TEXT_COLUMNS))
        .chain([right, '\n'])
}

/// The screen as the board shows it, in a frame: the lines that fit, padded.
pub(crate) fn frame(text: &str) -> String {
    let mut lines = text_lines(text);
    let mut frame: String = border('┌', '┐').collect();
    for _ in 0..TEXT_LINES {
        let line = lines.next().unwrap_or("");
        let pad = TEXT_COLUMNS - line.chars().count();
        frame.extend(iter::once('│').chain(line.chars()));
        frame.extend(iter::repeat_n(' ', pad).chain(['│', '\n']));
    }
    frame.extend(border('└', '┘'));
    frame
}

/// Prints the screens received on stdout, until `Stop`.
pub(crate) fn show_on_stdout(screens: Receiver<ScreenMsg>) {
    // Not locked for the whole run: mseq prints its port prompts to stdout too.
    let stdout = io::stdout();
    let terminal = stdout.is_terminal();
    show(screens, stdout, terminal);
}

/// Prints each screen received that differs from the last one printed, as the board shows it
/// again only when it changes, until `Stop`. In a terminal, each frame replaces the last one at the
/// top of it.
pub(crate) fn show(screens: Receiver<ScreenMsg>, mut out: impl Write, terminal: bool) {
    // Home, then clear to the end of the screen: the frame stays in place.
    let home = if terminal { "\x1B[H\x1B[0J" } else { "" };
    let mut shown = None;
    while let Ok(ScreenMsg::Show(screen)) = screens.recv() {
        if shown.as_ref() == Some(&screen) {
            continue;
        }
        let written = write!(out, "{home}{}", frame(&screen)).and_then(|()| out.flush());
        if written.is_err() {
            // Nowhere to print any more, as when stdout is closed.
            return;
        }
        shown = Some(screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn the_screen_is_framed_as_the_board_shows_it() {
        let long = "x".repeat(30);
        let frame = frame(&format!("120 BPM\n{long}"));
        let lines = frame.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), TEXT_LINES + 2);
        assert!(
            lines
                .iter()
                .all(|line| line.chars().count() == TEXT_COLUMNS + 2)
        );
        assert_eq!(lines[0], format!("┌{}┐", "─".repeat(TEXT_COLUMNS)));
        assert_eq!(lines[1], "│120 BPM              │");
        assert_eq!(lines[2], format!("│{}│", "x".repeat(TEXT_COLUMNS)));
        assert_eq!(lines[3], format!("│{}│", " ".repeat(TEXT_COLUMNS)));
        assert_eq!(lines[7], format!("└{}┘", "─".repeat(TEXT_COLUMNS)));
    }

    fn sent(screens: &[&str], stop: bool) -> Receiver<ScreenMsg> {
        let (sender, received) = mpsc::channel();
        for screen in screens {
            sender.send(ScreenMsg::Show(screen.to_string())).unwrap();
        }
        if stop {
            sender.send(ScreenMsg::Stop).unwrap();
            // Not printed: sent after the Stop.
            sender.send(ScreenMsg::Show("late".to_string())).unwrap();
        }
        received
    }

    #[test]
    fn only_a_changed_screen_is_printed() {
        let mut out = Vec::new();
        show(
            sent(&["Beat 0", "Beat 0", "Beat 1", "Beat 1", "Beat 0"], true),
            &mut out,
            false,
        );
        let out = String::from_utf8(out).unwrap();
        assert_eq!(out, ["Beat 0", "Beat 1", "Beat 0"].map(frame).concat());
    }

    #[test]
    fn in_a_terminal_each_frame_goes_home_first() {
        let mut out = Vec::new();
        show(sent(&["Beat 0", "Beat 1"], false), &mut out, true);
        let out = String::from_utf8(out).unwrap();
        assert_eq!(out.matches("\x1B[H\x1B[0J┌").count(), 2);
    }
}
