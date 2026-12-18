//! dialedin core: a pomodoro timer that plays your focus music and recharge sounds.
//!
//! - `model`: pomos, schedules, settings.
//! - `landing`: where a block ends (pure, heavily tested).
//! - `timeline`: a session's pomos as blocks in time, with an optional set ending time.
//! - `engine`: the async task that runs a session against Spotify.
//! - `spotify`: the API trait, the HTTP client, PKCE auth, and a simulator.
//! - `app`: persistence and the JSON command surface used by the UI shells.

pub mod app;
pub mod clock;
pub mod engine;
pub mod landing;
pub mod lineup;
pub mod model;
pub mod spotify;
pub mod store;
pub mod timeline;
pub mod uninstall;
pub mod util;
