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

/// `text` in lines of at most [`TEXT_COLUMNS`] characters, for the board's panic screen: broken at
/// its own line breaks, and at spaces, which the breaks drop. A word longer than a line is cut.
#[cfg(any(test, target_os = "none"))]
pub(crate) fn wrap(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| {
        let mut rest = Some(line);
        core::iter::from_fn(move || {
            let text = rest?;
            // Where the character past the line starts: none, and the text fits.
            let Some((end, _)) = text.char_indices().nth(TEXT_COLUMNS) else {
                rest = None;
                return Some(text);
            };
            let at = if text[end..].starts_with(' ') {
                end
            } else {
                match text[..end].rfind(' ') {
                    Some(space) if space > 0 => space,
                    _ => end,
                }
            };
            let next = text[at..].trim_start_matches(' ');
            rest = (!next.is_empty()).then_some(next);
            Some(text[..at].trim_end_matches(' '))
        })
    })
}

/// The last two parts of `path`, the folder and the file: `app/lib.rs` of a panic's location.
#[cfg(any(test, target_os = "none"))]
pub(crate) fn short_path(path: &str) -> &str {
    match path.rmatch_indices(['/', '\\']).nth(1) {
        Some((at, _)) => &path[at + 1..],
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::String, vec::Vec};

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

    #[test]
    fn wrap_breaks_at_spaces() {
        let message = "called `Option::unwrap()` on a `None` value";
        assert_eq!(
            wrap(message).collect::<Vec<_>>(),
            ["called", "`Option::unwrap()` on", "a `None` value"]
        );
        assert_eq!(
            wrap("index out of bounds: the len is 3 but the index is 5").collect::<Vec<_>>(),
            ["index out of bounds:", "the len is 3 but the", "index is 5"]
        );
    }

    #[test]
    fn wrap_cuts_long_words_and_keeps_line_breaks() {
        let word = "x".repeat(30);
        assert_eq!(
            wrap(&word).collect::<Vec<_>>(),
            ["x".repeat(TEXT_COLUMNS), "x".repeat(9)]
        );
        assert_eq!(
            wrap("Store: busy\n\nnot found").collect::<Vec<_>>(),
            ["Store: busy", "", "not found"]
        );
        // A space right past the line breaks it, and the spaces around a break go.
        let exact = format!("{}  next", "y".repeat(TEXT_COLUMNS));
        assert_eq!(
            wrap(&exact).collect::<Vec<_>>(),
            ["y".repeat(TEXT_COLUMNS).as_str(), "next"]
        );
        assert_eq!(wrap("").count(), 0);
        assert_eq!(wrap("C♯ ".repeat(10).trim_end()).count(), 2);
    }

    #[test]
    fn short_path_keeps_the_folder_and_the_file() {
        assert_eq!(short_path("app/lib.rs"), "app/lib.rs");
        assert_eq!(
            short_path("/home/me/.cargo/registry/src/objshelf-0.3.0/src/lib.rs"),
            "src/lib.rs"
        );
        assert_eq!(short_path(r"C:\Users\me\app\lib.rs"), r"app\lib.rs");
        assert_eq!(short_path("lib.rs"), "lib.rs");
    }
}
