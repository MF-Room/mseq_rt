# Writing an MSeq app

An MSeq app is a MIDI sequencer written once, in Rust, that runs on your computer and on the MSeq
board. This guide shows how to write one, from a note on each beat to patterns kept in the board's
memory.

Start your app from [MSeq App Template](https://github.com/MF-Room/mseq_app_template): its README
sets up the project and lists the commands, and its example app uses everything below. Then read
the chapters in order:

| Chapter | What it covers |
|---|---|
| [An app](app) | the trait you implement, and when each of its methods runs |
| [Time and notes](time) | steps, tempo, start and stop, and playing notes |
| [Tracks](tracks) | loops of notes, written in code or read from files |
| [Inputs](inputs) | the MIDI the app receives: notes, knobs, and the clock in slave mode |
| [The store](store) | what the app keeps: its patterns, its settings, what it records |
| [The screen and the log](screen) | what the app shows, and how to debug it |
| [Testing](testing) | running the app in a test, without the board or MIDI ports |
| [The board](board) | its ports, its mode switch and its limits |

Each chapter ends with links to the API it uses, on docs.rs: [mseq_rt], [mseq_core] (the
sequencer), [objshelf] (the store) and [mseq_tracks] (tracks from files).

[mseq_rt]: https://docs.rs/mseq_rt
[mseq_core]: https://docs.rs/mseq_core
[objshelf]: https://docs.rs/objshelf
[mseq_tracks]: https://docs.rs/mseq_tracks
