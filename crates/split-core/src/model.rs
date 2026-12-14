//! Domain model: the things a person builds and saves.
//!
//! Vocabulary:
//! - **Focus** and **Rest** are the two sides of a split.
//! - A **Split** is one focus block plus one rest block, each with its own music.
//! - A **Stack** is an ordered list of splits (each repeated N times).
//! - A **Session** is a stack while it runs (see `engine`).

use serde::{Deserialize, Serialize};

/// Pseudo URI for the user's Liked Songs, which have no public context URI.
pub const LIKED_URI: &str = "split:liked";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Playlist,
    Album,
    Artist,
    Liked,
}

/// Where a side's music comes from.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Source {
    pub uri: String,
    pub kind: SourceKind,
    pub name: String,
    #[serde(default)]
    pub image_url: Option<String>,
    /// Owner or artist line shown under the name.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Number of tracks when Spotify tells us.
    #[serde(default)]
    pub total: Option<u32>,
}

impl Source {
    pub fn liked(total: Option<u32>) -> Self {
        Source {
            uri: LIKED_URI.to_string(),
            kind: SourceKind::Liked,
            name: "Liked Songs".to_string(),
            image_url: None,
            subtitle: None,
            total,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlayOrder {
    #[default]
    Shuffle,
    InOrder,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PhaseKind {
    Focus,
    Rest,
}

/// One side of a split: how long, and what plays.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Side {
    /// Target length in seconds. The real block lands near this (see `landing`).
    pub secs: u32,
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default)]
    pub order: PlayOrder,
}

/// A saved focus + rest pair.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Split {
    pub id: String,
    pub name: String,
    pub focus: Side,
    pub rest: Side,
}

impl Split {
    pub fn total_secs(&self) -> u32 {
        self.focus.secs + self.rest.secs
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StackEntry {
    pub split: Split,
    pub repeat: u32,
}

/// What the person asks the engine to run.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StackPlan {
    pub entries: Vec<StackEntry>,
    /// Optional hard finish time (epoch millis). The last block fades out and
    /// the bell rings at this moment.
    #[serde(default)]
    pub finish_at_ms: Option<i64>,
}

impl StackPlan {
    pub fn nominal_secs(&self) -> u64 {
        self.entries
            .iter()
            .map(|e| e.split.total_secs() as u64 * e.repeat as u64)
            .sum()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Length of the volume ramp before the final bell, in seconds.
    pub wind_down_secs: u32,
    /// Ring the bell when the stack ends.
    pub bell: bool,
    /// How long before a song's end the switch command is sent, in millis.
    pub lead_ms: u32,
    /// Fade length when a block has to end in the middle of a song.
    pub cut_fade_secs: u32,
    /// Try to open the Spotify app in the background when no device is found.
    pub launch_spotify: bool,
    /// Pause the music when the stack ends (after the fade).
    pub pause_at_end: bool,
    pub tutorial_seen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wind_down_secs: 150,
            bell: true,
            lead_ms: 700,
            cut_fade_secs: 5,
            launch_spotify: true,
            pause_at_end: true,
            tutorial_seen: false,
        }
    }
}

/// Validation errors a plan can have before it starts.
pub fn validate_plan(plan: &StackPlan) -> Result<(), String> {
    if plan.entries.is_empty() {
        return Err("Add at least one split to the stack.".into());
    }
    for e in &plan.entries {
        if e.repeat == 0 {
            return Err(format!("\"{}\" is set to repeat 0 times.", e.split.name));
        }
        if e.split.focus.secs < 60 {
            return Err(format!("\"{}\" needs at least 1 minute of focus.", e.split.name));
        }
        if e.split.focus.source.is_none() {
            return Err(format!("Pick focus music for \"{}\".", e.split.name));
        }
        if e.split.rest.secs > 0 && e.split.rest.source.is_none() {
            return Err(format!("Pick rest music for \"{}\".", e.split.name));
        }
    }
    Ok(())
}
