//! Domain model: the things a person builds and saves.
//!
//! Vocabulary:
//! - **Focus** and **Rest** are the two sides of a pomo.
//! - A **Pomo** is one focus block plus one rest block, each with its own music.
//! - A **Schedule** is an ordered list of pomos (each repeated N times).
//! - A **Session** is a schedule while it runs (see `engine`).

use serde::{Deserialize, Serialize};

/// Pseudo URI for the user's Liked Songs, which have no public context URI.
pub const LIKED_URI: &str = "dialedin:liked";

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

/// One side of a pomo: how long, and what plays.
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
pub struct Pomo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub focus: Side,
    pub rest: Side,
}

impl Pomo {
    pub fn total_secs(&self) -> u32 {
        self.focus.secs + self.rest.secs
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ScheduleEntry {
    pub pomo: Pomo,
    pub repeat: u32,
}

/// What the person asks the engine to run.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SchedulePlan {
    pub entries: Vec<ScheduleEntry>,
    /// Optional hard finish time (epoch millis). The last block fades out and
    /// the bell rings at this moment.
    #[serde(default)]
    pub finish_at_ms: Option<i64>,
}

impl SchedulePlan {
    pub fn nominal_secs(&self) -> u64 {
        self.entries.iter().map(|e| e.pomo.total_secs() as u64 * e.repeat as u64).sum()
    }
}

/// A named rhythm offered when a pomo is made.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub name: String,
    pub focus_min: u32,
    pub rest_min: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub presets: Vec<Preset>,
    /// Length of the fade before the final bell, in seconds.
    pub wind_down_secs: u32,
    /// Ring the bell when the schedule ends.
    pub bell: bool,
    /// How long before a song's end the switch command is sent, in millis.
    pub lead_ms: u32,
    /// Fade length when a block has to end in the middle of a song.
    pub cut_fade_secs: u32,
    /// Try to open the Spotify app in the background when no device is found.
    pub launch_spotify: bool,
    /// Pause the music when the schedule ends (after the fade).
    pub pause_at_end: bool,
    pub tutorial_seen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let preset = |name: &str, focus_min, rest_min| Preset { name: name.into(), focus_min, rest_min };
        Settings {
            presets: vec![preset("Manager mode", 25, 5), preset("Maker mode", 45, 15), preset("Deep work", 75, 33)],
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
pub fn validate_plan(plan: &SchedulePlan) -> Result<(), String> {
    if plan.entries.is_empty() {
        return Err("Add at least one pomo to the schedule.".into());
    }
    for e in &plan.entries {
        if e.repeat == 0 {
            return Err(format!("\"{}\" is set to repeat 0 times.", e.pomo.name));
        }
        if e.pomo.focus.secs < 60 {
            return Err(format!("\"{}\" needs at least 1 minute of focus.", e.pomo.name));
        }
        if e.pomo.focus.source.is_none() {
            return Err(format!("Pick focus music for \"{}\".", e.pomo.name));
        }
        if e.pomo.rest.secs > 0 && e.pomo.rest.source.is_none() {
            return Err(format!("Pick rest music for \"{}\".", e.pomo.name));
        }
    }
    Ok(())
}
