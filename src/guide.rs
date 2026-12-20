#![doc = include_str!("../guide/README.md")]
//!
//! The chapters are the Markdown files of the repository's `guide/` folder, which mfroom.org shows
//! too. Their examples run as this crate's tests.

#[doc = include_str!("../guide/app.md")]
pub mod app {}

#[doc = include_str!("../guide/time.md")]
pub mod time {}

#[doc = include_str!("../guide/store.md")]
pub mod store {}

#[doc = include_str!("../guide/load.md")]
pub mod load {}

#[doc = include_str!("../guide/tracks.md")]
pub mod tracks {}

#[doc = include_str!("../guide/inputs.md")]
pub mod inputs {}

#[doc = include_str!("../guide/screen.md")]
pub mod screen {}

#[doc = include_str!("../guide/testing.md")]
pub mod testing {}

#[doc = include_str!("../guide/board.md")]
pub mod board {}
