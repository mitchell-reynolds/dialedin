//! Domain model: the things a person builds and saves.
//!
//! Vocabulary:
//! - A **Pomo** is a Focus Block plus a Recharge Block, each with its own sound.
//! - A **Schedule** is a saved list of pomos. It refers to them by id, so
//!   editing a pomo changes every schedule that uses it.
//! - A **Session** is the pomos that run now: a schedule that was started, or
//!   pomos put together on the Session page (see `engine`).

use serde::{Deserialize, Deserializer, Serialize};

/// How dialedin names the person's Liked Songs, which have no link to copy.
pub const LIKED_URI: &str = "dialedin:liked";
/// What the Spotify app is told to play for them.
const LIKED_PLAYS: &str = "spotify:collection:tracks";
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
    /// The line shown under the name: what kind of thing it is.
    #[serde(default)]
    pub subtitle: Option<String>,
}

impl Source {
    pub fn liked() -> Self {
        Source {
            uri: LIKED_URI.to_string(),
            kind: SourceKind::Liked,
            name: "Liked Songs".to_string(),
            image_url: None,
            subtitle: None,
        }
    }

    pub fn silence() -> Self {
        Source {
            uri: SILENCE_URI.to_string(),
            kind: SourceKind::Silence,
            name: "Silence".to_string(),
            image_url: None,
            subtitle: None,
        }
    }

    pub fn is_silence(&self) -> bool {
        self.kind == SourceKind::Silence
    }

    /// The URI the Spotify app plays for this. Silence has none.
    pub fn plays(&self) -> Option<&str> {
        match self.kind {
            SourceKind::Silence => None,
            SourceKind::Liked => Some(LIKED_PLAYS),
            _ => Some(&self.uri),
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
    /// Open the Spotify app in the background when music should play and it is closed.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist() -> Source {
        Source {
            uri: "spotify:playlist:abc".into(),
            kind: SourceKind::Playlist,
            name: "Abc".into(),
            image_url: None,
            subtitle: None,
        }
    }

    fn pomo(focus: Option<Source>, recharge: Option<Source>) -> Pomo {
        Pomo {
            id: "p".into(),
            name: "P".into(),
            description: String::new(),
            focus: Side { secs: 1500, source: focus, order: PlayOrder::Shuffle },
            recharge: Side { secs: 300, source: recharge, order: PlayOrder::Shuffle },
        }
    }

    #[test]
    fn a_recharge_block_can_be_silent_and_a_focus_block_cannot() {
        assert!(validate(&[pomo(Some(playlist()), Some(playlist()))]).is_ok());
        assert!(validate(&[pomo(Some(playlist()), Some(Source::silence()))]).is_ok());
        assert_eq!(validate(&[pomo(Some(playlist()), None)]).unwrap_err(), "Pick recharge sounds for \"P\".");
        assert_eq!(
            validate(&[pomo(Some(Source::silence()), Some(playlist()))]).unwrap_err(),
            "Pick focus music for \"P\"."
        );
        assert_eq!(validate(&[pomo(None, None)]).unwrap_err(), "Pick focus music for \"P\".");
    }

    #[test]
    fn every_source_but_silence_has_something_for_spotify_to_play() {
        assert_eq!(playlist().plays(), Some("spotify:playlist:abc"));
        assert_eq!(Source::liked().plays(), Some("spotify:collection:tracks"));
        assert_eq!(Source::silence().plays(), None);
        // Files saved before 1.0 said how many songs a playlist had.
        let old = r#"{"uri":"spotify:album:x","kind":"album","name":"X","total":12}"#;
        assert_eq!(serde_json::from_str::<Source>(old).unwrap().uri, "spotify:album:x");
        assert_eq!(
            serde_json::from_str::<Source>(r#"{"uri":"dialedin:silence","kind":"silence","name":"Silence"}"#).unwrap(),
            Source::silence()
        );
    }
}
