//! Spotify, as dialedin sees it: the Spotify app on this Mac.
//!
//! dialedin does not sign in to Spotify and holds no key. It tells the Spotify
//! app what to do the way a person at the keyboard could: through AppleScript
//! (`script`), naming music by its `spotify:` URI (`link`). What the app
//! offers that way is small, and the `Player` trait is all of it: what is
//! playing, play this, pause, next, previous, seek, volume, shuffle, repeat.
//! The app does not tell which songs come next, and it has no library to list.
//!
//! Two implementations exist: `script::ScriptPlayer` drives the real app, and
//! `sim::Sim` is a simulated one for the tests and for demo mode. The engine
//! only ever sees the trait.

pub mod link;
pub mod script;
pub mod sim;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, SpotifyError>;

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum SpotifyError {
    #[error("Spotify is not open on this Mac.")]
    NotRunning,
    #[error(
        "dialedin is not allowed to control Spotify. Turn it on in System Settings, Privacy & Security, Automation."
    )]
    NotAllowed,
    #[error("Spotify is not installed on this Mac.")]
    NotInstalled,
    #[error("Spotify did not answer. If macOS asks whether dialedin may control Spotify, choose Allow.")]
    Timeout,
    #[error("dialedin plays through the Spotify app on a Mac, and this is not a Mac.")]
    Unsupported,
    #[error("Spotify could not do that: {0}")]
    Failed(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    /// `spotify:track:...`; also an episode, a local file or an advertisement.
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    pub duration_ms: i64,
    #[serde(default)]
    pub image_url: Option<String>,
}

/// What the Spotify app is doing right now.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Playback {
    pub is_playing: bool,
    pub progress_ms: i64,
    #[serde(default)]
    pub item: Option<Track>,
    /// The Spotify app's own volume, 0 to 100.
    pub volume_percent: u8,
    pub shuffle: bool,
    pub repeat: bool,
    /// Engine clock time at which this state was read.
    #[serde(default)]
    pub fetched_at_ms: i64,
}

impl Playback {
    /// Progress extrapolated to `now_ms`.
    pub fn progress_at(&self, now_ms: i64) -> i64 {
        let Some(item) = &self.item else { return 0 };
        if self.is_playing {
            (self.progress_ms + (now_ms - self.fetched_at_ms)).clamp(0, item.duration_ms)
        } else {
            self.progress_ms
        }
    }

    /// When the current track ends, if something is playing.
    pub fn track_end_ms(&self) -> Option<i64> {
        let item = self.item.as_ref()?;
        self.is_playing.then(|| self.fetched_at_ms + (item.duration_ms - self.progress_ms).max(0))
    }
}

/// "Play this." A playlist, an album or an artist by its URI; or one song of
/// such a thing, after which the rest of it goes on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayRequest {
    pub uri: String,
    /// When `uri` is a song: what it is a song of.
    pub context: Option<String>,
    /// Start with the song that comes after `uri`. Spotify cannot be asked
    /// what that song is, only told to go on to it.
    pub after: bool,
    /// Set before the music starts, so the first song is a shuffled one too.
    pub shuffle: Option<bool>,
    pub repeat: Option<bool>,
}

impl PlayRequest {
    pub fn of(uri: impl Into<String>) -> Self {
        PlayRequest { uri: uri.into(), ..Default::default() }
    }
}

#[async_trait]
pub trait Player: Send + Sync {
    /// What the Spotify app is doing. `None` while it is not open: asking
    /// never opens it.
    async fn state(&self) -> Result<Option<Playback>>;
    async fn play(&self, req: PlayRequest) -> Result<()>;
    /// Go on with what was playing.
    async fn resume(&self) -> Result<()>;
    async fn pause(&self) -> Result<()>;
    async fn next(&self) -> Result<()>;
    async fn previous(&self) -> Result<()>;
    async fn seek(&self, position_ms: i64) -> Result<()>;
    async fn set_volume(&self, percent: u8) -> Result<()>;
    async fn set_shuffle(&self, on: bool) -> Result<()>;
    async fn set_repeat(&self, on: bool) -> Result<()>;
}
