//! A simulated Spotify that lives in memory.
//!
//! It models the parts of Spotify the engine depends on: a play context with
//! shuffle and repeat, an append-only user queue that plays before the context
//! continues, devices, volume, and playback that advances with the clock.
//! Tests drive it with a paused tokio clock; demo mode runs it at high speed so
//! the whole app can be explored without an account.

use super::link::{Link, Meta};
use super::*;
use crate::clock::Clock;
use crate::util::Rng;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

#[derive(Clone, Debug)]
struct SimList {
    summary: PlaylistSummary,
    tracks: Vec<Track>,
}

#[derive(Clone, Debug)]
struct SimAlbum {
    summary: AlbumSummary,
    tracks: Vec<Track>,
    /// Whether it is in the person's library.
    saved: bool,
}

struct State {
    user: UserProfile,
    playlists: Vec<SimList>,
    /// Playlists Spotify made itself. They play by their link and show up
    /// nowhere else: not in the library, not in search, not by their id.
    spotifys_own: Vec<SimList>,
    albums: Vec<SimAlbum>,
    artists: Vec<ArtistSummary>,
    liked: Vec<Track>,
    by_uri: HashMap<String, Track>,
    devices: Vec<Device>,
    premium: bool,

    ctx_uri: Option<String>,
    ctx_tracks: Vec<Track>,
    order: Vec<Track>,
    ctx_pos: usize,
    queue: VecDeque<Track>,
    current: Option<Track>,
    pos_ms: i64,
    at_ms: i64,
    playing: bool,
    shuffle: bool,
    repeat: RepeatMode,
    rng: Rng,
    log: Vec<String>,
    fail_next: u32,
    shuffle_locked: bool,
    lists_broken: bool,
    /// When the Spotify app on the Mac shows up among the devices.
    app_opens_at_ms: Option<i64>,
    /// How many requests to move the music are accepted and then not done.
    moves_lost: u32,
    /// A device that plays nothing it is asked to, and what it answers.
    jammed: Option<(String, SpotifyError)>,
}

/// The Spotify app on the computer the demo runs on.
fn mac(active: bool) -> Device {
    Device {
        id: "sim-mac".into(),
        name: Sim::COMPUTER.into(),
        kind: "Computer".into(),
        is_active: active,
        volume_percent: Some(70),
        supports_volume: true,
        is_restricted: false,
    }
}

pub struct Sim {
    clock: Clock,
    st: Mutex<State>,
}

impl Sim {
    /// What the computer of the simulated account is called.
    pub const COMPUTER: &str = "This Mac";
    /// The id of a playlist that Spotify made itself.
    pub const SPOTIFYS_OWN: &str = "simown0";

    /// A simulated account with a small fictional library and two devices.
    pub fn new(clock: Clock, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let lib = build_library(&mut rng);
        let at = clock.now_ms();
        Sim {
            clock,
            st: Mutex::new(State {
                user: UserProfile { id: "demo".into(), name: "Demo Listener".into(), image_url: None },
                playlists: lib.playlists,
                spotifys_own: lib.spotifys_own,
                albums: lib.albums,
                artists: lib.artists,
                liked: lib.liked,
                by_uri: lib.by_uri,
                devices: vec![
                    mac(true),
                    Device {
                        id: "sim-speaker".into(),
                        name: "Studio Monitor".into(),
                        kind: "Speaker".into(),
                        is_active: false,
                        volume_percent: Some(45),
                        supports_volume: true,
                        is_restricted: false,
                    },
                ],
                premium: true,
                ctx_uri: None,
                ctx_tracks: Vec::new(),
                order: Vec::new(),
                ctx_pos: 0,
                queue: VecDeque::new(),
                current: None,
                pos_ms: 0,
                at_ms: at,
                playing: false,
                shuffle: false,
                repeat: RepeatMode::Off,
                rng,
                log: Vec::new(),
                fail_next: 0,
                shuffle_locked: false,
                lists_broken: false,
                app_opens_at_ms: None,
                moves_lost: 0,
                jammed: None,
            }),
        }
    }

    /// What a link is called, as Spotify's oEmbed address tells it.
    pub fn describe(&self, link: &Link) -> Option<Meta> {
        let st = self.st.lock().unwrap();
        let uri = link.uri();
        let playlists = st.playlists.iter().chain(&st.spotifys_own).map(|p| (&p.summary.uri, &p.summary.name));
        let albums = st.albums.iter().map(|a| (&a.summary.uri, &a.summary.name));
        let artists = st.artists.iter().map(|a| (&a.uri, &a.name));
        let name = playlists.chain(albums).chain(artists).find(|(u, _)| **u == uri)?.1.clone();
        Some(Meta { name, image_url: None })
    }

    /// Replace the library with explicit playlists. `(name, readable, track seconds)`.
    pub fn with_playlists(clock: Clock, lists: &[(&str, bool, &[i64])]) -> Self {
        let sim = Sim::new(clock, 1);
        {
            let mut st = sim.st.lock().unwrap();
            st.playlists.clear();
            st.spotifys_own.clear();
            st.albums.clear();
            st.artists.clear();
            st.liked.clear();
            st.by_uri.clear();
            let mut n = 0;
            for (name, readable, secs) in lists {
                let id = slug(name);
                let tracks: Vec<Track> = secs
                    .iter()
                    .map(|s| {
                        n += 1;
                        Track {
                            uri: format!("spotify:track:t{n}"),
                            id: format!("t{n}"),
                            name: format!("{name} {n}"),
                            artists: vec![ArtistRef { id: "a1".into(), name: "Test Artist".into() }],
                            album: None,
                            duration_ms: s * 1000,
                            image_url: None,
                            explicit: false,
                            playable: true,
                        }
                    })
                    .collect();
                for t in &tracks {
                    st.by_uri.insert(t.uri.clone(), t.clone());
                }
                st.playlists.push(SimList {
                    summary: PlaylistSummary {
                        id: id.clone(),
                        uri: format!("spotify:playlist:{id}"),
                        name: name.to_string(),
                        description: None,
                        owner_name: Some(if *readable { "Demo Listener" } else { "Someone Else" }.into()),
                        owner_id: Some(if *readable { "demo" } else { "other" }.into()),
                        image_url: None,
                        total: Some(tracks.len() as u32),
                        readable: *readable,
                    },
                    tracks,
                });
            }
        }
        sim
    }

    // ---- Test and demo helpers (not part of the Spotify API) ----

    /// Commands received so far, oldest first.
    pub fn log(&self) -> Vec<String> {
        self.st.lock().unwrap().log.clone()
    }

    pub fn clear_log(&self) {
        self.st.lock().unwrap().log.clear();
    }

    /// Make the next `n` API calls fail with a network error.
    pub fn fail_next(&self, n: u32) {
        self.st.lock().unwrap().fail_next = n;
    }

    /// Accept shuffle commands but keep playing in list order (some devices
    /// behave like this). Makes test scenarios fully predictable.
    pub fn lock_shuffle(&self) {
        self.st.lock().unwrap().shuffle_locked = true;
    }

    /// Accept a list of songs to play, then go quiet instead of playing it.
    /// Spotify's desktop app did this for some weeks in 2026.
    pub fn break_lists(&self) {
        self.st.lock().unwrap().lists_broken = true;
    }

    pub fn set_premium(&self, premium: bool) {
        self.st.lock().unwrap().premium = premium;
    }

    /// Remove every device, as if Spotify was closed everywhere.
    pub fn drop_devices(&self) {
        let mut st = self.st.lock().unwrap();
        for d in &mut st.devices {
            d.is_active = false;
        }
        st.devices.clear();
        st.playing = false;
    }

    /// Spotify is opened again on this Mac and plays what it had.
    pub fn wake_device(&self) {
        let mut st = self.st.lock().unwrap();
        st.at_ms = self.clock.now_ms();
        st.devices = vec![mac(true)];
        st.playing = st.current.is_some();
    }

    /// The Spotify app on the Mac is quit.
    pub fn close_app(&self) {
        self.unplug("sim-mac");
        self.st.lock().unwrap().app_opens_at_ms = None;
    }

    /// A device is switched off and leaves the list. Music that played on it
    /// stops; on another device it plays on.
    pub fn unplug(&self, device_id: &str) {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        if st.devices.iter().any(|d| d.id == device_id && d.is_active) {
            st.playing = false;
        }
        st.devices.retain(|d| d.id != device_id);
    }

    /// A device stays in the list and turns down whatever it is asked to play
    /// with `error`, the way a speaker that lost its connection does.
    pub fn jam(&self, device_id: &str, error: SpotifyError) {
        self.st.lock().unwrap().jammed = Some((device_id.to_string(), error));
    }

    /// The Spotify app on the Mac is started. It shows up among the devices
    /// `ms` from now, not playing anything.
    pub fn open_app_in(&self, ms: i64) {
        self.st.lock().unwrap().app_opens_at_ms = Some(self.clock.now_ms() + ms);
    }

    pub fn app_is_open(&self) -> bool {
        self.st.lock().unwrap().devices.iter().any(|d| d.id == "sim-mac")
    }

    /// Accept the next `n` requests to move the music and do nothing, the way
    /// a device that woke up a moment ago can.
    pub fn lose_moves(&self, n: u32) {
        self.st.lock().unwrap().moves_lost = n;
    }

    /// The device the music is on.
    pub fn active_device(&self) -> Option<String> {
        self.st.lock().unwrap().devices.iter().find(|d| d.is_active).map(|d| d.id.clone())
    }

    pub fn volume_of(&self, device_id: &str) -> Option<u8> {
        self.st.lock().unwrap().devices.iter().find(|d| d.id == device_id).and_then(|d| d.volume_percent)
    }

    /// Make a device one that other apps cannot control.
    pub fn restrict(&self, device_id: &str) {
        for d in self.st.lock().unwrap().devices.iter_mut().filter(|d| d.id == device_id) {
            d.is_restricted = true;
        }
    }

    pub fn current_uri(&self) -> Option<String> {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        st.current.as_ref().map(|t| t.uri.clone())
    }

    pub fn context_uri(&self) -> Option<String> {
        self.st.lock().unwrap().ctx_uri.clone()
    }

    pub fn is_playing(&self) -> bool {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        st.playing
    }

    pub fn volume(&self) -> Option<u8> {
        let st = self.st.lock().unwrap();
        st.devices.iter().find(|d| d.is_active).and_then(|d| d.volume_percent)
    }

    fn with<R>(&self, name: &str, f: impl FnOnce(&mut State, i64) -> Result<R>) -> Result<R> {
        let now = self.clock.now_ms();
        let mut st = self.st.lock().unwrap();
        if st.fail_next > 0 {
            st.fail_next -= 1;
            return Err(SpotifyError::Network("simulated outage".into()));
        }
        st.settle(now);
        if st.app_opens_at_ms.is_some_and(|at| now >= at) {
            st.app_opens_at_ms = None;
            if !st.devices.iter().any(|d| d.id == "sim-mac") {
                st.devices.insert(0, mac(false));
            }
        }
        if !name.is_empty() {
            st.log.push(name.to_string());
        }
        f(&mut st, now)
    }
}

impl State {
    /// Advance playback to `now`.
    fn settle(&mut self, now: i64) {
        if self.playing
            && let Some(mut dur) = self.current.as_ref().map(|t| t.duration_ms.max(1))
        {
            let mut pos = self.pos_ms + (now - self.at_ms).max(0);
            while pos >= dur {
                pos -= dur;
                if self.repeat != RepeatMode::Track && !self.step_next() {
                    self.playing = false;
                    pos = 0;
                    break;
                }
                dur = self.current.as_ref().map(|t| t.duration_ms.max(1)).unwrap_or(1);
            }
            self.pos_ms = pos;
        }
        self.at_ms = now;
    }

    /// Move to the next track: user queue first, then the context.
    fn step_next(&mut self) -> bool {
        if let Some(t) = self.queue.pop_front() {
            self.current = Some(t);
            return true;
        }
        if self.order.is_empty() {
            return false;
        }
        let mut idx = self.ctx_pos + 1;
        if idx >= self.order.len() {
            if self.repeat == RepeatMode::Off {
                return false;
            }
            idx = 0;
            if self.shuffle {
                let mut o = std::mem::take(&mut self.order);
                self.rng.shuffle(&mut o);
                self.order = o;
            }
        }
        self.ctx_pos = idx;
        self.current = Some(self.order[idx].clone());
        true
    }

    fn active(&self) -> Option<usize> {
        self.devices.iter().position(|d| d.is_active)
    }

    fn require_player(&self) -> Result<usize> {
        if !self.premium {
            return Err(SpotifyError::PremiumRequired);
        }
        self.active().ok_or(SpotifyError::NoDevice)
    }

    /// Spotify answers "Device not found" for a device that is not listed,
    /// which is `NoDevice` here (see `http::map_error`).
    fn activate(&mut self, id: &str) -> Result<()> {
        if !self.devices.iter().any(|d| d.id == id) {
            return Err(SpotifyError::NoDevice);
        }
        for d in &mut self.devices {
            d.is_active = d.id == id;
        }
        Ok(())
    }

    fn context_tracks(&self, uri: &str) -> Option<Vec<Track>> {
        if let Some(p) = self.playlists.iter().chain(&self.spotifys_own).find(|p| p.summary.uri == uri) {
            return Some(p.tracks.clone());
        }
        if let Some(a) = self.albums.iter().find(|a| a.summary.uri == uri) {
            return Some(a.tracks.clone());
        }
        if let Some(ar) = self.artists.iter().find(|a| a.uri == uri) {
            let t: Vec<Track> = self
                .albums
                .iter()
                .filter(|a| a.summary.artists.iter().any(|x| x.id == ar.id))
                .flat_map(|a| a.tracks.iter().take(4).cloned())
                .collect();
            return Some(t);
        }
        None
    }

    fn build_order(&mut self, start: usize) {
        if self.shuffle && !self.ctx_tracks.is_empty() {
            let mut rest: Vec<Track> = self.ctx_tracks.clone();
            let first = rest.remove(start.min(rest.len() - 1));
            self.rng.shuffle(&mut rest);
            let mut order = vec![first];
            order.extend(rest);
            self.order = order;
            self.ctx_pos = 0;
        } else {
            self.order = self.ctx_tracks.clone();
            self.ctx_pos = start.min(self.order.len().saturating_sub(1));
        }
    }

    fn upcoming(&self, max: usize) -> Vec<Track> {
        let mut out: Vec<Track> = self.queue.iter().cloned().collect();
        if self.repeat == RepeatMode::Track {
            if let Some(c) = &self.current {
                while out.len() < max.min(3) {
                    out.push(c.clone());
                }
            }
            return out;
        }
        let n = self.order.len();
        if n > 0 {
            let mut idx = self.ctx_pos + 1;
            let mut wrapped = 0;
            while out.len() < max {
                if idx >= n {
                    if self.repeat == RepeatMode::Off || wrapped > 0 {
                        break;
                    }
                    idx = 0;
                    wrapped += 1;
                }
                out.push(self.order[idx].clone());
                idx += 1;
            }
        }
        out.truncate(max);
        out
    }
}

#[async_trait]
impl SpotifyApi for Sim {
    async fn me(&self) -> Result<UserProfile> {
        self.with("", |st, _| Ok(st.user.clone()))
    }

    async fn playback(&self) -> Result<Option<Playback>> {
        self.with("", |st, now| {
            let Some(i) = st.active() else { return Ok(None) };
            Ok(Some(Playback {
                device: st.devices[i].clone(),
                is_playing: st.playing,
                progress_ms: st.pos_ms,
                item: st.current.clone(),
                context_uri: st.ctx_uri.clone(),
                shuffle: st.shuffle,
                repeat: st.repeat,
                fetched_at_ms: now,
            }))
        })
    }

    async fn queue(&self) -> Result<QueueView> {
        self.with("", |st, _| Ok(QueueView { current: st.current.clone(), upcoming: st.upcoming(20) }))
    }

    async fn devices(&self) -> Result<Vec<Device>> {
        self.with("", |st, _| Ok(st.devices.clone()))
    }

    async fn transfer(&self, device_id: &str, play: bool) -> Result<()> {
        self.with(&format!("transfer {device_id}"), |st, _| {
            if !st.premium {
                return Err(SpotifyError::PremiumRequired);
            }
            if !st.devices.iter().any(|d| d.id == device_id) {
                return Err(SpotifyError::NoDevice);
            }
            if st.moves_lost > 0 {
                st.moves_lost -= 1;
                return Ok(());
            }
            st.activate(device_id)?;
            if play && st.current.is_some() {
                st.playing = true;
            }
            Ok(())
        })
    }

    async fn play(&self, req: PlayRequest) -> Result<()> {
        let label = match (&req.context_uri, &req.uris) {
            (Some(c), _) => format!("play {c}"),
            (None, Some(u)) => format!("play uris[{}]", u.len()),
            _ => "play".to_string(),
        };
        self.with(&label, |st, _| {
            if !st.premium {
                return Err(SpotifyError::PremiumRequired);
            }
            if let Some(id) = &req.device_id {
                if let Some((_, error)) = st.jammed.as_ref().filter(|(jammed, _)| jammed == id) {
                    return Err(error.clone());
                }
                st.activate(id)?;
            }
            st.require_player()?;
            let tracks = if let Some(uri) = &req.context_uri {
                let t = st.context_tracks(uri).ok_or(SpotifyError::NotFound)?;
                st.ctx_uri = Some(uri.clone());
                Some(t)
            } else if let Some(uris) = &req.uris {
                if st.lists_broken {
                    st.playing = false;
                    st.current = None;
                    return Ok(());
                }
                let t: Vec<Track> = uris.iter().filter_map(|u| st.by_uri.get(u).cloned()).collect();
                st.ctx_uri = None;
                Some(t)
            } else {
                None
            };
            if let Some(tracks) = tracks {
                if tracks.is_empty() {
                    return Err(SpotifyError::NotFound);
                }
                let start = match &req.offset {
                    Some(Offset::Position(p)) => (*p as usize).min(tracks.len() - 1),
                    Some(Offset::Uri(u)) => tracks.iter().position(|t| &t.uri == u).unwrap_or(0),
                    None => 0,
                };
                st.ctx_tracks = tracks;
                st.build_order(start);
                st.current = Some(st.order[st.ctx_pos].clone());
                st.pos_ms = req.position_ms.unwrap_or(0).max(0);
            } else if st.current.is_none() {
                return Err(SpotifyError::Api { status: 404, message: "Nothing to resume".into() });
            } else if let Some(p) = req.position_ms {
                st.pos_ms = p.max(0);
            }
            st.playing = true;
            Ok(())
        })
    }

    async fn pause(&self) -> Result<()> {
        self.with("pause", |st, _| {
            st.require_player()?;
            st.playing = false;
            Ok(())
        })
    }

    async fn next(&self) -> Result<()> {
        self.with("next", |st, _| {
            st.require_player()?;
            if st.step_next() {
                st.pos_ms = 0;
                st.playing = true;
            } else {
                st.playing = false;
                st.pos_ms = 0;
            }
            Ok(())
        })
    }

    async fn previous(&self) -> Result<()> {
        self.with("previous", |st, _| {
            st.require_player()?;
            if st.pos_ms <= 3000 && st.ctx_pos > 0 && !st.order.is_empty() {
                st.ctx_pos -= 1;
                st.current = Some(st.order[st.ctx_pos].clone());
            }
            st.pos_ms = 0;
            Ok(())
        })
    }

    async fn seek(&self, position_ms: i64) -> Result<()> {
        self.with("seek", |st, _| {
            st.require_player()?;
            let max = st.current.as_ref().map(|t| t.duration_ms).unwrap_or(0);
            st.pos_ms = position_ms.clamp(0, max);
            Ok(())
        })
    }

    async fn set_volume(&self, percent: u8) -> Result<()> {
        self.with(&format!("volume {percent}"), |st, _| {
            let i = st.require_player()?;
            if !st.devices[i].supports_volume {
                return Err(SpotifyError::Forbidden("device volume is fixed".into()));
            }
            st.devices[i].volume_percent = Some(percent.min(100));
            Ok(())
        })
    }

    async fn set_shuffle(&self, on: bool) -> Result<()> {
        self.with(&format!("shuffle {on}"), |st, _| {
            st.require_player()?;
            if st.shuffle != on && !st.shuffle_locked {
                st.shuffle = on;
                if !st.ctx_tracks.is_empty() {
                    let cur_ctx = st.order.get(st.ctx_pos).map(|t| t.uri.clone());
                    let start = cur_ctx.and_then(|u| st.ctx_tracks.iter().position(|t| t.uri == u)).unwrap_or(0);
                    st.build_order(start);
                }
            }
            Ok(())
        })
    }

    async fn set_repeat(&self, mode: RepeatMode) -> Result<()> {
        self.with(&format!("repeat {}", mode.as_str()), |st, _| {
            st.require_player()?;
            st.repeat = mode;
            Ok(())
        })
    }

    async fn add_to_queue(&self, uri: &str) -> Result<()> {
        self.with(&format!("queue {uri}"), |st, _| {
            st.require_player()?;
            let t = st.by_uri.get(uri).cloned().ok_or(SpotifyError::NotFound)?;
            st.queue.push_back(t);
            Ok(())
        })
    }

    async fn my_playlists(&self, offset: u32, limit: u32) -> Result<Page<PlaylistSummary>> {
        self.with("", |st, _| {
            let all: Vec<PlaylistSummary> = st.playlists.iter().map(|p| p.summary.clone()).collect();
            Ok(page(all, offset, limit))
        })
    }

    async fn playlist(&self, id: &str) -> Result<PlaylistSummary> {
        self.with("", |st, _| {
            st.playlists.iter().find(|p| p.summary.id == id).map(|p| p.summary.clone()).ok_or(SpotifyError::NotFound)
        })
    }

    async fn playlist_tracks(&self, id: &str, offset: u32, limit: u32) -> Result<Page<Track>> {
        self.with("", |st, _| {
            let p = st.playlists.iter().find(|p| p.summary.id == id).ok_or(SpotifyError::NotFound)?;
            if !p.summary.readable {
                return Err(SpotifyError::Forbidden("playlist contents are not shared with this app".into()));
            }
            Ok(page(p.tracks.clone(), offset, limit))
        })
    }

    async fn liked_tracks(&self, offset: u32, limit: u32) -> Result<Page<Track>> {
        self.with("", |st, _| Ok(page(st.liked.clone(), offset, limit)))
    }

    async fn saved_albums(&self, offset: u32, limit: u32) -> Result<Page<AlbumSummary>> {
        self.with("", |st, _| {
            let all: Vec<AlbumSummary> = st.albums.iter().filter(|a| a.saved).map(|a| a.summary.clone()).collect();
            Ok(page(all, offset, limit))
        })
    }

    async fn followed_artists(&self, _after: Option<String>, limit: u32) -> Result<Page<ArtistSummary>> {
        self.with("", |st, _| Ok(page(st.artists.clone(), 0, limit)))
    }

    async fn album(&self, id: &str) -> Result<AlbumSummary> {
        self.with("", |st, _| {
            st.albums.iter().find(|a| a.summary.id == id).map(|a| a.summary.clone()).ok_or(SpotifyError::NotFound)
        })
    }

    async fn album_tracks(&self, id: &str, offset: u32, limit: u32) -> Result<Page<Track>> {
        self.with("", |st, _| {
            let a = st.albums.iter().find(|a| a.summary.id == id).ok_or(SpotifyError::NotFound)?;
            Ok(page(a.tracks.clone(), offset, limit))
        })
    }

    async fn artist(&self, id: &str) -> Result<ArtistSummary> {
        self.with("", |st, _| st.artists.iter().find(|a| a.id == id).cloned().ok_or(SpotifyError::NotFound))
    }

    async fn artist_albums(&self, id: &str, offset: u32, limit: u32) -> Result<Page<AlbumSummary>> {
        self.with("", |st, _| {
            if limit > ARTIST_ALBUMS_MAX {
                return Err(SpotifyError::Api { status: 400, message: "Invalid limit".into() });
            }
            let all: Vec<AlbumSummary> = st
                .albums
                .iter()
                .filter(|a| a.summary.artists.iter().any(|x| x.id == id))
                .map(|a| a.summary.clone())
                .collect();
            Ok(page(all, offset, limit))
        })
    }

    async fn search(&self, query: &str, offset: u32) -> Result<SearchResults> {
        self.with("", |st, _| {
            let q = query.to_lowercase();
            let hit = |s: &str| s.to_lowercase().contains(&q);
            let off = offset as usize;
            let mut seen = std::collections::HashSet::new();
            let mut tracks: Vec<Track> = Vec::new();
            for p in &st.playlists {
                for t in &p.tracks {
                    if (hit(&t.name) || t.artists.iter().any(|a| hit(&a.name))) && seen.insert(t.uri.clone()) {
                        tracks.push(t.clone());
                    }
                }
            }
            Ok(SearchResults {
                tracks: tracks.into_iter().skip(off).take(10).collect(),
                artists: st.artists.iter().filter(|a| hit(&a.name)).skip(off).take(10).cloned().collect(),
                albums: st
                    .albums
                    .iter()
                    .filter(|a| hit(&a.summary.name) || a.summary.artists.iter().any(|x| hit(&x.name)))
                    .skip(off)
                    .take(10)
                    .map(|a| a.summary.clone())
                    .collect(),
                playlists: st
                    .playlists
                    .iter()
                    .filter(|p| hit(&p.summary.name))
                    .skip(off)
                    .take(10)
                    .map(|p| p.summary.clone())
                    .collect(),
            })
        })
    }
}

fn page<T>(all: Vec<T>, offset: u32, limit: u32) -> Page<T> {
    let total = all.len() as u32;
    let limit = limit.max(1);
    let items: Vec<T> = all.into_iter().skip(offset as usize).take(limit as usize).collect();
    let end = offset + items.len() as u32;
    Page { items, total, offset, next: (end < total).then(|| end.to_string()) }
}

fn slug(s: &str) -> String {
    s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

// ---- Fictional library ----

struct Library {
    playlists: Vec<SimList>,
    spotifys_own: Vec<SimList>,
    albums: Vec<SimAlbum>,
    artists: Vec<ArtistSummary>,
    liked: Vec<Track>,
    by_uri: HashMap<String, Track>,
}

const WORDS_A: &[&str] = &[
    "Iron", "Glass", "Quiet", "Amber", "Northern", "Hollow", "Silver", "Paper", "Velvet", "Static", "Low", "Bright",
    "Salt", "Winter", "Copper", "Slow", "Distant", "Ember", "Pale", "Tidal", "Granite", "Lantern", "Cedar", "Violet",
];
const WORDS_B: &[&str] = &[
    "Hours",
    "Corridor",
    "Engine",
    "Harbor",
    "Signal",
    "Meridian",
    "Orchard",
    "Furnace",
    "Lattice",
    "Current",
    "Atlas",
    "Window",
    "Archive",
    "Cathedral",
    "Mile",
    "Garden",
    "Circuit",
    "Horizon",
    "Machine",
    "River",
    "Canopy",
    "Vessel",
    "Afterglow",
    "Staircase",
];
const ARTISTS: &[&str] = &[
    "Anvil Choir",
    "Marrow & Flint",
    "Halden Vey",
    "The Lantern Quartet",
    "Orrin Vale",
    "Sister Meridian",
    "Kestrel Low",
    "Praise Without End",
    "Tessellate",
    "Nocturne Assembly",
    "Odd Harbor",
    "Ravi & the Morning Raga",
];

#[allow(clippy::type_complexity)]
fn build_library(rng: &mut Rng) -> Library {
    let artists: Vec<ArtistSummary> = ARTISTS
        .iter()
        .enumerate()
        .map(|(i, name)| ArtistSummary {
            id: format!("simar{i}"),
            uri: format!("spotify:artist:simar{i}"),
            name: name.to_string(),
            image_url: None,
        })
        .collect();

    let mut n = 0usize;
    let mut by_uri = HashMap::new();
    let mut make_track = |rng: &mut Rng, artist: &ArtistSummary, album: Option<&AlbumRef>, lo: i64, hi: i64| {
        n += 1;
        let name = format!("{} {}", WORDS_A[rng.below(WORDS_A.len())], WORDS_B[rng.below(WORDS_B.len())]);
        let t = Track {
            uri: format!("spotify:track:sim{n:04}"),
            id: format!("sim{n:04}"),
            name,
            artists: vec![ArtistRef { id: artist.id.clone(), name: artist.name.clone() }],
            album: album.cloned(),
            duration_ms: rng.range(lo, hi) * 1000,
            image_url: None,
            explicit: false,
            playable: true,
        };
        by_uri.insert(t.uri.clone(), t.clone());
        t
    };

    // (name, owner, readable, artist indexes, track count, min secs, max secs, description)
    let specs: &[(&str, &str, bool, &[usize], usize, i64, i64, &str)] = &[
        ("Iron Hours", "Demo Listener", true, &[0, 1], 44, 190, 460, "Riffs for heads-down work"),
        ("Glass Corridors", "Demo Listener", true, &[2, 3], 38, 140, 370, "Neoclassical piano and strings"),
        ("Night Shift Lo-fi", "Demo Listener", true, &[6, 10], 60, 110, 200, "Beats that stay out of the way"),
        ("Ambient Drift", "Demo Listener", true, &[4, 9], 26, 270, 660, "Slow air for a real break"),
        ("Bhakti Morning", "Demo Listener", true, &[7, 11], 18, 300, 570, "Chants and kirtan"),
        ("Heads Down Electronica", "Tidewater Radio", false, &[8, 10], 50, 180, 420, "Followed playlist"),
        ("Rainy Window Jazz", "Blue Hour", false, &[3, 5], 40, 150, 330, "Followed playlist"),
    ];
    let mut playlists = Vec::new();
    for (i, (name, owner, readable, ar, count, lo, hi, desc)) in specs.iter().enumerate() {
        let tracks: Vec<Track> =
            (0..*count).map(|k| make_track(rng, &artists[ar[k % ar.len()]], None, *lo, *hi)).collect();
        playlists.push(SimList {
            summary: PlaylistSummary {
                id: format!("simpl{i}"),
                uri: format!("spotify:playlist:simpl{i}"),
                name: name.to_string(),
                description: Some(desc.to_string()),
                owner_name: Some(owner.to_string()),
                owner_id: Some(if *readable { "demo".into() } else { slug(owner) }),
                image_url: None,
                total: Some(tracks.len() as u32),
                readable: *readable,
            },
            tracks,
        });
    }

    let album_specs: &[(&str, usize, &str, usize, i64, i64)] = &[
        ("Furnace Psalms", 0, "2024", 9, 220, 480),
        ("Flint Season", 1, "2022", 10, 200, 400),
        ("Études for an Empty Station", 2, "2023", 12, 130, 330),
        ("Small Hours, Large Rooms", 4, "2021", 8, 300, 720),
        ("Kirtan at First Light", 11, "2025", 7, 320, 600),
        ("Low Tide Tapes", 6, "2026", 14, 100, 190),
    ];
    let mut albums: Vec<SimAlbum> = Vec::new();
    let mut add_album =
        |rng: &mut Rng, name: &str, ar: &usize, year: &str, count: &usize, lo: &i64, hi: &i64, saved| {
            let aref = AlbumRef { id: format!("simal{}", albums.len()), name: name.to_string() };
            let tracks: Vec<Track> =
                (0..*count).map(|_| make_track(rng, &artists[*ar], Some(&aref), *lo, *hi)).collect();
            albums.push(SimAlbum {
                summary: AlbumSummary {
                    id: aref.id.clone(),
                    uri: format!("spotify:album:{}", aref.id),
                    name: name.to_string(),
                    artists: vec![ArtistRef { id: artists[*ar].id.clone(), name: artists[*ar].name.clone() }],
                    image_url: None,
                    year: Some(year.to_string()),
                    total: Some(*count as u32),
                },
                tracks,
                saved,
            });
        };
    for (name, ar, year, count, lo, hi) in album_specs {
        add_album(rng, name, ar, year, count, lo, hi, true);
    }

    let mut liked: Vec<Track> = playlists.iter().flat_map(|p| p.tracks.iter().step_by(5).cloned()).collect();
    rng.shuffle(&mut liked);

    // More albums by one artist than Spotify lists in one answer.
    for n in 1..=11 {
        add_album(rng, &format!("Live at the Foundry, Vol. {n}"), &0, "2026", &6, &240, &480, false);
    }

    // Made last and from numbers of its own, so that everything else is what
    // it was before this existed.
    let own = &mut Rng::new(48);
    let tracks: Vec<Track> = (0..48).map(|k| make_track(own, &artists[[2, 9][k % 2]], None, 150, 300)).collect();
    let spotifys_own = vec![SimList {
        summary: PlaylistSummary {
            id: Sim::SPOTIFYS_OWN.into(),
            uri: format!("spotify:playlist:{}", Sim::SPOTIFYS_OWN),
            name: "Still Water Focus".into(),
            description: None,
            owner_name: Some("Spotify".into()),
            owner_id: Some("spotify".into()),
            image_url: None,
            total: Some(tracks.len() as u32),
            readable: false,
        },
        tracks,
    }];

    Library { playlists, spotifys_own, albums, artists, liked, by_uri }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sim() -> Sim {
        Sim::with_playlists(
            Clock::virtual_at(0, 1.0),
            &[("focus", true, &[100, 200, 300]), ("recharge", false, &[60, 60])],
        )
    }

    #[tokio::test(start_paused = true)]
    async fn context_advances_and_queue_plays_first() {
        let s = sim();
        s.play(PlayRequest::context("spotify:playlist:focus")).await.unwrap();
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t1");
        s.add_to_queue("spotify:track:t3").await.unwrap();
        tokio::time::advance(Duration::from_secs(101)).await;
        // Queued track plays before the context continues.
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t3");
        tokio::time::advance(Duration::from_secs(300)).await;
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t2");
        let pb = s.playback().await.unwrap().unwrap();
        assert_eq!(pb.progress_ms, 1_000);
        // Context ends without repeat: playback stops.
        tokio::time::advance(Duration::from_secs(600)).await;
        assert!(!s.is_playing());
    }

    #[tokio::test(start_paused = true)]
    async fn repeat_context_wraps_and_queue_view_shows_upcoming() {
        let s = sim();
        s.set_repeat(RepeatMode::Context).await.unwrap();
        s.play(PlayRequest::context("spotify:playlist:recharge")).await.unwrap();
        let q = s.queue().await.unwrap();
        assert_eq!(q.current.unwrap().id, "t4");
        assert_eq!(q.upcoming.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t5", "t4", "t5"]);
        tokio::time::advance(Duration::from_secs(125)).await;
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t4");
        assert!(s.is_playing());
    }

    #[tokio::test(start_paused = true)]
    async fn unreadable_playlists_still_play() {
        let s = sim();
        assert!(matches!(s.playlist_tracks("recharge", 0, 50).await, Err(SpotifyError::Forbidden(_))));
        s.play(PlayRequest::context("spotify:playlist:recharge")).await.unwrap();
        assert!(s.is_playing());
    }

    #[tokio::test(start_paused = true)]
    async fn demo_library_is_deterministic() {
        let a = Sim::new(Clock::virtual_at(0, 1.0), 42);
        let b = Sim::new(Clock::virtual_at(0, 1.0), 42);
        let pa = a.my_playlists(0, 50).await.unwrap();
        let pb = b.my_playlists(0, 50).await.unwrap();
        assert_eq!(pa, pb);
        assert_eq!(pa.items.len(), 7);
        let ta = a.playlist_tracks("simpl0", 0, 100).await.unwrap();
        assert_eq!(ta.items, b.playlist_tracks("simpl0", 0, 100).await.unwrap().items);
    }
}
