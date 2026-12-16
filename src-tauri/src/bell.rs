//! The end-of-schedule bell, played with whatever the system already has.

use std::path::Path;
use std::process::{Command, Stdio};

pub fn ring(path: Option<&Path>) {
    let Some(path) = path else {
        tracing::warn!("bell sound is missing from the app bundle");
        return;
    };
    let players: &[&str] = if cfg!(target_os = "macos") { &["afplay"] } else { &["paplay", "aplay"] };
    for player in players {
        let started =
            Command::new(player).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if started.is_ok() {
            return;
        }
    }
    tracing::warn!("no audio player found for the bell");
}
