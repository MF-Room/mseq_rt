# The screen and the log

## The screen

`screen` returns the text the screen shows: the first 6 lines, each cut to 21 characters. The
board draws ASCII only: other characters show as `?`. On your computer, the terminal prints the
same text.

```rust
use mseq_rt::mseq_core::Context;

fn screen(context: &Context, pattern: &str) -> String {
    let bpm = match context.get_bpm() {
        Some(bpm) => format!("{bpm} BPM"),
        None => "--- BPM".into(),
    };
    let beat = context.get_step() / 24;
    // Right-aligned in the 21 columns: `{:>21}`.
    format!("{bpm}  Beat {beat}\n{pattern:>21}")
}
```

The board checks the screen every 50 ms and redraws it when the text changes. The clock waits
while `screen` runs: format a few values, and read nothing from the store. `mseq_rt::text_lines`
gives the lines as the screen shows them, for a test.

## The log

Log with the [log] crate's macros: `error!`, `warn!`, `info!`, `debug!`.

- **On your computer,** the log goes to the terminal, at the level of `RUST_LOG`: `info` by
  default in the template.
- **On the board,** it goes out through an STLink debug probe, at the level of `MSEQ_LOG_LEVEL`,
  set when the firmware is built. Without an STLink there is no log, and a panic stops the board
  with its message unseen.

So debug on your computer, or in a test (see [Testing](testing)): both run the app as the
board does, step for step.

## Random choices

`mseq_rt::seed()` gives a random number, new on each run, to seed your app's random generator. The
log shows it at startup. To play a run again, with the same choices for the same input:
`MSEQ_SEED=<seed> cargo run` on your computer, or `MSEQ_SEED=<seed> cargo load`, which builds it
into the board's firmware.

**API:** [`App::screen`], [`text_lines`], [`seed`], [log].

[`App::screen`]: https://docs.rs/mseq_rt/latest/mseq_rt/trait.App.html#method.screen
[`text_lines`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.text_lines.html
[`seed`]: https://docs.rs/mseq_rt/latest/mseq_rt/fn.seed.html
[log]: https://docs.rs/log
