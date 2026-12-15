//! DialedIn core: a focus timer that runs on Spotify playlists.
//!
//! - `model`: splits, stacks, settings.
//! - `landing`: where a block ends (pure, heavily tested).
//! - `schedule`: stack to timeline, with an optional fixed finish time.
//! - `engine`: the async task that runs a session against Spotify.
//! - `spotify`: the API trait, the HTTP client, PKCE auth, and a simulator.
//! - `app`: persistence and the JSON command surface used by the UI shells.

pub mod app;
pub mod clock;
pub mod engine;
pub mod landing;
pub mod model;
pub mod schedule;
pub mod spotify;
pub mod store;
pub mod util;
