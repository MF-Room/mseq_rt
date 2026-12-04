//! The screen's text: what of [`App::screen`](crate::App::screen) the screen shows.

/// Characters a line of the screen shows: the board's 6 × 10 font, across its 128 pixels.
pub const TEXT_COLUMNS: usize = 21;

/// Lines the screen shows: the board's 6 × 10 font, down its 64 pixels.
pub const TEXT_LINES: usize = 6;

/// The lines of `text` that the screen shows: the first [`TEXT_LINES`], each cut to
/// [`TEXT_COLUMNS`] characters. Both platforms show these.
pub fn text_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .take(TEXT_LINES)
        .map(|line| match line.char_indices().nth(TEXT_COLUMNS) {
            Some((end, _)) => &line[..end],
            None => line,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::String, vec::Vec};

    #[test]
    fn lines_are_cut_to_the_screen() {
        let long = "x".repeat(30);
        let text = ["1", long.as_str(), "3", "4", "5", "6", "7"].join("\n");
        let lines = text_lines(&text).collect::<Vec<_>>();
        assert_eq!(lines.len(), TEXT_LINES);
        assert_eq!(lines[1], "x".repeat(TEXT_COLUMNS));
        assert_eq!(lines[5], "6");
    }

    #[test]
    fn lines_are_cut_in_characters() {
        let notes = "C♯".repeat(20);
        let line = text_lines(&notes).next().unwrap();
        assert_eq!(line, "C♯".repeat(20).chars().take(21).collect::<String>());
    }

    #[test]
    fn short_text_is_kept_whole() {
        assert_eq!(
            text_lines("120 BPM\n\nBeat 3").collect::<Vec<_>>(),
            ["120 BPM", "", "Beat 3"]
        );
        assert_eq!(text_lines("").count(), 0);
    }
}
