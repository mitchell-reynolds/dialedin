//! The real Spotify Web API over HTTPS.
//!
//! Written against the API as it stands after the February 2026 changes for
//! Development Mode apps: playlist contents live under `/playlists/{id}/items`
//! (and only for playlists the user owns or collaborates on), search returns at
//! most 10 results per type, and several catalog fields are gone. Every raw
//! field is optional here so a missing field never breaks playback.

use super::auth::TokenSource;
use super::*;
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const API: &str = "https://api.spotify.com/v1";

pub struct HttpSpotify {
    http: reqwest::Client,
    tokens: Arc<TokenSource>,
    base: String,
    me_id: Mutex<Option<String>>,
}

impl HttpSpotify {
    pub fn new(http: reqwest::Client, tokens: Arc<TokenSource>) -> Self {
        HttpSpotify { http, tokens, base: API.to_string(), me_id: Mutex::new(None) }
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<(StatusCode, String)> {
        let mut refreshed = false;
        loop {
            let token = self.tokens.access_token().await?;
            let mut rb = self.http.request(method.clone(), format!("{}{}", self.base, path)).bearer_auth(token);
            if !query.is_empty() {
                rb = rb.query(query);
            }
            rb = match &body {
                Some(b) => rb.json(b),
                // Spotify answers 411 to PUT/POST without a Content-Length.
                None if method != Method::GET => rb.header(reqwest::header::CONTENT_LENGTH, "0").body(""),
                None => rb,
            };
            let resp = rb.send().await.map_err(|e| SpotifyError::Network(e.to_string()))?;
            let status = resp.status();
            let retry_after =
                resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
            let text = resp.text().await.unwrap_or_default();
            if status == StatusCode::UNAUTHORIZED && !refreshed {
                refreshed = true;
                self.tokens.force_refresh().await?;
                continue;
            }
            if status.is_success() {
                return Ok((status, text));
            }
            return Err(map_error(status.as_u16(), &text, retry_after));
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<Option<T>> {
        let (status, text) = self.request(Method::GET, path, query, None).await?;
        if status == StatusCode::NO_CONTENT || text.trim().is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| SpotifyError::Api { status: 200, message: format!("unexpected response from {path}: {e}") })
    }

    async fn need<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        self.get(path, query).await?.ok_or(SpotifyError::NotFound)
    }

    async fn command(&self, method: Method, path: &str, query: &[(&str, String)], body: Option<Value>) -> Result<()> {
        self.request(method, path, query, body).await.map(|_| ())
    }

    async fn my_id(&self) -> Option<String> {
        if let Some(id) = self.me_id.lock().unwrap().clone() {
            return Some(id);
        }
        self.me().await.ok().map(|u| u.id)
    }
}

pub fn map_error(status: u16, body: &str, retry_after: Option<u64>) -> SpotifyError {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let err = v.get("error");
    let message =
        err.and_then(|e| e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str())).unwrap_or("").to_string();
    let reason = err.and_then(|e| e.get("reason")).and_then(|r| r.as_str()).unwrap_or("");
    let lower = message.to_lowercase();
    match status {
        401 => SpotifyError::Unauthorized,
        403 if reason == "PREMIUM_REQUIRED" || lower.contains("premium") => SpotifyError::PremiumRequired,
        403 => SpotifyError::Forbidden(if message.is_empty() { "forbidden".into() } else { message }),
        404 if reason == "NO_ACTIVE_DEVICE"
            || lower.contains("no active device")
            || lower.contains("device not found") =>
        {
            SpotifyError::NoDevice
        }
        404 => SpotifyError::NotFound,
        429 => SpotifyError::RateLimited(retry_after.unwrap_or(5)),
        _ => SpotifyError::Api { status, message: if message.is_empty() { format!("HTTP {status}") } else { message } },
    }
}

/// "Restriction violated" is what Spotify says when a command is a no-op
/// (pausing while paused, resuming while playing). That is fine.
fn tolerate_noop(r: Result<()>) -> Result<()> {
    match r {
        Err(SpotifyError::Forbidden(m)) if m.to_lowercase().contains("restriction") => Ok(()),
        other => other,
    }
}

// ---- Raw wire types ----

#[derive(Deserialize, Default)]
struct RImage {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    width: Option<u32>,
}

#[derive(Deserialize, Default)]
struct RArtist {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    images: Option<Vec<RImage>>,
}

#[derive(Deserialize, Default)]
struct RAlbum {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    images: Option<Vec<RImage>>,
    #[serde(default)]
    artists: Option<Vec<RArtist>>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    total_tracks: Option<u32>,
}

#[derive(Deserialize, Default)]
struct RShow {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize, Default)]
struct RTrack {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    duration_ms: Option<i64>,
    #[serde(default)]
    explicit: Option<bool>,
    #[serde(default)]
    is_playable: Option<bool>,
    #[serde(default)]
    artists: Option<Vec<RArtist>>,
    #[serde(default)]
    album: Option<RAlbum>,
    /// Episodes carry their art and show at the top level.
    #[serde(default)]
    images: Option<Vec<RImage>>,
    #[serde(default)]
    show: Option<RShow>,
}

#[derive(Deserialize, Default)]
struct RDevice {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    is_active: bool,
    #[serde(default)]
    is_restricted: bool,
    #[serde(default)]
    volume_percent: Option<u8>,
    #[serde(default)]
    supports_volume: Option<bool>,
}

#[derive(Deserialize, Default)]
struct RContext {
    #[serde(default)]
    uri: Option<String>,
}

#[derive(Deserialize, Default)]
struct RPlayback {
    #[serde(default)]
    device: Option<RDevice>,
    #[serde(default)]
    repeat_state: Option<String>,
    #[serde(default)]
    shuffle_state: Option<bool>,
    #[serde(default)]
    context: Option<RContext>,
    #[serde(default)]
    progress_ms: Option<i64>,
    #[serde(default)]
    is_playing: bool,
    #[serde(default)]
    item: Option<RTrack>,
}

#[derive(Deserialize, Default)]
struct RDevices {
    #[serde(default)]
    devices: Vec<RDevice>,
}

#[derive(Deserialize, Default)]
struct RQueue {
    #[serde(default)]
    currently_playing: Option<RTrack>,
    #[serde(default)]
    queue: Vec<Option<RTrack>>,
}

#[derive(Deserialize, Default)]
struct RPage<T> {
    #[serde(default = "Vec::new")]
    items: Vec<Option<T>>,
    #[serde(default)]
    total: Option<u32>,
    #[serde(default)]
    offset: Option<u32>,
    #[serde(default)]
    next: Option<String>,
    #[serde(default)]
    cursors: Option<RCursors>,
}

#[derive(Deserialize, Default)]
struct RCursors {
    #[serde(default)]
    after: Option<String>,
}

#[derive(Deserialize, Default)]
struct RCount {
    #[serde(default)]
    total: Option<u32>,
}

#[derive(Deserialize, Default)]
struct ROwner {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Deserialize, Default)]
struct RPlaylist {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    images: Option<Vec<RImage>>,
    #[serde(default)]
    owner: Option<ROwner>,
    #[serde(default)]
    collaborative: Option<bool>,
    /// Current name of the track count.
    #[serde(default)]
    items: Option<RCount>,
    /// Name before February 2026; still sent to older apps.
    #[serde(default)]
    tracks: Option<RCount>,
}

/// An entry of a playlist (`item`, formerly `track`) or of Liked Songs (`track`).
#[derive(Deserialize, Default)]
struct REntry {
    #[serde(default)]
    item: Option<RTrack>,
    #[serde(default)]
    track: Option<RTrack>,
    #[serde(default)]
    is_local: bool,
}

#[derive(Deserialize, Default)]
struct RSavedAlbum {
    #[serde(default)]
    album: Option<RAlbum>,
}

#[derive(Deserialize, Default)]
struct RFollowing {
    #[serde(default)]
    artists: Option<RPage<RArtist>>,
}

#[derive(Deserialize, Default)]
struct RSearch {
    #[serde(default)]
    tracks: Option<RPage<RTrack>>,
    #[serde(default)]
    artists: Option<RPage<RArtist>>,
    #[serde(default)]
    albums: Option<RPage<RAlbum>>,
    #[serde(default)]
    playlists: Option<RPage<RPlaylist>>,
}

#[derive(Deserialize, Default)]
struct RUser {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    images: Option<Vec<RImage>>,
}

// ---- Raw to clean ----

/// Pick the image closest to 300 px wide (Spotify sends widest first).
fn pick_image(images: &Option<Vec<RImage>>) -> Option<String> {
    let imgs = images.as_ref()?;
    imgs.iter()
        .filter(|i| i.url.is_some())
        .min_by_key(|i| (i.width.unwrap_or(300) as i64 - 300).abs())
        .and_then(|i| i.url.clone())
}

fn artists(list: &Option<Vec<RArtist>>) -> Vec<ArtistRef> {
    list.iter()
        .flatten()
        .filter_map(|a| Some(ArtistRef { id: a.id.clone().unwrap_or_default(), name: a.name.clone()? }))
        .collect()
}

fn track(t: RTrack) -> Option<Track> {
    let uri = t.uri?;
    let mut who = artists(&t.artists);
    if who.is_empty()
        && let Some(show) = &t.show
    {
        who.push(ArtistRef { id: show.id.clone().unwrap_or_default(), name: show.name.clone().unwrap_or_default() });
    }
    let image_url = t.album.as_ref().and_then(|a| pick_image(&a.images)).or_else(|| pick_image(&t.images));
    Some(Track {
        id: t.id.unwrap_or_else(|| id_of(&uri).to_string()),
        name: t.name.unwrap_or_default(),
        artists: who,
        album: t
            .album
            .as_ref()
            .and_then(|a| Some(AlbumRef { id: a.id.clone()?, name: a.name.clone().unwrap_or_default() })),
        duration_ms: t.duration_ms.unwrap_or(0),
        image_url,
        explicit: t.explicit.unwrap_or(false),
        playable: t.is_playable.unwrap_or(true),
        uri,
    })
}

fn device(d: RDevice) -> Option<Device> {
    Some(Device {
        id: d.id?,
        name: d.name.unwrap_or_else(|| "Unknown device".into()),
        kind: d.kind.unwrap_or_else(|| "Unknown".into()),
        is_active: d.is_active,
        volume_percent: d.volume_percent,
        supports_volume: d.supports_volume.unwrap_or(d.volume_percent.is_some()),
        is_restricted: d.is_restricted,
    })
}

fn playback(p: RPlayback) -> Option<Playback> {
    let device = device(p.device?)?;
    Some(Playback {
        device,
        is_playing: p.is_playing,
        progress_ms: p.progress_ms.unwrap_or(0),
        item: p.item.and_then(track),
        context_uri: p.context.and_then(|c| c.uri),
        shuffle: p.shuffle_state.unwrap_or(false),
        repeat: match p.repeat_state.as_deref() {
            Some("track") => RepeatMode::Track,
            Some("context") => RepeatMode::Context,
            _ => RepeatMode::Off,
        },
        fetched_at_ms: 0,
    })
}

fn playlist(p: RPlaylist, me: Option<&str>) -> Option<PlaylistSummary> {
    let id = p.id?;
    let owner_id = p.owner.as_ref().and_then(|o| o.id.clone());
    let mine = me.is_some() && owner_id.as_deref() == me;
    Some(PlaylistSummary {
        uri: p.uri.unwrap_or_else(|| format!("spotify:playlist:{id}")),
        name: p.name.unwrap_or_default(),
        description: p.description.filter(|d| !d.is_empty()),
        owner_name: p.owner.as_ref().and_then(|o| o.display_name.clone().or_else(|| o.id.clone())),
        owner_id,
        image_url: pick_image(&p.images),
        total: p.items.and_then(|c| c.total).or(p.tracks.and_then(|c| c.total)),
        readable: mine || p.collaborative.unwrap_or(false),
        id,
    })
}

fn album(a: RAlbum) -> Option<AlbumSummary> {
    let id = a.id?;
    Some(AlbumSummary {
        uri: a.uri.unwrap_or_else(|| format!("spotify:album:{id}")),
        name: a.name.unwrap_or_default(),
        artists: artists(&a.artists),
        image_url: pick_image(&a.images),
        year: a.release_date.map(|d| d.chars().take(4).collect()),
        total: a.total_tracks,
        id,
    })
}

fn artist(a: RArtist) -> Option<ArtistSummary> {
    let id = a.id?;
    Some(ArtistSummary {
        uri: a.uri.unwrap_or_else(|| format!("spotify:artist:{id}")),
        name: a.name.unwrap_or_default(),
        image_url: pick_image(&a.images),
        id,
    })
}

fn paged<R, T>(p: RPage<R>, offset: u32, f: impl Fn(R) -> Option<T>) -> Page<T> {
    let raw_len = p.items.len() as u32;
    let items: Vec<T> = p.items.into_iter().flatten().filter_map(f).collect();
    let off = p.offset.unwrap_or(offset);
    let next = if p.next.is_some() {
        Some(p.cursors.and_then(|c| c.after).unwrap_or_else(|| (off + raw_len).to_string()))
    } else {
        None
    };
    Page { total: p.total.unwrap_or(items.len() as u32), offset: off, next, items }
}

pub fn parse_playback(json: &str) -> Option<Playback> {
    serde_json::from_str::<RPlayback>(json).ok().and_then(playback)
}

pub fn parse_queue(json: &str) -> QueueView {
    let q: RQueue = serde_json::from_str(json).unwrap_or_default();
    QueueView {
        current: q.currently_playing.and_then(track),
        upcoming: q.queue.into_iter().flatten().filter_map(track).collect(),
    }
}

pub fn parse_playlists(json: &str, me: Option<&str>) -> Page<PlaylistSummary> {
    let p: RPage<RPlaylist> = serde_json::from_str(json).unwrap_or_default();
    paged(p, 0, |x| playlist(x, me))
}

pub fn parse_playlist_tracks(json: &str) -> Page<Track> {
    let p: RPage<REntry> = serde_json::from_str(json).unwrap_or_default();
    paged(p, 0, entry_track)
}

fn entry_track(e: REntry) -> Option<Track> {
    if e.is_local {
        return None;
    }
    e.item.or(e.track).and_then(track)
}

pub fn parse_search(json: &str, me: Option<&str>) -> SearchResults {
    let s: RSearch = serde_json::from_str(json).unwrap_or_default();
    SearchResults {
        tracks: s.tracks.map(|p| paged(p, 0, track).items).unwrap_or_default(),
        artists: s.artists.map(|p| paged(p, 0, artist).items).unwrap_or_default(),
        albums: s.albums.map(|p| paged(p, 0, album).items).unwrap_or_default(),
        playlists: s.playlists.map(|p| paged(p, 0, |x| playlist(x, me)).items).unwrap_or_default(),
    }
}

fn q(pairs: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    pairs.to_vec()
}

#[async_trait]
impl SpotifyApi for HttpSpotify {
    async fn me(&self) -> Result<UserProfile> {
        let u: RUser = self.need("/me", &[]).await?;
        let id = u.id.ok_or(SpotifyError::NotFound)?;
        *self.me_id.lock().unwrap() = Some(id.clone());
        Ok(UserProfile { name: u.display_name.unwrap_or_else(|| id.clone()), image_url: pick_image(&u.images), id })
    }

    async fn playback(&self) -> Result<Option<Playback>> {
        let p: Option<RPlayback> = self.get("/me/player", &q(&[("additional_types", "track,episode".into())])).await?;
        Ok(p.and_then(playback))
    }

    async fn queue(&self) -> Result<QueueView> {
        let r: Option<RQueue> = self.get("/me/player/queue", &[]).await?;
        let r = r.unwrap_or_default();
        Ok(QueueView {
            current: r.currently_playing.and_then(track),
            upcoming: r.queue.into_iter().flatten().filter_map(track).collect(),
        })
    }

    async fn devices(&self) -> Result<Vec<Device>> {
        let d: Option<RDevices> = self.get("/me/player/devices", &[]).await?;
        Ok(d.unwrap_or_default().devices.into_iter().filter_map(device).collect())
    }

    async fn transfer(&self, device_id: &str, play: bool) -> Result<()> {
        self.command(Method::PUT, "/me/player", &[], Some(json!({ "device_ids": [device_id], "play": play }))).await
    }

    async fn play(&self, req: PlayRequest) -> Result<()> {
        let mut body = serde_json::Map::new();
        if let Some(c) = &req.context_uri {
            body.insert("context_uri".into(), json!(c));
        }
        if let Some(u) = &req.uris {
            body.insert("uris".into(), json!(u));
        }
        match &req.offset {
            Some(Offset::Position(p)) => {
                body.insert("offset".into(), json!({ "position": p }));
            }
            Some(Offset::Uri(u)) => {
                body.insert("offset".into(), json!({ "uri": u }));
            }
            None => {}
        }
        if let Some(p) = req.position_ms {
            body.insert("position_ms".into(), json!(p));
        }
        let query: Vec<(&str, String)> = req.device_id.iter().map(|d| ("device_id", d.clone())).collect();
        let body = (!body.is_empty()).then_some(Value::Object(body));
        tolerate_noop(self.command(Method::PUT, "/me/player/play", &query, body).await)
    }

    async fn pause(&self) -> Result<()> {
        tolerate_noop(self.command(Method::PUT, "/me/player/pause", &[], None).await)
    }

    async fn next(&self) -> Result<()> {
        self.command(Method::POST, "/me/player/next", &[], None).await
    }

    async fn previous(&self) -> Result<()> {
        self.command(Method::POST, "/me/player/previous", &[], None).await
    }

    async fn seek(&self, position_ms: i64) -> Result<()> {
        self.command(Method::PUT, "/me/player/seek", &q(&[("position_ms", position_ms.max(0).to_string())]), None).await
    }

    async fn set_volume(&self, percent: u8) -> Result<()> {
        self.command(Method::PUT, "/me/player/volume", &q(&[("volume_percent", percent.min(100).to_string())]), None)
            .await
    }

    async fn set_shuffle(&self, on: bool) -> Result<()> {
        self.command(Method::PUT, "/me/player/shuffle", &q(&[("state", on.to_string())]), None).await
    }

    async fn set_repeat(&self, mode: RepeatMode) -> Result<()> {
        self.command(Method::PUT, "/me/player/repeat", &q(&[("state", mode.as_str().to_string())]), None).await
    }

    async fn add_to_queue(&self, uri: &str) -> Result<()> {
        self.command(Method::POST, "/me/player/queue", &q(&[("uri", uri.to_string())]), None).await
    }

    async fn my_playlists(&self, offset: u32, limit: u32) -> Result<Page<PlaylistSummary>> {
        let me = self.my_id().await;
        let p: RPage<RPlaylist> = self
            .need("/me/playlists", &q(&[("limit", limit.clamp(1, 50).to_string()), ("offset", offset.to_string())]))
            .await?;
        Ok(paged(p, offset, |x| playlist(x, me.as_deref())))
    }

    async fn playlist(&self, id: &str) -> Result<PlaylistSummary> {
        let me = self.my_id().await;
        let fields = "id,uri,name,description,images,collaborative,owner(id,display_name),items(total),tracks(total)";
        let p: RPlaylist = self.need(&format!("/playlists/{id}"), &q(&[("fields", fields.into())])).await?;
        playlist(p, me.as_deref()).ok_or(SpotifyError::NotFound)
    }

    async fn playlist_tracks(&self, id: &str, offset: u32, limit: u32) -> Result<Page<Track>> {
        let p: RPage<REntry> = self
            .need(
                &format!("/playlists/{id}/items"),
                &q(&[
                    ("limit", limit.clamp(1, 100).to_string()),
                    ("offset", offset.to_string()),
                    ("additional_types", "track".into()),
                ]),
            )
            .await?;
        Ok(paged(p, offset, entry_track))
    }

    async fn liked_tracks(&self, offset: u32, limit: u32) -> Result<Page<Track>> {
        let p: RPage<REntry> = self
            .need("/me/tracks", &q(&[("limit", limit.clamp(1, 50).to_string()), ("offset", offset.to_string())]))
            .await?;
        Ok(paged(p, offset, entry_track))
    }

    async fn saved_albums(&self, offset: u32, limit: u32) -> Result<Page<AlbumSummary>> {
        let p: RPage<RSavedAlbum> = self
            .need("/me/albums", &q(&[("limit", limit.clamp(1, 50).to_string()), ("offset", offset.to_string())]))
            .await?;
        Ok(paged(p, offset, |s| s.album.and_then(album)))
    }

    async fn followed_artists(&self, after: Option<String>, limit: u32) -> Result<Page<ArtistSummary>> {
        let mut query = q(&[("type", "artist".into()), ("limit", limit.clamp(1, 50).to_string())]);
        if let Some(a) = after {
            query.push(("after", a));
        }
        let f: RFollowing = self.need("/me/following", &query).await?;
        Ok(f.artists.map(|p| paged(p, 0, artist)).unwrap_or_else(Page::empty))
    }

    async fn album(&self, id: &str) -> Result<AlbumSummary> {
        let a: RAlbum = self.need(&format!("/albums/{id}"), &[]).await?;
        album(a).ok_or(SpotifyError::NotFound)
    }

    async fn album_tracks(&self, id: &str, offset: u32, limit: u32) -> Result<Page<Track>> {
        let p: RPage<RTrack> = self
            .need(
                &format!("/albums/{id}/tracks"),
                &q(&[("limit", limit.clamp(1, 50).to_string()), ("offset", offset.to_string())]),
            )
            .await?;
        Ok(paged(p, offset, track))
    }

    async fn artist(&self, id: &str) -> Result<ArtistSummary> {
        let a: RArtist = self.need(&format!("/artists/{id}"), &[]).await?;
        artist(a).ok_or(SpotifyError::NotFound)
    }

    async fn artist_albums(&self, id: &str, offset: u32, limit: u32) -> Result<Page<AlbumSummary>> {
        let p: RPage<RAlbum> = self
            .need(
                &format!("/artists/{id}/albums"),
                &q(&[
                    ("include_groups", "album,single".into()),
                    ("limit", limit.clamp(1, ARTIST_ALBUMS_MAX).to_string()),
                    ("offset", offset.to_string()),
                ]),
            )
            .await?;
        Ok(paged(p, offset, album))
    }

    async fn search(&self, query: &str, offset: u32) -> Result<SearchResults> {
        let me = self.my_id().await;
        let (_, text) = self
            .request(
                Method::GET,
                "/search",
                &q(&[
                    ("q", query.to_string()),
                    ("type", "track,artist,album,playlist".into()),
                    // 10 is the maximum since February 2026.
                    ("limit", "10".into()),
                    ("offset", offset.to_string()),
                ]),
                None,
            )
            .await?;
        Ok(parse_search(&text, me.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_maps_device_track_and_modes() {
        let json = r#"{
          "device": {"id":"d1","is_active":true,"is_private_session":false,"is_restricted":false,
                     "name":"MacBook Air","type":"Computer","volume_percent":64,"supports_volume":true},
          "repeat_state":"context","shuffle_state":true,
          "context":{"type":"playlist","href":"x","uri":"spotify:playlist:abc"},
          "timestamp":1765750000000,"progress_ms":61234,"is_playing":true,
          "item":{"album":{"id":"al1","name":"Record","images":[{"url":"big","height":640,"width":640},
                   {"url":"mid","height":300,"width":300},{"url":"small","height":64,"width":64}]},
                  "artists":[{"id":"ar1","name":"Band"},{"id":"ar2","name":"Guest"}],
                  "duration_ms":215000,"explicit":false,"id":"tr1","is_playable":true,"name":"Song",
                  "type":"track","uri":"spotify:track:tr1","is_local":false},
          "currently_playing_type":"track",
          "actions":{"pausing":true}
        }"#;
        let p = parse_playback(json).unwrap();
        assert_eq!(p.device.name, "MacBook Air");
        assert_eq!(p.device.volume_percent, Some(64));
        assert!(p.is_playing && p.shuffle);
        assert_eq!(p.repeat, RepeatMode::Context);
        assert_eq!(p.context_uri.as_deref(), Some("spotify:playlist:abc"));
        let t = p.item.unwrap();
        assert_eq!((t.id.as_str(), t.duration_ms), ("tr1", 215000));
        assert_eq!(t.artists.len(), 2);
        assert_eq!(t.image_url.as_deref(), Some("mid"));
        assert_eq!(t.album.unwrap().name, "Record");
    }

    #[test]
    fn playback_survives_missing_fields_and_ads() {
        let p = parse_playback(
            r#"{"device":{"id":"d1","name":"Phone","type":"Smartphone","is_active":true},
            "is_playing":true,"item":null,"currently_playing_type":"ad"}"#,
        )
        .unwrap();
        assert!(p.item.is_none());
        assert!(!p.device.supports_volume);
        assert!(parse_playback("{}").is_none());
    }

    #[test]
    fn playlist_items_use_item_with_track_as_fallback() {
        let json = r#"{"href":"x","limit":100,"next":"more","offset":0,"previous":null,"total":3,"items":[
          {"added_at":"2026-01-01T00:00:00Z","is_local":false,
           "item":{"id":"a","uri":"spotify:track:a","name":"New Field","duration_ms":1000,"artists":[{"id":"x","name":"X"}]}},
          {"is_local":false,"track":{"id":"b","uri":"spotify:track:b","name":"Old Field","duration_ms":2000}},
          {"is_local":true,"item":{"id":null,"uri":"spotify:local:zzz","name":"Local file","duration_ms":3000}},
          {"is_local":false,"item":null}
        ]}"#;
        let page = parse_playlist_tracks(json);
        assert_eq!(page.items.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), vec!["New Field", "Old Field"]);
        assert_eq!(page.total, 3);
        assert_eq!(page.next.as_deref(), Some("4"));
    }

    #[test]
    fn playlists_know_whether_their_tracks_are_readable() {
        let json = r#"{"items":[
          {"id":"p1","uri":"spotify:playlist:p1","name":"Mine","images":null,"collaborative":false,
           "owner":{"id":"me","display_name":"Me"},"items":{"href":"x","total":12}},
          {"id":"p2","name":"Followed","images":[{"url":"u","width":300}],"collaborative":false,
           "owner":{"id":"someone","display_name":"Someone"},"tracks":{"href":"x","total":80}},
          {"id":"p3","name":"Shared","collaborative":true,"owner":{"id":"friend"},"items":{"total":5}},
          null
        ],"total":3,"offset":0,"next":null}"#;
        let page = parse_playlists(json, Some("me"));
        assert_eq!(page.items.len(), 3);
        assert_eq!(
            page.items.iter().map(|p| (p.readable, p.total)).collect::<Vec<_>>(),
            vec![(true, Some(12)), (false, Some(80)), (true, Some(5))]
        );
        assert_eq!(page.items[1].uri, "spotify:playlist:p2");
        assert_eq!(page.items[2].owner_name.as_deref(), Some("friend"));
        assert!(page.next.is_none());
    }

    #[test]
    fn queue_and_search_tolerate_nulls() {
        let q = parse_queue(
            r#"{"currently_playing":{"id":"a","uri":"spotify:track:a","name":"A","duration_ms":5},
                "queue":[{"id":"b","uri":"spotify:track:b","name":"B","duration_ms":6},null,
                         {"uri":"spotify:episode:e","name":"Ep","duration_ms":7,"show":{"id":"s","name":"Show"}}]}"#,
        );
        assert_eq!(q.current.unwrap().id, "a");
        assert_eq!(q.upcoming.len(), 2);
        assert_eq!(q.upcoming[1].artists[0].name, "Show");
        assert_eq!(q.upcoming[1].id, "e");

        let s = parse_search(
            r#"{"tracks":{"items":[{"id":"t","uri":"spotify:track:t","name":"T","duration_ms":1}]},
                "artists":{"items":[{"id":"ar","name":"Artist","images":[]}]},
                "albums":{"items":[{"id":"al","name":"Album","release_date":"2019-05-03","total_tracks":9,
                           "artists":[{"id":"ar","name":"Artist"}]}]},
                "playlists":{"items":[null,{"id":"pl","name":"List","owner":{"id":"o","display_name":"O"}}]}}"#,
            None,
        );
        assert_eq!((s.tracks.len(), s.artists.len(), s.albums.len(), s.playlists.len()), (1, 1, 1, 1));
        assert_eq!(s.albums[0].year.as_deref(), Some("2019"));
        assert_eq!(s.artists[0].uri, "spotify:artist:ar");
        assert!(!s.playlists[0].readable);
    }

    #[test]
    fn errors_map_to_actionable_kinds() {
        let e = |s, b| map_error(s, b, None);
        assert_eq!(
            e(
                404,
                r#"{"error":{"status":404,"message":"Player command failed: No active device found","reason":"NO_ACTIVE_DEVICE"}}"#
            ),
            SpotifyError::NoDevice
        );
        assert_eq!(
            e(
                403,
                r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#
            ),
            SpotifyError::PremiumRequired
        );
        assert_eq!(
            e(401, r#"{"error":{"status":401,"message":"The access token expired"}}"#),
            SpotifyError::Unauthorized
        );
        assert_eq!(map_error(429, "", Some(17)), SpotifyError::RateLimited(17));
        assert_eq!(e(404, r#"{"error":{"status":404,"message":"Not found."}}"#), SpotifyError::NotFound);
        assert!(
            matches!(e(403, r#"{"error":{"status":403,"message":"Player command failed: Restriction violated","reason":"UNKNOWN"}}"#), SpotifyError::Forbidden(m) if m.contains("Restriction"))
        );
        assert!(
            tolerate_noop(Err(SpotifyError::Forbidden("Player command failed: Restriction violated".into()))).is_ok()
        );
        assert!(matches!(e(502, "<html>bad gateway</html>"), SpotifyError::Api { status: 502, .. }));
    }
}
