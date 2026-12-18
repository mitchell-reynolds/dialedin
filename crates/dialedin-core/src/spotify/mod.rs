//! The slice of the Spotify Web API that dialedin needs, as a trait.
//!
//! Two implementations exist: `http::HttpSpotify` talks to the real API, and
//! `sim::Sim` is an in-process simulated Spotify used by the tests and by demo
//! mode. The engine only ever sees this trait.

pub mod auth;
pub mod http;
pub mod link;
pub mod sim;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, SpotifyError>;

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum SpotifyError {
    #[error("Not connected to Spotify.")]
    Unauthorized,
    #[error("Spotify Premium is required to control playback.")]
    PremiumRequired,
    #[error("No Spotify device is available. Open Spotify on this Mac or another device.")]
    NoDevice,
    #[error("Spotify is rate limiting requests. Retrying in {0} s.")]
    RateLimited(u64),
    #[error("Spotify could not find that item.")]
    NotFound,
    #[error("Spotify refused the request: {0}")]
    Forbidden(String),
    #[error("Spotify error {status}: {message}")]
    Api { status: u16, message: String },
    #[error("Could not reach Spotify: {0}")]
    Network(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ArtistRef {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AlbumRef {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub uri: String,
    pub id: String,
    pub name: String,
    pub artists: Vec<ArtistRef>,
    #[serde(default)]
    pub album: Option<AlbumRef>,
    pub duration_ms: i64,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub explicit: bool,
    #[serde(default = "yes")]
    pub playable: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// "Computer", "Smartphone", "Speaker", ...
    pub kind: String,
    pub is_active: bool,
    #[serde(default)]
    pub volume_percent: Option<u8>,
    #[serde(default = "yes")]
    pub supports_volume: bool,
    #[serde(default)]
    pub is_restricted: bool,
}

impl Device {
    pub fn is_computer(&self) -> bool {
        self.kind.eq_ignore_ascii_case("computer")
    }

    /// The same device as `other`. Spotify can give a device another id when
    /// it starts to play, so the name and the kind count too.
    pub fn is(&self, other: &Device) -> bool {
        self.id == other.id || (self.name == other.name && self.kind.eq_ignore_ascii_case(&other.kind))
    }
}

/// A name down to its letters and digits: "Ana's MacBook Pro" and
/// "Anas-MacBook-Pro" are one name.
pub fn plain_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The Spotify app of the computer dialedin runs on, if it is among `devices`.
/// Spotify lists the app under the computer's name; `names` are the names the
/// computer goes by, as `plain_name` gives them.
pub fn device_here<'a>(devices: &'a [Device], names: &[String]) -> Option<&'a Device> {
    devices.iter().find(|d| d.is_computer() && names.contains(&plain_name(&d.name)))
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    Context,
    Track,
}

impl RepeatMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            RepeatMode::Off => "off",
            RepeatMode::Context => "context",
            RepeatMode::Track => "track",
        }
    }
}

/// What a device is doing right now.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Playback {
    pub device: Device,
    pub is_playing: bool,
    pub progress_ms: i64,
    #[serde(default)]
    pub item: Option<Track>,
    #[serde(default)]
    pub context_uri: Option<String>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct QueueView {
    #[serde(default)]
    pub current: Option<Track>,
    #[serde(default)]
    pub upcoming: Vec<Track>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UserProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub image_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlaylistSummary {
    pub id: String,
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub owner_name: Option<String>,
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub total: Option<u32>,
    /// True when Spotify lets this app read the track list (the user owns the
    /// playlist or collaborates on it). Other playlists can still be played.
    #[serde(default)]
    pub readable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AlbumSummary {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub artists: Vec<ArtistRef>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub total: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ArtistSummary {
    pub id: String,
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub image_url: Option<String>,
}

/// Spotify answers 400 "Invalid limit" when asked for more. Other lists allow 50.
pub const ARTIST_ALBUMS_MAX: u32 = 10;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u32,
    pub offset: u32,
    /// Offset (or cursor) to request next, if there is more.
    #[serde(default)]
    pub next: Option<String>,
}

impl<T> Page<T> {
    pub fn empty() -> Self {
        Page { items: Vec::new(), total: 0, offset: 0, next: None }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub artists: Vec<ArtistSummary>,
    pub albums: Vec<AlbumSummary>,
    pub playlists: Vec<PlaylistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Offset {
    Position(u32),
    Uri(String),
}

/// Body of "start playback". Either a context or an explicit list of tracks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayRequest {
    pub device_id: Option<String>,
    pub context_uri: Option<String>,
    pub uris: Option<Vec<String>>,
    pub offset: Option<Offset>,
    pub position_ms: Option<i64>,
}

impl PlayRequest {
    pub fn context(uri: impl Into<String>) -> Self {
        PlayRequest { context_uri: Some(uri.into()), ..Default::default() }
    }
    pub fn tracks(uris: Vec<String>) -> Self {
        PlayRequest { uris: Some(uris), ..Default::default() }
    }
    /// Resume whatever was playing.
    pub fn resume() -> Self {
        PlayRequest::default()
    }
}

#[async_trait]
pub trait SpotifyApi: Send + Sync {
    async fn me(&self) -> Result<UserProfile>;

    // Player
    async fn playback(&self) -> Result<Option<Playback>>;
    async fn queue(&self) -> Result<QueueView>;
    async fn devices(&self) -> Result<Vec<Device>>;
    async fn transfer(&self, device_id: &str, play: bool) -> Result<()>;
    async fn play(&self, req: PlayRequest) -> Result<()>;
    async fn pause(&self) -> Result<()>;
    async fn next(&self) -> Result<()>;
    async fn previous(&self) -> Result<()>;
    async fn seek(&self, position_ms: i64) -> Result<()>;
    async fn set_volume(&self, percent: u8) -> Result<()>;
    async fn set_shuffle(&self, on: bool) -> Result<()>;
    async fn set_repeat(&self, mode: RepeatMode) -> Result<()>;
    async fn add_to_queue(&self, uri: &str) -> Result<()>;

    // Library and catalog
    async fn my_playlists(&self, offset: u32, limit: u32) -> Result<Page<PlaylistSummary>>;
    async fn playlist(&self, id: &str) -> Result<PlaylistSummary>;
    async fn playlist_tracks(&self, id: &str, offset: u32, limit: u32) -> Result<Page<Track>>;
    async fn liked_tracks(&self, offset: u32, limit: u32) -> Result<Page<Track>>;
    async fn saved_albums(&self, offset: u32, limit: u32) -> Result<Page<AlbumSummary>>;
    async fn followed_artists(&self, after: Option<String>, limit: u32) -> Result<Page<ArtistSummary>>;
    async fn album(&self, id: &str) -> Result<AlbumSummary>;
    async fn album_tracks(&self, id: &str, offset: u32, limit: u32) -> Result<Page<Track>>;
    async fn artist(&self, id: &str) -> Result<ArtistSummary>;
    /// At most `ARTIST_ALBUMS_MAX` at a time.
    async fn artist_albums(&self, id: &str, offset: u32, limit: u32) -> Result<Page<AlbumSummary>>;
    async fn search(&self, query: &str, offset: u32) -> Result<SearchResults>;
}

/// `spotify:track:abc` -> `abc`.
pub fn id_of(uri: &str) -> &str {
    uri.rsplit(':').next().unwrap_or(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, kind: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            is_active: false,
            volume_percent: None,
            supports_volume: true,
            is_restricted: false,
        }
    }

    #[test]
    fn this_computer_is_found_by_its_name_however_it_is_written() {
        let devices = [
            device("a", "Kitchen", "Speaker"),
            device("b", "Ana\u{2019}s MacBook Pro", "Computer"),
            device("c", "Studio iMac", "computer"),
            // A speaker that happens to share the name is not the computer.
            device("d", "anas-macbook-pro", "CastAudio"),
        ];
        let names = |list: &[&str]| list.iter().map(|n| plain_name(n)).collect::<Vec<_>>();
        let here = |list: &[&str]| device_here(&devices, &names(list)).map(|d| d.id.as_str());
        assert_eq!(plain_name("Ana's MacBook Pro"), "anasmacbookpro");
        assert_eq!(here(&["Ana's MacBook Pro"]), Some("b"));
        assert_eq!(here(&["Anas-MacBook-Pro"]), Some("b"));
        assert_eq!(here(&["studio imac", "Anas-MacBook-Pro"]), Some("b"), "the first one listed");
        assert_eq!(here(&["Kitchen"]), None);
        assert_eq!(here(&[]), None);
        assert!(devices[1].is(&device("other-id", "Ana\u{2019}s MacBook Pro", "COMPUTER")));
        assert!(!devices[1].is(&devices[2]));
    }
}
