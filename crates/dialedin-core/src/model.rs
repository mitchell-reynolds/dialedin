//! Domain model: the things a person builds and saves.
//!
//! Vocabulary:
//! - A **Pomo** is a Focus Block plus a Recharge Block, each with its own sound.
//! - A **Schedule** is a saved list of pomos. It refers to them by id, so
//!   editing a pomo changes every schedule that uses it.
//! - A **Session** is the pomos that run now: a schedule that was started, or
//!   pomos put together on the Session page (see `engine`).

use serde::{Deserialize, Deserializer, Serialize};

/// Pseudo URI for the user's Liked Songs, which have no public context URI.
pub const LIKED_URI: &str = "dialedin:liked";
/// A block with no music.
pub const SILENCE_URI: &str = "dialedin:silence";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Playlist,
    Album,
    Artist,
    Liked,
    /// No music: whatever is playing is paused for the block.
    Silence,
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

    pub fn silence() -> Self {
        Source {
            uri: SILENCE_URI.to_string(),
            kind: SourceKind::Silence,
            name: "Silence".to_string(),
            image_url: None,
            subtitle: None,
            total: None,
        }
    }

    pub fn is_silence(&self) -> bool {
        self.kind == SourceKind::Silence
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
    Recharge,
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

/// A saved focus + recharge pair.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pomo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub focus: Side,
    #[serde(alias = "rest")]
    pub recharge: Side,
}

/// A named list of pomos, by id. One pomo may be in it several times.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Schedule {
    /// Empty until the schedule is saved.
    pub id: String,
    pub name: String,
    #[serde(alias = "entries", deserialize_with = "pomo_ids")]
    pub pomos: Vec<String>,
    /// The time of day a session started from it has to end, as "HH:MM".
    /// Without one the session ends when its pomos do.
    #[serde(default)]
    pub ends_at: Option<String>,
}

/// Before 1.0 the list held `{pomo_id, repeat}` instead of plain ids.
fn pomo_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Item {
        Id(String),
        Repeated {
            #[serde(alias = "split_id")]
            pomo_id: String,
            repeat: usize,
        },
    }
    let items = Vec::<Item>::deserialize(d)?.into_iter();
    Ok(items
        .flat_map(|i| match i {
            Item::Id(id) => vec![id],
            Item::Repeated { pomo_id, repeat } => vec![pomo_id; repeat.min(24)],
        })
        .collect())
}

/// What the person asks the engine to run.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionPlan {
    pub pomos: Vec<Pomo>,
    /// Optional hard finish time (epoch millis). The last block fades out and
    /// the bell rings at this moment.
    #[serde(default)]
    pub finish_at_ms: Option<i64>,
}

/// A named rhythm offered when a pomo is made.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub name: String,
    pub focus_min: u32,
    #[serde(alias = "rest_min")]
    pub recharge_min: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub presets: Vec<Preset>,
    /// Length of the fade before the final bell, in seconds.
    pub wind_down_secs: u32,
    /// Ring the bell when the session ends.
    pub bell: bool,
    /// How long before a song's end the switch command is sent, in millis.
    pub lead_ms: u32,
    /// Fade length when a block has to end in the middle of a song.
    pub cut_fade_secs: u32,
    /// Try to open the Spotify app in the background when no device is found.
    pub launch_spotify: bool,
    /// Pause the music when the session ends (after the fade).
    pub pause_at_end: bool,
    pub tutorial_seen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let preset = |name: &str, focus_min, recharge_min| Preset { name: name.into(), focus_min, recharge_min };
        Settings {
            presets: vec![preset("Manager mode", 25, 5), preset("Maker mode", 45, 15), preset("Deep Work", 90, 25)],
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

/// What can be wrong with pomos that are about to run.
pub fn validate(pomos: &[Pomo]) -> Result<(), String> {
    if pomos.is_empty() {
        return Err("Add at least one pomo to your session.".into());
    }
    for p in pomos {
        if p.focus.secs < 60 {
            return Err(format!("\"{}\" needs at least 1 minute of focus.", p.name));
        }
        if p.focus.source.as_ref().is_none_or(Source::is_silence) {
            return Err(format!("Pick focus music for \"{}\".", p.name));
        }
        if p.recharge.secs > 0 && p.recharge.source.is_none() {
            return Err(format!("Pick recharge sounds for \"{}\".", p.name));
        }
    }
    Ok(())
}
