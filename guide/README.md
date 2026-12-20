# Writing an MSeq app

An MSeq app is a MIDI sequencer written in Rust. You write it once, and it runs on your computer
and on the MSeq board. This guide shows how to write one. Its first chapter writes an app that
plays a note on each beat, and the next ones show how to add saved patterns, tracks, MIDI inputs,
the screen and tests.

Start your app from [MSeq App Template](https://github.com/MF-Room/mseq_app_template). Its README
says what to install, how to make your own copy, and which commands run the app. Then read the
chapters in order:

| Chapter | What it covers |
|---|---|
| [An app](app) | The trait you implement, and when each of its methods runs |
| [Time and notes](time) | Steps, tempo, start and stop, and playing notes |
| [The store](store) | What the app keeps: its patterns, its settings, what it records |
| [Loading the store](load) | Filling the store from your files, and keeping what the app made |
| [Tracks](tracks) | Tracks of your own, and loops of notes loaded from files into the store |
| [Inputs](inputs) | The MIDI the app receives: notes, knobs, and the clock in slave mode |
| [The screen and the log](screen) | What the app shows, and how to debug it |
| [Testing](testing) | Running the app in a test, without the board or MIDI ports |
| [The board](board) | Its ports, its mode switch and its limits |

Each chapter ends with links to the API it uses, on docs.rs: [mseq_rt], [mseq_core] (the
sequencer), [objshelf] (the store) and [mseq_tracks] (tracks from files).

[mseq_rt]: https://docs.rs/mseq_rt
[mseq_core]: https://docs.rs/mseq_core
[objshelf]: https://docs.rs/objshelf
[mseq_tracks]: https://docs.rs/mseq_tracks
