//! The end-of-session bell, played with the player every Mac has.

use std::path::Path;
use std::process::{Command, Stdio};

pub fn ring(path: Option<&Path>) {
    let Some(path) = path else {
        tracing::warn!("bell sound is missing from the app bundle");
        return;
    };
    let started =
        Command::new("afplay").arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Err(e) = started {
        tracing::warn!("the bell could not be played: {e}");
    }
}
