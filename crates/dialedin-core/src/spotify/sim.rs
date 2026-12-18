//! A simulated Spotify app that lives in memory.
//!
//! It models what the engine depends on: an app that is open or closed, music
//! that plays from a playlist with shuffle and repeat, a volume, and playback
//! that advances with the clock. Like the real app, it does not say what
//! comes next. Tests drive it with a paused tokio clock; demo mode runs it at
//! high speed so the whole app can be explored without Spotify.

use super::*;
use crate::clock::Clock;
use crate::model::{Source, SourceKind};
use crate::util::Rng;
use std::sync::Mutex;

/// Something that can be played: a playlist, an album, an artist, Liked Songs.
#[derive(Clone, Debug)]
struct Context {
    source: Source,
    tracks: Vec<Track>,
}

struct State {
    contexts: Vec<Context>,
    /// The app is running.
    open: bool,
    /// macOS lets dialedin control it.
    allowed: bool,
    ctx_uri: Option<String>,
    ctx_tracks: Vec<Track>,
    order: Vec<Track>,
    ctx_pos: usize,
    current: Option<Track>,
    pos_ms: i64,
    at_ms: i64,
    playing: bool,
    shuffle: bool,
    repeat: bool,
    volume: u8,
    rng: Rng,
    log: Vec<String>,
    fail_next: u32,
    shuffle_locked: bool,
    /// How many requests to play something are taken and then not done.
    plays_ignored: u32,
    /// When an app that is starting has finished starting.
    opens_at_ms: Option<i64>,
}

pub struct Sim {
    clock: Clock,
    st: Mutex<State>,
}

impl Sim {
    /// A simulated Spotify app with a small fictional catalog. It is open,
    /// and nothing is playing.
    pub fn new(clock: Clock, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let contexts = build_library(&mut rng);
        Self::holding(clock, contexts, rng)
    }

    /// One with these playlists only: `(name, the length of each song in seconds)`.
    /// A playlist's URI is `spotify:playlist:<name>`, and the songs are
    /// numbered `t1`, `t2`, ... across all of them.
    pub fn with_playlists(clock: Clock, lists: &[(&str, &[i64])]) -> Self {
        let mut n = 0;
        let contexts = lists
            .iter()
            .map(|(name, secs)| Context {
                source: Source {
                    uri: format!("spotify:playlist:{}", slug(name)),
                    kind: SourceKind::Playlist,
                    name: name.to_string(),
                    image_url: None,
                    subtitle: Some("Playlist".into()),
                },
                tracks: secs
                    .iter()
                    .map(|s| {
                        n += 1;
                        Track {
                            uri: format!("spotify:track:t{n}"),
                            name: format!("{name} {n}"),
                            artist: "Test Artist".into(),
                            album: String::new(),
                            duration_ms: s * 1000,
                            image_url: None,
                        }
                    })
                    .collect(),
            })
            .collect();
        Self::holding(clock, contexts, Rng::new(1))
    }

    fn holding(clock: Clock, contexts: Vec<Context>, rng: Rng) -> Self {
        let at_ms = clock.now_ms();
        Sim {
            clock,
            st: Mutex::new(State {
                contexts,
                open: true,
                allowed: true,
                ctx_uri: None,
                ctx_tracks: Vec::new(),
                order: Vec::new(),
                ctx_pos: 0,
                current: None,
                pos_ms: 0,
                at_ms,
                playing: false,
                shuffle: false,
                repeat: false,
                volume: 70,
                rng,
                log: Vec::new(),
                fail_next: 0,
                shuffle_locked: false,
                plays_ignored: 0,
                opens_at_ms: None,
            }),
        }
    }

    // ---- What a real Spotify app cannot be asked: for tests and the demo ----

    /// Everything in the catalog, as music a block can play.
    pub fn shelf(&self) -> Vec<Source> {
        self.st.lock().unwrap().contexts.iter().map(|c| c.source.clone()).collect()
    }

    /// What the catalog calls `uri`.
    pub fn describe(&self, uri: &str) -> Option<Source> {
        self.st.lock().unwrap().contexts.iter().find(|c| c.source.uri == uri).map(|c| c.source.clone())
    }

    /// Commands received so far, oldest first.
    pub fn log(&self) -> Vec<String> {
        self.st.lock().unwrap().log.clone()
    }

    pub fn clear_log(&self) {
        self.st.lock().unwrap().log.clear();
    }

    /// Make the next `n` calls fail as if the app did not answer.
    pub fn fail_next(&self, n: u32) {
        self.st.lock().unwrap().fail_next = n;
    }

    /// Take shuffle commands and keep playing in list order. Makes test
    /// scenarios fully predictable.
    pub fn lock_shuffle(&self) {
        self.st.lock().unwrap().shuffle_locked = true;
    }

    /// Take the next `n` requests to play something and do nothing.
    pub fn ignore_plays(&self, n: u32) {
        self.st.lock().unwrap().plays_ignored = n;
    }

    /// The app is quit. The music stops with it.
    pub fn quit(&self) {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        st.open = false;
        st.playing = false;
        st.opens_at_ms = None;
    }

    /// The app is started. It is open `ms` from now, with what it had loaded
    /// and not playing.
    pub fn open_in(&self, ms: i64) {
        self.st.lock().unwrap().opens_at_ms = Some(self.clock.now_ms() + ms);
    }

    pub fn is_open(&self) -> bool {
        let now = self.clock.now_ms();
        let mut st = self.st.lock().unwrap();
        st.wake(now);
        st.open
    }

    /// macOS is told that dialedin may, or may not, control the app.
    pub fn allow(&self, allowed: bool) {
        self.st.lock().unwrap().allowed = allowed;
    }

    pub fn current_uri(&self) -> Option<String> {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        st.current.as_ref().map(|t| t.uri.clone())
    }

    /// What the music is playing from.
    pub fn context_uri(&self) -> Option<String> {
        self.st.lock().unwrap().ctx_uri.clone()
    }

    pub fn position_ms(&self) -> i64 {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        st.pos_ms
    }

    pub fn is_playing(&self) -> bool {
        let mut st = self.st.lock().unwrap();
        st.settle(self.clock.now_ms());
        st.playing
    }

    pub fn volume(&self) -> u8 {
        self.st.lock().unwrap().volume
    }

    pub fn shuffle(&self) -> bool {
        self.st.lock().unwrap().shuffle
    }

    /// Run `f` as a command named `name` in the log: the app has to be open,
    /// and dialedin allowed to control it.
    fn command<R>(&self, name: &str, f: impl FnOnce(&mut State) -> Result<R>) -> Result<R> {
        let now = self.clock.now_ms();
        let mut st = self.st.lock().unwrap();
        st.answer(now)?;
        if !st.open {
            return Err(SpotifyError::NotRunning);
        }
        if !st.allowed {
            return Err(SpotifyError::NotAllowed);
        }
        st.log.push(name.to_string());
        f(&mut st)
    }
}

impl State {
    fn wake(&mut self, now: i64) {
        if self.opens_at_ms.is_some_and(|at| now >= at) {
            self.opens_at_ms = None;
            self.open = true;
            self.at_ms = now;
        }
    }

    /// Before anything is answered: the app may have finished starting, the
    /// call may be one that fails, and the music has moved on.
    fn answer(&mut self, now: i64) -> Result<()> {
        self.wake(now);
        if self.fail_next > 0 {
            self.fail_next -= 1;
            return Err(SpotifyError::Timeout);
        }
        self.settle(now);
        Ok(())
    }

    /// Advance playback to `now`.
    fn settle(&mut self, now: i64) {
        if self.playing
            && let Some(mut dur) = self.current.as_ref().map(|t| t.duration_ms.max(1))
        {
            let mut pos = self.pos_ms + (now - self.at_ms).max(0);
            while pos >= dur {
                pos -= dur;
                if !self.step_next() {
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

    /// Move to the next song of what is playing. False at the end of it,
    /// with repeat off.
    fn step_next(&mut self) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let mut idx = self.ctx_pos + 1;
        if idx >= self.order.len() {
            if !self.repeat {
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

    fn tracks_of(&self, uri: &str) -> Option<Vec<Track>> {
        self.contexts.iter().find(|c| c.source.plays() == Some(uri)).map(|c| c.tracks.clone())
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
}

#[async_trait]
impl Player for Sim {
    async fn state(&self) -> Result<Option<Playback>> {
        let now = self.clock.now_ms();
        let mut st = self.st.lock().unwrap();
        st.answer(now)?;
        if !st.open {
            return Ok(None);
        }
        if !st.allowed {
            return Err(SpotifyError::NotAllowed);
        }
        Ok(Some(Playback {
            is_playing: st.playing,
            progress_ms: st.pos_ms,
            item: st.current.clone(),
            volume_percent: st.volume,
            shuffle: st.shuffle,
            repeat: st.repeat,
            fetched_at_ms: now,
        }))
    }

    async fn play(&self, req: PlayRequest) -> Result<()> {
        let mut label = format!("play {}", req.uri);
        if let Some(c) = &req.context {
            label += &format!(" in {c}");
        }
        if req.after {
            label += ", then next";
        }
        self.command(&label, |st| {
            if st.plays_ignored > 0 {
                st.plays_ignored -= 1;
                return Ok(());
            }
            if let Some(on) = req.shuffle
                && !st.shuffle_locked
            {
                st.shuffle = on;
            }
            if let Some(on) = req.repeat {
                st.repeat = on;
            }
            let unknown = || SpotifyError::Failed("there is no such thing to play".into());
            let (context, tracks, start) = match &req.context {
                // One song of something, and the rest of it after that.
                Some(c) => {
                    let tracks = st.tracks_of(c).ok_or_else(unknown)?;
                    let start = tracks.iter().position(|t| t.uri == req.uri).unwrap_or(0);
                    (c.clone(), tracks, start)
                }
                // All of something: from the top, or from anywhere with shuffle on.
                None => {
                    let tracks = st.tracks_of(&req.uri).ok_or_else(unknown)?;
                    let start = if st.shuffle { st.rng.below(tracks.len()) } else { 0 };
                    (req.uri.clone(), tracks, start)
                }
            };
            if tracks.is_empty() {
                return Err(unknown());
            }
            st.ctx_uri = Some(context);
            st.ctx_tracks = tracks;
            st.build_order(start);
            st.current = Some(st.order[st.ctx_pos].clone());
            st.pos_ms = 0;
            st.playing = !req.after || st.step_next();
            Ok(())
        })
    }

    async fn resume(&self) -> Result<()> {
        self.command("resume", |st| {
            st.playing = st.current.is_some();
            Ok(())
        })
    }

    async fn pause(&self) -> Result<()> {
        self.command("pause", |st| {
            st.playing = false;
            Ok(())
        })
    }

    async fn next(&self) -> Result<()> {
        self.command("next", |st| {
            st.playing = st.step_next();
            st.pos_ms = 0;
            Ok(())
        })
    }

    async fn previous(&self) -> Result<()> {
        self.command("previous", |st| {
            if st.pos_ms <= 3000 && st.ctx_pos > 0 && !st.order.is_empty() {
                st.ctx_pos -= 1;
                st.current = Some(st.order[st.ctx_pos].clone());
            }
            st.pos_ms = 0;
            Ok(())
        })
    }

    async fn seek(&self, position_ms: i64) -> Result<()> {
        self.command(&format!("seek {position_ms}"), |st| {
            let max = st.current.as_ref().map(|t| t.duration_ms).unwrap_or(0);
            st.pos_ms = position_ms.clamp(0, max);
            Ok(())
        })
    }

    async fn set_volume(&self, percent: u8) -> Result<()> {
        self.command(&format!("volume {percent}"), |st| {
            st.volume = percent.min(100);
            Ok(())
        })
    }

    async fn set_shuffle(&self, on: bool) -> Result<()> {
        self.command(&format!("shuffle {on}"), |st| {
            if st.shuffle != on && !st.shuffle_locked {
                st.shuffle = on;
                if !st.ctx_tracks.is_empty() {
                    let cur = st.order.get(st.ctx_pos).map(|t| t.uri.clone());
                    let start = cur.and_then(|u| st.ctx_tracks.iter().position(|t| t.uri == u)).unwrap_or(0);
                    st.build_order(start);
                }
            }
            Ok(())
        })
    }

    async fn set_repeat(&self, on: bool) -> Result<()> {
        self.command(&format!("repeat {on}"), |st| {
            st.repeat = on;
            Ok(())
        })
    }
}

fn slug(s: &str) -> String {
    s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

// ---- Fictional catalog ----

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

/// Liked Songs, seven playlists, six albums and four artists.
fn build_library(rng: &mut Rng) -> Vec<Context> {
    let mut n = 0usize;
    let mut song = |rng: &mut Rng, artist: usize, album: &str, lo: i64, hi: i64| {
        n += 1;
        Track {
            uri: format!("spotify:track:sim{n:04}"),
            name: format!("{} {}", WORDS_A[rng.below(WORDS_A.len())], WORDS_B[rng.below(WORDS_B.len())]),
            artist: ARTISTS[artist].to_string(),
            album: album.to_string(),
            duration_ms: rng.range(lo, hi) * 1000,
            image_url: None,
        }
    };
    let source = |kind: SourceKind, id: String, name: &str| {
        let (word, subtitle) = match kind {
            SourceKind::Album => ("album", "Album"),
            SourceKind::Artist => ("artist", "Artist"),
            _ => ("playlist", "Playlist"),
        };
        Source {
            uri: format!("spotify:{word}:{id}"),
            kind,
            name: name.to_string(),
            image_url: None,
            subtitle: Some(subtitle.into()),
        }
    };

    // (name, artists, songs, shortest and longest in seconds)
    let playlist_specs: &[(&str, &[usize], usize, i64, i64)] = &[
        ("Iron Hours", &[0, 1], 44, 190, 460),
        ("Glass Corridors", &[2, 3], 38, 140, 370),
        ("Night Shift Lo-fi", &[6, 10], 60, 110, 200),
        ("Ambient Drift", &[4, 9], 26, 270, 660),
        ("Bhakti Morning", &[7, 11], 18, 300, 570),
        ("Heads Down Electronica", &[8, 10], 50, 180, 420),
        ("Rainy Window Jazz", &[3, 5], 40, 150, 330),
    ];
    let mut playlists = Vec::new();
    for (i, (name, artists, count, lo, hi)) in playlist_specs.iter().enumerate() {
        playlists.push(Context {
            source: source(SourceKind::Playlist, format!("simpl{i}"), name),
            tracks: (0..*count).map(|k| song(rng, artists[k % artists.len()], "", *lo, *hi)).collect(),
        });
    }

    let album_specs: &[(&str, usize, usize, i64, i64)] = &[
        ("Furnace Psalms", 0, 9, 220, 480),
        ("Flint Season", 1, 10, 200, 400),
        ("Études for an Empty Station", 2, 12, 130, 330),
        ("Small Hours, Large Rooms", 4, 8, 300, 720),
        ("Kirtan at First Light", 11, 7, 320, 600),
        ("Low Tide Tapes", 6, 14, 100, 190),
    ];
    let mut albums = Vec::new();
    let mut artists = Vec::new();
    for (i, (name, artist, count, lo, hi)) in album_specs.iter().enumerate() {
        let tracks: Vec<Track> = (0..*count).map(|_| song(rng, *artist, name, *lo, *hi)).collect();
        // The first four artists with an album can be played as artists too.
        if artists.len() < 4 {
            artists.push(Context {
                source: source(SourceKind::Artist, format!("simar{artist}"), ARTISTS[*artist]),
                tracks: tracks.clone(),
            });
        }
        albums.push(Context { source: source(SourceKind::Album, format!("simal{i}"), name), tracks });
    }

    let mut liked: Vec<Track> = playlists.iter().flat_map(|p| p.tracks.iter().step_by(5).cloned()).collect();
    rng.shuffle(&mut liked);

    let mut all = vec![Context { source: Source::liked(), tracks: liked }];
    all.extend(playlists);
    all.extend(albums);
    all.extend(artists);
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sim() -> Sim {
        Sim::with_playlists(Clock::virtual_at(0, 1.0), &[("focus", &[100, 200, 300]), ("recharge", &[60, 60])])
    }

    #[tokio::test(start_paused = true)]
    async fn a_playlist_plays_through_and_stops_without_repeat() {
        let s = sim();
        s.play(PlayRequest::of("spotify:playlist:focus")).await.unwrap();
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t1");
        tokio::time::advance(Duration::from_secs(101)).await;
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t2");
        let pb = s.state().await.unwrap().unwrap();
        assert_eq!((pb.progress_ms, pb.volume_percent), (1_000, 70));
        tokio::time::advance(Duration::from_secs(600)).await;
        assert!(!s.is_playing());
    }

    #[tokio::test(start_paused = true)]
    async fn repeat_starts_a_playlist_over() {
        let s = sim();
        s.play(PlayRequest { repeat: Some(true), ..PlayRequest::of("spotify:playlist:recharge") }).await.unwrap();
        tokio::time::advance(Duration::from_secs(125)).await;
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t4");
        assert!(s.is_playing());
    }

    #[tokio::test(start_paused = true)]
    async fn a_song_of_a_playlist_starts_there_and_the_playlist_goes_on() {
        let s = sim();
        let song = |uri: &str, after| PlayRequest {
            uri: uri.into(),
            context: Some("spotify:playlist:focus".into()),
            after,
            ..Default::default()
        };
        s.play(song("spotify:track:t2", false)).await.unwrap();
        assert_eq!((s.current_uri().unwrap().as_str(), s.position_ms()), ("spotify:track:t2", 0));
        tokio::time::advance(Duration::from_secs(201)).await;
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t3");
        assert_eq!(s.context_uri().as_deref(), Some("spotify:playlist:focus"));
        // The song after one: the next of the playlist, from its start.
        s.play(song("spotify:track:t1", true)).await.unwrap();
        assert_eq!((s.current_uri().unwrap().as_str(), s.position_ms()), ("spotify:track:t2", 0));
        // After the last song there is nothing, unless the playlist repeats.
        s.play(song("spotify:track:t3", true)).await.unwrap();
        assert!(!s.is_playing());
        s.play(PlayRequest { repeat: Some(true), ..song("spotify:track:t3", true) }).await.unwrap();
        assert_eq!(s.current_uri().unwrap(), "spotify:track:t1");
        assert_eq!(
            s.log()[..2],
            [
                "play spotify:track:t2 in spotify:playlist:focus",
                "play spotify:track:t1 in spotify:playlist:focus, then next",
            ]
        );
        assert!(s.play(PlayRequest::of("spotify:playlist:nothing")).await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_app_says_nothing_and_does_nothing() {
        let s = sim();
        s.play(PlayRequest::of("spotify:playlist:focus")).await.unwrap();
        s.quit();
        assert_eq!(s.state().await, Ok(None));
        assert_eq!(s.pause().await, Err(SpotifyError::NotRunning));
        assert_eq!(s.play(PlayRequest::of("spotify:playlist:focus")).await, Err(SpotifyError::NotRunning));
        // Started again, it is open a moment later, and holds what it had.
        s.open_in(3_000);
        assert_eq!(s.state().await, Ok(None));
        tokio::time::advance(Duration::from_secs(3)).await;
        let pb = s.state().await.unwrap().unwrap();
        assert!(!pb.is_playing && pb.item.is_some());
        // Open, and not allowed to be controlled.
        s.allow(false);
        assert_eq!(s.state().await, Err(SpotifyError::NotAllowed));
        assert_eq!(s.resume().await, Err(SpotifyError::NotAllowed));
    }

    #[tokio::test(start_paused = true)]
    async fn the_demo_catalog_is_the_same_every_time() {
        let a = Sim::new(Clock::virtual_at(0, 1.0), 42);
        let b = Sim::new(Clock::virtual_at(0, 1.0), 42);
        assert_eq!(a.shelf(), b.shelf());
        let shelf = a.shelf();
        assert_eq!(shelf.len(), 18);
        assert_eq!((shelf[0].name.as_str(), shelf[1].name.as_str()), ("Liked Songs", "Iron Hours"));
        assert_eq!(a.describe("spotify:artist:simar0").unwrap().name, "Anvil Choir");
        assert_eq!(a.describe("spotify:playlist:nothing"), None);
        // Everything on the shelf plays, Liked Songs by what Spotify calls them.
        for source in shelf {
            a.play(PlayRequest::of(source.plays().unwrap())).await.unwrap();
            assert!(a.is_playing(), "{}", source.name);
        }
    }
}
