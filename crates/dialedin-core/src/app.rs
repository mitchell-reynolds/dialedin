//! The application facade.
//!
//! Everything a UI can do goes through `App::rpc(method, params)` and
//! everything it needs to know arrives as an `AppEvent`. The desktop shell and
//! the browser dev server are both thin adapters over these two things, which
//! keeps the platform code tiny and lets the whole app be tested headless.

use crate::clock::Clock;
use crate::engine::{self, Command, EngineError, EngineEvent, EngineHandle, Snapshot};
use crate::model::*;
use crate::spotify::auth::{self, TokenSource, Tokens};
use crate::spotify::http::HttpSpotify;
use crate::spotify::link::{self, Link, Meta};
use crate::spotify::sim::Sim;
use crate::spotify::{AlbumRef, Device, RepeatMode, SpotifyApi, SpotifyError, UserProfile, device_here, plain_name};
use crate::store::{self, Store};
use crate::timeline;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{RwLock, broadcast};
use tokio::task::JoinHandle;

/// Tells what a Spotify link is called, and gives its cover.
pub type Describe = Arc<dyn Fn(&Link) -> Option<Meta> + Send + Sync>;

pub struct AppOptions {
    pub data_dir: PathBuf,
    /// Opens a URL in the person's browser (for the Spotify sign-in).
    pub open_url: Arc<dyn Fn(&str) + Send + Sync>,
    /// Starts the Spotify app in the background and tells how that went.
    pub launch_spotify: Arc<dyn Fn() -> Launch + Send + Sync>,
    /// What this computer is called (see `computer_names`). Spotify lists the
    /// computer's own Spotify app under that name.
    pub computer_names: Vec<String>,
    /// Tells what a pasted Spotify link is called. `None` asks Spotify.
    pub describe: Option<Describe>,
    pub platform: String,
}

/// How starting the Spotify app on this computer went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    /// It was open already.
    Running,
    /// It is starting.
    Started,
    /// It is not installed, or it would not start.
    Missing,
}

/// How long the Spotify app gets to show up among the devices: after a cold
/// start, and when it was open all along (then it is listed already, or it is
/// signed out and never will be).
const APP_START_SECS: u32 = 25;
const APP_OPEN_SECS: u32 = 5;
/// How long Spotify gets to say what a pasted link is called.
const DESCRIBE_SECS: u64 = 6;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    Status {
        status: Box<Status>,
    },
    Snapshot {
        snapshot: Arc<Snapshot>,
    },
    /// The engine's own events reach the window as the engine writes them.
    #[serde(untagged)]
    Engine(EngineEvent),
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Status {
    /// "restoring" (the saved sign-in, at launch), "disconnected",
    /// "connecting" or "connected".
    pub connection: &'static str,
    pub demo: bool,
    pub user: Option<UserProfile>,
    pub client_id: Option<String>,
    pub redirect_uri: String,
    /// While connecting: the sign-in URL, in case the browser did not open.
    pub auth_url: Option<String>,
    pub auth_error: Option<String>,
    pub settings: Settings,
    pub version: &'static str,
    pub platform: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct RpcError {
    pub code: String,
    pub message: String,
}

impl RpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        RpcError { code: code.into(), message: message.into() }
    }
    fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }
}

impl From<SpotifyError> for RpcError {
    fn from(e: SpotifyError) -> Self {
        let code = match &e {
            SpotifyError::Unauthorized => "unauthorized",
            SpotifyError::PremiumRequired => "premium",
            SpotifyError::NoDevice => "no_device",
            SpotifyError::RateLimited(_) => "rate_limited",
            SpotifyError::NotFound => "not_found",
            SpotifyError::Forbidden(_) => "forbidden",
            SpotifyError::Network(_) => "network",
            SpotifyError::Api { .. } => "error",
        };
        RpcError::new(code, e.to_string())
    }
}

impl From<EngineError> for RpcError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Spotify(s) => s.into(),
            EngineError::Locked(m) => RpcError::new("locked", m),
            EngineError::Invalid(m) => RpcError::new("invalid", m),
            EngineError::Gone => RpcError::new("not_connected", "dialedin is not connected to Spotify."),
        }
    }
}

type Rpc = Result<Value, RpcError>;

struct Conn {
    api: Arc<dyn SpotifyApi>,
    engine: EngineHandle,
    user: UserProfile,
    /// The simulated Spotify, in demo mode.
    sim: Option<Arc<Sim>>,
    clock: Clock,
    tasks: Vec<JoinHandle<()>>,
}

struct Pending {
    url: String,
    task: JoinHandle<()>,
}

struct Inner {
    opts: AppOptions,
    store: Mutex<Store>,
    conn: RwLock<Option<Conn>>,
    events: broadcast::Sender<AppEvent>,
    login: Mutex<Option<Pending>>,
    auth_error: Mutex<Option<String>>,
    /// While `boot` tries the saved sign-in.
    restoring: AtomicBool,
    /// The name of this computer's Spotify app, where it was seen to go by
    /// another name than the computer does.
    app_name: Mutex<Option<String>>,
    http: reqwest::Client,
    /// In tests, the Spotify that saved tokens reach in place of the real one.
    #[cfg(test)]
    saved_spotify: Mutex<Option<Arc<dyn SpotifyApi>>>,
}

#[derive(Clone)]
pub struct App(Arc<Inner>);

fn arg<T: DeserializeOwned>(p: &Value, key: &str) -> Result<T, RpcError> {
    serde_json::from_value(p.get(key).cloned().unwrap_or(Value::Null))
        .map_err(|e| RpcError::invalid(format!("Bad parameter \"{key}\": {e}")))
}

fn ok<T: Serialize>(v: T) -> Rpc {
    serde_json::to_value(v).map_err(|e| RpcError::new("error", e.to_string()))
}

/// How many pomos, and how many schedules, can be saved.
const MAX_SAVED: usize = 10;
/// How many playlists, albums and artists can be kept by their links.
const MAX_MUSIC: usize = 100;

/// Save `item` over the one with its id, or at the top of the list if it is new.
fn keep<T>(list: &mut Vec<T>, item: T, id: impl Fn(&T) -> &str, what: &str) -> Result<(), RpcError> {
    match list.iter().position(|x| id(x) == id(&item)) {
        Some(i) => list[i] = item,
        None if list.len() < MAX_SAVED => list.insert(0, item),
        None => {
            return Err(RpcError::invalid(format!("You can keep up to {MAX_SAVED} {what}. Delete one to make room.")));
        }
    }
    Ok(())
}

/// A schedule names only pomos that exist.
fn known(schedule: &mut Schedule, pomos: &[Pomo]) {
    schedule.pomos.retain(|id| pomos.iter().any(|p| p.id == *id));
}

/// Where a list is asked from: its start, when the window names no offset.
fn offset(p: &Value) -> Result<u32, RpcError> {
    Ok(arg::<Option<u32>>(p, "offset")?.unwrap_or(0))
}

impl App {
    pub fn new(opts: AppOptions) -> App {
        let store = Store::load(&opts.data_dir, false);
        let (events, _) = broadcast::channel(256);
        let http = reqwest::Client::builder()
            .user_agent(concat!("dialedin/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        App(Arc::new(Inner {
            opts,
            store: Mutex::new(store),
            conn: RwLock::new(None),
            events,
            login: Mutex::new(None),
            auth_error: Mutex::new(None),
            restoring: AtomicBool::new(false),
            app_name: Mutex::new(None),
            http,
            #[cfg(test)]
            saved_spotify: Mutex::new(None),
        }))
    }

    /// Reconnect with saved tokens, if there are any. Call once at startup.
    pub async fn boot(&self) {
        self.0.restoring.store(true, Ordering::Relaxed);
        self.emit_status().await;
        let _ = self.restore().await;
        self.0.restoring.store(false, Ordering::Relaxed);
        self.emit_status().await;
    }

    /// Connect with the saved tokens. False when there are none, or Spotify
    /// says they no longer work: then they are forgotten. Any other failure
    /// keeps them and says why on the Connect screen.
    async fn restore(&self) -> Result<bool, RpcError> {
        let Some(tokens) = store::load_tokens(&self.0.opts.data_dir) else {
            return Ok(false);
        };
        match self.connect_real(tokens).await {
            Ok(()) => Ok(true),
            Err(e) => {
                tracing::warn!("saved Spotify session could not be restored: {}", e.message);
                if e.code == "unauthorized" {
                    store::clear_tokens(&self.0.opts.data_dir);
                    return Ok(false);
                }
                *self.0.auth_error.lock().unwrap() = Some(e.message.clone());
                Err(e)
            }
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.0.events.subscribe()
    }

    pub async fn status(&self) -> Status {
        let (client_id, port, settings) = {
            let s = self.0.store.lock().unwrap();
            (s.data.client_id.clone(), s.data.redirect_port, s.data.settings.clone())
        };
        let auth_url = self.0.login.lock().unwrap().as_ref().map(|p| p.url.clone());
        let conn = self.0.conn.read().await;
        Status {
            connection: match (&*conn, &auth_url) {
                (Some(_), _) => "connected",
                (None, Some(_)) => "connecting",
                _ if self.0.restoring.load(Ordering::Relaxed) => "restoring",
                _ => "disconnected",
            },
            demo: conn.as_ref().is_some_and(|c| c.sim.is_some()),
            user: conn.as_ref().map(|c| c.user.clone()),
            client_id,
            redirect_uri: auth::redirect_uri(port),
            auth_url,
            auth_error: self.0.auth_error.lock().unwrap().clone(),
            settings,
            version: env!("CARGO_PKG_VERSION"),
            platform: self.0.opts.platform.clone(),
        }
    }

    async fn emit_status(&self) {
        let status = self.status().await;
        let _ = self.0.events.send(AppEvent::Status { status: Box::new(status) });
    }

    // ---- Connections ----

    async fn install(&self, api: Arc<dyn SpotifyApi>, clock: Clock, user: UserProfile, sim: Option<Arc<Sim>>) {
        // The data follows the connection: the demo's own with the demo, never across.
        self.use_data(sim.is_some());
        let settings = self.0.store.lock().unwrap().data.settings.clone();
        let engine = engine::spawn(api.clone(), clock.clone(), settings);
        let _ = engine.send(Command::Here(self.names_here(sim.is_some()))).await;
        let mut tasks = Vec::new();

        let mut watch = engine.watch();
        let events = self.0.events.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                let snapshot = watch.borrow_and_update().clone();
                let _ = events.send(AppEvent::Snapshot { snapshot });
                if watch.changed().await.is_err() {
                    break;
                }
            }
        }));

        let mut sub = engine.subscribe();
        let events = self.0.events.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                let e = match sub.recv().await {
                    Ok(e) => e,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                let _ = events.send(AppEvent::Engine(e));
            }
        }));

        let old = self.0.conn.write().await.replace(Conn { api, engine, user, sim, clock, tasks });
        if let Some(old) = old {
            for t in old.tasks {
                t.abort();
            }
        }
        *self.0.auth_error.lock().unwrap() = None;
        self.emit_status().await;
    }

    async fn disconnect(&self) {
        if let Some(old) = self.0.conn.write().await.take() {
            for t in old.tasks {
                t.abort();
            }
        }
    }

    /// What is made in the demo plays music that only the demo has, so it is
    /// kept apart from the person's own. Settings and the Client ID are the
    /// same in both.
    fn use_data(&self, demo: bool) {
        let mut store = self.0.store.lock().unwrap();
        if store.is_demo() != demo {
            *store = Store::load(&self.0.opts.data_dir, demo);
        }
    }

    async fn connect_real(&self, tokens: Tokens) -> Result<(), RpcError> {
        let client_id = self.0.store.lock().unwrap().data.client_id.clone();
        let client_id = client_id.ok_or_else(|| RpcError::invalid("Add your Spotify Client ID first."))?;
        let dir = self.0.opts.data_dir.clone();
        let source = Arc::new(TokenSource::new(client_id, self.0.http.clone(), tokens, move |t| {
            if let Err(e) = store::renew_tokens(&dir, t) {
                tracing::warn!("could not save Spotify tokens: {e}");
            }
        }));
        let api: Arc<dyn SpotifyApi> = Arc::new(HttpSpotify::new(self.0.http.clone(), source));
        #[cfg(test)]
        let api = self.0.saved_spotify.lock().unwrap().clone().unwrap_or(api);
        let user = api.me().await?;
        self.install(api, Clock::wall(), user, None).await;
        Ok(())
    }

    async fn start_login(&self) -> Rpc {
        let (client_id, port) = {
            let s = self.0.store.lock().unwrap();
            (s.data.client_id.clone(), s.data.redirect_port)
        };
        let client_id = client_id.ok_or_else(|| RpcError::invalid("Add your Spotify Client ID first."))?;
        self.cancel_login();
        let login = auth::begin_login(&client_id, port).await.map_err(|e| RpcError::new("auth", e.to_string()))?;
        let url = login.url.clone();
        (self.0.opts.open_url)(&url);
        let app = self.clone();
        let http = self.0.http.clone();
        let task = tokio::spawn(async move {
            let result = login.finish(&http, Duration::from_secs(300), crate::clock::wall_ms()).await;
            app.0.login.lock().unwrap().take();
            match result {
                Ok(tokens) => {
                    if let Err(e) = store::save_tokens(&app.0.opts.data_dir, &tokens) {
                        tracing::warn!("could not save Spotify tokens: {e}");
                    }
                    if let Err(e) = app.connect_real(tokens).await {
                        *app.0.auth_error.lock().unwrap() = Some(e.message);
                        app.emit_status().await;
                    }
                }
                Err(e) => {
                    *app.0.auth_error.lock().unwrap() = Some(e.to_string());
                    app.emit_status().await;
                }
            }
        });
        *self.0.login.lock().unwrap() = Some(Pending { url: url.clone(), task });
        *self.0.auth_error.lock().unwrap() = None;
        self.emit_status().await;
        Ok(json!({ "url": url }))
    }

    fn cancel_login(&self) {
        if let Some(p) = self.0.login.lock().unwrap().take() {
            p.task.abort();
        }
    }

    /// Run against the simulated Spotify at `rate` times real speed.
    pub async fn start_demo(&self, rate: f64) {
        self.cancel_login();
        let clock = Clock::virtual_now(rate.clamp(1.0, 600.0));
        let sim = Arc::new(Sim::new(clock.clone(), 2026));
        let user = sim.me().await.expect("simulated profile");
        self.install(sim.clone(), clock, user, Some(sim)).await;
    }

    /// The names this computer's own Spotify app can be listed under.
    fn names_here(&self, demo: bool) -> Vec<String> {
        if demo {
            return vec![Sim::COMPUTER.to_string()];
        }
        let learned = self.0.app_name.lock().unwrap().clone();
        self.0.opts.computer_names.iter().cloned().chain(learned).collect()
    }

    /// Start the Spotify app on this computer: in demo mode, the simulated one.
    async fn launch(&self) -> Launch {
        let sim = self.0.conn.read().await.as_ref().and_then(|c| Some((c.sim.clone()?, c.clock.rate())));
        if let Some((sim, rate)) = sim {
            if sim.app_is_open() {
                return Launch::Running;
            }
            // A second and a half of real time, however fast the demo runs.
            sim.open_app_in((1_500.0 * rate) as i64);
            return Launch::Started;
        }
        let start = self.0.opts.launch_spotify.clone();
        tokio::task::spawn_blocking(move || start()).await.unwrap_or(Launch::Missing)
    }

    async fn conn(&self) -> Result<(Arc<dyn SpotifyApi>, EngineHandle, Clock), RpcError> {
        let c = self.0.conn.read().await;
        let c = c.as_ref().ok_or_else(|| RpcError::new("not_connected", "Connect to Spotify first."))?;
        Ok((c.api.clone(), c.engine.clone(), c.clock.clone()))
    }

    fn save(&self) -> Result<(), RpcError> {
        self.0.store.lock().unwrap().save().map_err(|e| RpcError::new("error", format!("Could not save: {e}")))
    }

    // ---- Music added by link ----

    /// Add the playlist, album or artist a pasted link leads to. Spotify's
    /// own playlists are in nobody's library and in no search: their link is
    /// the one way to them.
    async fn add_music(&self, text: &str) -> Rpc {
        let link = link::parse(text).map_err(RpcError::invalid)?;
        let sim = self.0.conn.read().await.as_ref().and_then(|c| c.sim.clone());
        let meta = match (&sim, &self.0.opts.describe) {
            (Some(sim), _) => Some(
                sim.describe(&link)
                    .ok_or_else(|| RpcError::invalid("The demo plays its own music. Leave the demo to add yours."))?,
            ),
            (None, Some(describe)) => describe(&link),
            (None, None) => {
                let ask = link::describe(&self.0.http, &link);
                tokio::time::timeout(Duration::from_secs(DESCRIBE_SECS), ask).await.ok().flatten()
            }
        };
        let mut source = link.plain_source();
        let named = meta.is_some();
        if let Some(meta) = meta {
            source.name = meta.name;
            source.image_url = meta.image_url;
        }
        {
            let data = &mut self.0.store.lock().unwrap().data;
            match data.music.iter().position(|m| m.uri == source.uri) {
                // Added before: it moves to the front, and keeps its name if
                // Spotify did not tell one this time.
                Some(i) => {
                    let old = data.music.remove(i);
                    if !named {
                        source = old;
                    }
                }
                None if data.music.len() >= MAX_MUSIC => {
                    return Err(RpcError::invalid(format!(
                        "You can keep up to {MAX_MUSIC} links. Remove one to make room."
                    )));
                }
                None => {}
            }
            data.music.insert(0, source.clone());
            // Pomos that play it show its name and cover as they are now.
            if named {
                let sides = data.pomos.iter_mut().flat_map(|p| [&mut p.focus, &mut p.recharge]);
                for mine in sides.filter_map(|side| side.source.as_mut()).filter(|mine| mine.uri == source.uri) {
                    *mine = source.clone();
                }
            }
        }
        self.save()?;
        ok(json!({ "source": source, "named": named }))
    }

    // ---- The command surface ----

    pub async fn rpc(&self, method: &str, p: Value) -> Rpc {
        match method {
            "app.status" => ok(self.status().await),
            "app.snapshot" => ok(self.0.conn.read().await.as_ref().map(|c| c.engine.snapshot())),
            "app.open" => {
                // Only a few known sites can be opened from the UI.
                const ALLOWED: &[&str] = &[
                    "https://developer.spotify.com/",
                    "https://open.spotify.com/",
                    "https://www.spotify.com/",
                    "https://github.com/",
                    "https://en.wikipedia.org/",
                    "https://www.paulgraham.com/",
                ];
                let url: String = arg(&p, "url")?;
                if !ALLOWED.iter().any(|a| url.starts_with(a)) {
                    return Err(RpcError::invalid("That link cannot be opened from dialedin."));
                }
                (self.0.opts.open_url)(&url);
                ok(())
            }
            "app.test_bell" => {
                let _ = self.0.events.send(AppEvent::Engine(EngineEvent::Bell));
                ok(())
            }
            "app.visible" => {
                if let Ok((_, engine, _)) = self.conn().await {
                    engine.send(Command::SetVisible(arg(&p, "visible")?)).await?;
                }
                ok(())
            }

            "auth.set_client_id" => {
                let id: String = arg(&p, "client_id")?;
                let id = id.trim().to_string();
                if id.len() < 16 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return Err(RpcError::invalid(
                        "That does not look like a Spotify Client ID (32 letters and digits).",
                    ));
                }
                self.0.store.lock().unwrap().data.client_id = Some(id);
                self.save()?;
                self.emit_status().await;
                ok(())
            }
            // A saved sign-in that only the network kept out is tried again. The
            // browser opens when there is none, or Spotify itself turned it down.
            "auth.connect" => match self.restore().await {
                Ok(true) => ok(()),
                Err(e) if e.code == "network" => {
                    self.emit_status().await;
                    Err(e)
                }
                _ => self.start_login().await,
            },
            "auth.cancel" => {
                self.cancel_login();
                self.emit_status().await;
                ok(())
            }
            "auth.logout" => {
                self.cancel_login();
                let was_demo = self.0.conn.read().await.as_ref().is_some_and(|c| c.sim.is_some());
                self.disconnect().await;
                self.use_data(false);
                if !was_demo {
                    store::clear_tokens(&self.0.opts.data_dir);
                }
                self.emit_status().await;
                ok(())
            }
            "demo.start" => {
                let rate: Option<f64> = arg(&p, "rate")?;
                self.start_demo(rate.unwrap_or(1.0)).await;
                ok(())
            }
            // Demo only: put the simulated Spotify in a state worth looking at.
            "demo.scene" => {
                let sim = self.0.conn.read().await.as_ref().and_then(|c| c.sim.clone());
                let sim = sim.ok_or_else(|| RpcError::invalid("Scenes are for demo mode."))?;
                match arg::<String>(&p, "name")?.as_str() {
                    // The music is on the speaker and the Spotify app on this Mac is closed.
                    "speaker" => {
                        sim.transfer("sim-speaker", true).await?;
                        sim.close_app();
                        self.engine(Command::Refresh).await
                    }
                    // Somebody opens the Spotify app on this Mac. Nothing tells dialedin.
                    "app_opened" => {
                        sim.open_app_in(0);
                        ok(())
                    }
                    other => Err(RpcError::invalid(format!("Unknown scene \"{other}\"."))),
                }
            }
            "spotify.launch" => {
                if self.launch().await == Launch::Missing {
                    return Err(no_app());
                }
                if let Ok((_, engine, _)) = self.conn().await {
                    tokio::spawn(async move {
                        for _ in 0..4 {
                            tokio::time::sleep(Duration::from_millis(1500)).await;
                            let _ = engine.send(Command::Refresh).await;
                        }
                    });
                }
                ok(())
            }

            "library.playlists" => ok(self.conn().await?.0.my_playlists(offset(&p)?).await?),
            "library.albums" => ok(self.conn().await?.0.saved_albums(offset(&p)?).await?),
            "library.artists" => ok(self.conn().await?.0.followed_artists(arg(&p, "after")?).await?),
            "library.liked" => ok(self.conn().await?.0.liked_tracks(offset(&p)?).await?),
            "catalog.playlist" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                let playlist = api.playlist(&id).await?;
                // Spotify shares the contents only for playlists the user owns
                // or collaborates on. Others can still be played.
                let tracks = match api.playlist_tracks(&id, 0).await {
                    Ok(t) => Some(t),
                    Err(SpotifyError::Forbidden(_) | SpotifyError::NotFound) => None,
                    Err(e) => return Err(e.into()),
                };
                ok(json!({ "playlist": playlist, "tracks": tracks }))
            }
            "catalog.playlist_tracks" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                ok(api.playlist_tracks(&id, offset(&p)?).await?)
            }
            "catalog.album" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                let from = offset(&p)?;
                let album = api.album(&id).await?;
                let mut tracks = api.album_tracks(&id, from).await?;
                for t in &mut tracks.items {
                    if t.image_url.is_none() {
                        t.image_url = album.image_url.clone();
                    }
                    if t.album.is_none() {
                        t.album = Some(AlbumRef { id: album.id.clone(), name: album.name.clone() });
                    }
                }
                ok(json!({ "album": album, "tracks": tracks }))
            }
            "catalog.artist" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                let artist = api.artist(&id).await?;
                let mut albums = api.artist_albums(&id, 0).await?;
                while albums.items.len() < 50
                    && let Some(next) = albums.next.as_deref().and_then(|n| n.parse().ok())
                {
                    let more = api.artist_albums(&id, next).await?;
                    albums.items.extend(more.items);
                    albums.next = more.next;
                }
                ok(json!({ "artist": artist, "albums": albums }))
            }
            // What a context is called, for music that was not started here.
            "catalog.name" => {
                let (api, ..) = self.conn().await?;
                let uri: String = arg(&p, "uri")?;
                ok(match uri.split(':').collect::<Vec<_>>()[..] {
                    ["spotify", "playlist", id] => Some(api.playlist(id).await?.name),
                    ["spotify", "album", id] => Some(api.album(id).await?.name),
                    ["spotify", "artist", id] => Some(api.artist(id).await?.name),
                    _ => None,
                })
            }
            "catalog.search" => {
                let (api, ..) = self.conn().await?;
                let q: String = arg(&p, "q")?;
                let from = offset(&p)?;
                if q.trim().is_empty() {
                    return ok(crate::spotify::SearchResults::default());
                }
                ok(api.search(q.trim(), from).await?)
            }

            "music.list" => ok(self.0.store.lock().unwrap().data.music.clone()),
            "music.add" => self.add_music(&arg::<String>(&p, "link")?).await,
            "music.remove" => {
                let uri: String = arg(&p, "uri")?;
                self.0.store.lock().unwrap().data.music.retain(|m| m.uri != uri);
                self.save()?;
                ok(())
            }

            "player.play" => {
                let cmd = Command::PlaySource {
                    source: arg(&p, "source")?,
                    order: arg(&p, "order")?,
                    track_uri: arg(&p, "track_uri")?,
                };
                self.engine_waking_spotify(cmd).await
            }
            "player.pause" => self.engine(Command::Pause).await,
            "player.resume" => self.engine_waking_spotify(Command::Resume).await,
            "player.next" => self.engine(Command::Next).await,
            "player.previous" => self.engine(Command::Previous).await,
            "player.seek" => self.engine(Command::Seek(arg(&p, "ms")?)).await,
            "player.volume" => self.engine(Command::Volume(arg(&p, "percent")?)).await,
            "player.shuffle" => self.engine(Command::Shuffle(arg(&p, "on")?)).await,
            "player.repeat" => self.engine(Command::Repeat(arg::<RepeatMode>(&p, "mode")?)).await,
            "player.transfer" => self.engine(Command::Transfer(arg(&p, "device_id")?)).await,
            "player.transfer_here" => self.play_here().await,
            "player.devices" => self.engine(Command::Devices).await,
            "player.queue" => self.engine(Command::QueueAdd(arg(&p, "uri")?)).await,
            "player.refresh" => self.engine(Command::Refresh).await,

            "pomos.list" => ok(self.0.store.lock().unwrap().data.pomos.clone()),
            "pomos.save" => {
                let mut pomo: Pomo = arg(&p, "pomo")?;
                if pomo.name.trim().is_empty() {
                    return Err(RpcError::invalid("Give the pomo a name."));
                }
                if pomo.focus.source.as_ref().is_some_and(Source::is_silence) {
                    return Err(RpcError::invalid("A Focus Block needs music."));
                }
                if pomo.id.is_empty() {
                    pomo.id = crate::util::new_id("pomo");
                }
                keep(&mut self.0.store.lock().unwrap().data.pomos, pomo.clone(), |x| &x.id, "pomos")?;
                self.save()?;
                ok(pomo)
            }
            "pomos.delete" => {
                let id: String = arg(&p, "id")?;
                {
                    let data = &mut self.0.store.lock().unwrap().data;
                    data.pomos.retain(|x| x.id != id);
                    for schedule in data.schedules.iter_mut().chain([&mut data.draft]) {
                        schedule.pomos.retain(|x| *x != id);
                    }
                }
                self.save()?;
                ok(())
            }
            "schedules.list" => ok(self.0.store.lock().unwrap().data.schedules.clone()),
            "schedules.save" => {
                let mut schedule: Schedule = arg(&p, "schedule")?;
                if schedule.name.trim().is_empty() {
                    return Err(RpcError::invalid("Give the schedule a name."));
                }
                if schedule.ends_at.as_deref().is_some_and(|t| !is_clock_time(t)) {
                    return Err(RpcError::invalid("Use 24-hour time, like 17:00."));
                }
                if schedule.id.is_empty() {
                    schedule.id = crate::util::new_id("schedule");
                }
                {
                    let data = &mut self.0.store.lock().unwrap().data;
                    known(&mut schedule, &data.pomos);
                    keep(&mut data.schedules, schedule.clone(), |x| &x.id, "schedules")?;
                }
                self.save()?;
                ok(schedule)
            }
            "schedules.delete" => {
                let id: String = arg(&p, "id")?;
                self.0.store.lock().unwrap().data.schedules.retain(|x| x.id != id);
                self.save()?;
                ok(())
            }
            "draft.get" => ok(self.0.store.lock().unwrap().data.draft.clone()),
            "draft.set" => {
                let mut draft: Schedule = arg(&p, "draft")?;
                {
                    let data = &mut self.0.store.lock().unwrap().data;
                    known(&mut draft, &data.pomos);
                    data.draft = draft;
                }
                self.save()?;
                ok(())
            }

            "session.preview" => {
                let plan: SessionPlan = arg(&p, "plan")?;
                let now = match self.conn().await {
                    Ok((_, _, clock)) => clock.now_ms(),
                    Err(_) => crate::clock::wall_ms(),
                };
                ok(timeline::preview(&plan, now))
            }
            "session.start" => self.engine_waking_spotify(Command::Start(arg(&p, "plan")?)).await,
            "session.append" => self.engine(Command::Append(arg(&p, "pomos")?)).await,
            "session.move" => self.engine(Command::MovePomo { entry: arg(&p, "entry")?, to: arg(&p, "to")? }).await,
            "session.remove" => self.engine(Command::RemovePomo(arg(&p, "entry")?)).await,
            "session.stop" => self.engine(Command::Stop).await,
            "session.skip" => self.engine(Command::SkipPhase).await,
            "session.extend" => self.engine(Command::Extend(arg(&p, "ms")?)).await,
            "session.dismiss" => self.engine(Command::Dismiss).await,
            "session.set_source" => {
                let cmd = Command::SetSource {
                    index: arg(&p, "index")?,
                    source: arg(&p, "source")?,
                    order: arg(&p, "order")?,
                };
                self.engine(cmd).await
            }

            "settings.set" => {
                let settings: Settings = arg(&p, "settings")?;
                self.0.store.lock().unwrap().data.settings = settings.clone();
                self.save()?;
                if let Ok((_, engine, _)) = self.conn().await {
                    engine.send(Command::UpdateSettings(settings)).await?;
                }
                self.emit_status().await;
                ok(())
            }

            other => Err(RpcError::new("unknown_method", format!("Unknown method \"{other}\"."))),
        }
    }

    async fn engine(&self, cmd: Command) -> Rpc {
        let (_, engine, _) = self.conn().await?;
        engine.send(cmd).await?;
        ok(())
    }

    /// Like `engine`, for commands that start playback. If no Spotify device
    /// is awake, open the Spotify app in the background, wait for it to show
    /// up, and try once more.
    async fn engine_waking_spotify(&self, cmd: Command) -> Rpc {
        let (api, engine, _) = self.conn().await?;
        let auto = self.0.store.lock().unwrap().data.settings.launch_spotify;
        match engine.send(cmd.clone()).await {
            Err(EngineError::Spotify(SpotifyError::NoDevice)) if auto => {
                if self.launch().await == Launch::Missing {
                    return Err(SpotifyError::NoDevice.into());
                }
                for _ in 0..12 {
                    tokio::time::sleep(Duration::from_millis(1000)).await;
                    if api.devices().await.is_ok_and(|d| !d.is_empty()) {
                        break;
                    }
                }
                engine.send(cmd).await?;
                ok(())
            }
            other => {
                other?;
                ok(())
            }
        }
    }

    /// Move the music to this computer. If its Spotify app is closed, the app
    /// is started in the background first, and the move waits until it shows
    /// up among the devices.
    async fn play_here(&self) -> Rpc {
        let (api, engine, _) = self.conn().await?;
        let demo = self.0.conn.read().await.as_ref().is_some_and(|c| c.sim.is_some());
        let names: Vec<String> = self.names_here(demo).iter().map(|n| plain_name(n)).collect();
        let before = api.devices().await?;
        let mut found = device_here(&before, &names).cloned();
        if found.is_none() {
            let launch = self.launch().await;
            let secs = match launch {
                Launch::Missing => return Err(no_app()),
                Launch::Started => APP_START_SECS,
                Launch::Running => APP_OPEN_SECS,
            };
            for _ in 0..secs {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let Ok(now) = api.devices().await else { continue };
                found = device_here(&now, &names).cloned();
                if found.is_none()
                    && let Some(app) = app_under_another_name(&before, &now, launch)
                {
                    *self.0.app_name.lock().unwrap() = Some(app.name.clone());
                    engine.send(Command::Here(self.names_here(demo))).await?;
                    found = Some(app);
                }
                if found.is_some() {
                    break;
                }
            }
            if found.is_none() {
                return Err(RpcError::new(
                    "no_device",
                    match launch {
                        Launch::Started => {
                            "Spotify was started on this computer but has not shown up as a device yet. \
                             Try again in a moment, or open Spotify and check that it is signed in."
                        }
                        _ => {
                            "Spotify is open on this computer but does not show up as a device. \
                             Check that it is signed in to the account dialedin uses."
                        }
                    },
                ));
            }
        }
        // The engine has to know the device before it is asked to move there.
        engine.send(Command::Devices).await?;
        engine.send(Command::Transfer(found.map(|d| d.id).unwrap_or_default())).await?;
        ok(())
    }
}

fn no_app() -> RpcError {
    RpcError::new(
        "no_spotify_app",
        "Spotify could not be started on this computer. Is the Spotify app installed? Another device works too.",
    )
}

/// "HH:MM" on a 24-hour clock.
fn is_clock_time(text: &str) -> bool {
    let number = |part: &str, max: u32| {
        (1..=2).contains(&part.len()) && part.parse::<u32>().is_ok_and(|n| n <= max) && !part.starts_with('+')
    };
    text.split_once(':').is_some_and(|(h, m)| number(h, 23) && m.len() == 2 && number(m, 59))
}

/// This computer's Spotify app when it is not listed under the computer's
/// name: the one computer that showed up after the app was started here, or
/// the only computer there is if the app was open all along.
fn app_under_another_name(before: &[Device], now: &[Device], launch: Launch) -> Option<Device> {
    let computers: Vec<&Device> = now.iter().filter(|d| d.is_computer() && !d.is_restricted).collect();
    let fresh: Vec<&Device> = computers.iter().copied().filter(|d| !before.iter().any(|b| b.id == d.id)).collect();
    let candidates = match launch {
        Launch::Started => fresh,
        Launch::Running => computers,
        Launch::Missing => Vec::new(),
    };
    match candidates[..] {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// Open a URL in the default browser.
pub fn open_in_browser(url: &str) {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    if let Err(e) = std::process::Command::new(opener).arg(url).spawn() {
        tracing::warn!("could not open the browser: {e}");
    }
}

/// Start the Spotify desktop app without bringing it to the front.
pub fn launch_spotify_app() -> Launch {
    use std::process::{Command, Stdio};
    if cfg!(target_os = "macos") {
        let quiet = |cmd: &mut Command| cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        // The app itself is the one process called exactly "Spotify".
        // An open Spotify is left exactly as it is.
        if quiet(Command::new("pgrep").args(["-x", "Spotify"])).is_ok_and(|s| s.success()) {
            return Launch::Running;
        }
        // -g: do not activate, -j: launch hidden. `open` fails when there is
        // no such app.
        return match quiet(Command::new("open").args(["-g", "-j", "-a", "Spotify"])) {
            Ok(status) if !status.success() => Launch::Missing,
            Ok(_) => Launch::Started,
            Err(e) => {
                tracing::warn!("could not start Spotify: {e}");
                Launch::Missing
            }
        };
    }
    match Command::new("spotify").spawn() {
        Ok(_) => Launch::Started,
        Err(e) => {
            tracing::warn!("could not start Spotify: {e}");
            Launch::Missing
        }
    }
}

/// What this computer is called. Spotify lists the computer's own Spotify app
/// among the devices under that name.
pub fn computer_names() -> Vec<String> {
    let ask = |program: &str, args: &[&str]| {
        let out = std::process::Command::new(program).args(args).output().ok()?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !name.is_empty()).then_some(name)
    };
    let mut names = Vec::new();
    if cfg!(target_os = "macos") {
        // The name in System Settings, and the one used on the network.
        names.extend(ask("scutil", &["--get", "ComputerName"]));
        names.extend(ask("scutil", &["--get", "LocalHostName"]));
    }
    names.extend(ask("hostname", &[]).map(|h| h.split('.').next().unwrap_or_default().to_string()));
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Spotify would say about a link, for one playlist it knows.
    fn described(link: &Link) -> Option<Meta> {
        (link.id == "37i9dQZF1DX8NTLI2TtZa6").then(|| Meta {
            name: "Deep Focus".into(),
            image_url: Some("https://image-cdn-ak.spotifycdn.com/image/ab67".into()),
        })
    }

    fn options(dir: &std::path::Path) -> AppOptions {
        AppOptions {
            data_dir: dir.to_path_buf(),
            open_url: Arc::new(|_| {}),
            launch_spotify: Arc::new(|| Launch::Started),
            computer_names: Vec::new(),
            describe: Some(Arc::new(described)),
            platform: "test".into(),
        }
    }

    fn app() -> (App, PathBuf) {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        (App::new(options(&dir)), dir)
    }

    #[test]
    fn an_ending_time_is_a_time_on_the_clock() {
        for time in ["00:00", "9:05", "15:30", "23:59"] {
            assert!(is_clock_time(time), "{time}");
        }
        for not in
            ["", "12", "24:00", "12:60", "12:5", "123:00", "12:30:00", "+1:30", "1:+5", "-1:00", " 9:05", "ab:cd"]
        {
            assert!(!is_clock_time(not), "{not}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn demo_session_over_rpc() {
        let (app, dir) = app();
        let st = app.rpc("app.status", json!({})).await.unwrap();
        assert_eq!(st["connection"], "disconnected");
        assert_eq!(st["redirect_uri"], "http://127.0.0.1:8888/callback");
        assert_eq!(app.rpc("library.playlists", json!({})).await.unwrap_err().code, "not_connected");

        let mut events = app.subscribe();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        let st = app.rpc("app.status", json!({})).await.unwrap();
        assert_eq!((st["connection"].as_str(), st["demo"].as_bool()), (Some("connected"), Some(true)));

        let lists = app.rpc("library.playlists", json!({})).await.unwrap();
        let focus = lists["items"][0].clone();
        let recharge = lists["items"][3].clone();
        assert_eq!(focus["name"], "Iron Hours");
        // A followed playlist has no readable tracks but still has a page.
        let followed = app.rpc("catalog.playlist", json!({ "id": lists["items"][5]["id"] })).await.unwrap();
        assert!(followed["tracks"].is_null());
        let owned = app.rpc("catalog.playlist", json!({ "id": focus["id"] })).await.unwrap();
        assert_eq!(owned["tracks"]["items"].as_array().unwrap().len(), 44);

        let source =
            |pl: &Value| json!({ "uri": pl["uri"], "kind": "playlist", "name": pl["name"], "total": pl["total"] });
        let pomo = app
            .rpc(
                "pomos.save",
                json!({ "pomo": { "id": "", "name": "Metal 45/15",
                    "focus": { "secs": 2700, "source": source(&focus), "order": "shuffle" },
                    "recharge": { "secs": 900, "source": source(&recharge), "order": "shuffle" } } }),
            )
            .await
            .unwrap();
        assert!(pomo["id"].as_str().unwrap().starts_with("pomo_"));
        let plan = json!({ "pomos": [pomo, pomo] });
        let preview = app.rpc("session.preview", json!({ "plan": plan })).await.unwrap();
        assert_eq!(preview["blocks"].as_array().unwrap().len(), 4);
        assert_eq!(preview["nominal_ms"], 7_200_000);

        app.rpc("session.start", json!({ "plan": plan })).await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!(snap["session"]["status"], "running");
        assert_eq!(snap["session"]["phases"][0]["kind"], "focus");
        assert_eq!(snap["playback"]["is_playing"], true);
        let err = app.rpc("player.play", json!({ "source": source(&recharge) })).await.unwrap_err();
        assert_eq!(err.code, "locked");

        // While a Focus Block runs, the pomos that follow stay as they are.
        let (running, later) = (&snap["session"]["phases"][0]["entry"], &snap["session"]["phases"][2]["entry"]);
        assert_eq!(app.rpc("session.move", json!({ "entry": later, "to": 0 })).await.unwrap_err().code, "locked");
        assert_eq!(app.rpc("session.remove", json!({ "entry": later })).await.unwrap_err().code, "locked");
        // In a Recharge Block the second pomo can move and go; the running one cannot.
        app.rpc("session.skip", json!({})).await.unwrap();
        app.rpc("session.move", json!({ "entry": later, "to": 0 })).await.unwrap();
        app.rpc("session.remove", json!({ "entry": later })).await.unwrap();
        assert_eq!(app.rpc("session.remove", json!({ "entry": running })).await.unwrap_err().code, "invalid");

        for (uri, name) in [
            (focus["uri"].as_str().unwrap(), json!("Iron Hours")),
            ("spotify:artist:simar0", json!("Anvil Choir")),
            ("spotify:user:someone:collection", Value::Null),
        ] {
            assert_eq!(app.rpc("catalog.name", json!({ "uri": uri })).await.unwrap(), name);
        }

        // Events reached subscribers.
        let mut kinds = std::collections::HashSet::new();
        while let Ok(e) = events.try_recv() {
            kinds.insert(serde_json::to_value(&e).unwrap()["type"].as_str().unwrap().to_string());
        }
        assert!(kinds.contains("status") && kinds.contains("snapshot") && kinds.contains("phase_changed"), "{kinds:?}");

        // What is made in the demo survives a restart, apart from the person's own.
        let again = App::new(options(&dir));
        assert_eq!(again.rpc("pomos.list", json!({})).await.unwrap().as_array().unwrap().len(), 0);
        again.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        assert_eq!(again.rpc("pomos.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
        again.rpc("auth.logout", json!({})).await.unwrap();
        assert_eq!(again.rpc("pomos.list", json!({})).await.unwrap().as_array().unwrap().len(), 0);
        assert_eq!(app.rpc("nope", json!({})).await.unwrap_err().code, "unknown_method");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn schedules_hold_pomos_by_id_and_ten_of_each_can_be_saved() {
        let (app, dir) = app();
        let pomo = |name: &str| json!({ "pomo": { "id": "", "name": name, "focus": { "secs": 1500 }, "recharge": { "secs": 300 } } });
        for i in 0..10 {
            app.rpc("pomos.save", pomo(&format!("p{i}"))).await.unwrap();
        }
        assert_eq!(app.rpc("pomos.save", pomo("one too many")).await.unwrap_err().code, "invalid");
        let pomos = app.rpc("pomos.list", json!({})).await.unwrap();
        assert_eq!(pomos.as_array().unwrap().len(), 10);
        assert_eq!(pomos[0]["name"], "p9", "the newest is on top");
        let mut edited = pomos[3].clone();
        edited["name"] = json!("Edited");
        app.rpc("pomos.save", json!({ "pomo": edited })).await.unwrap();
        assert_eq!(
            app.rpc("pomos.list", json!({})).await.unwrap()[3]["name"],
            "Edited",
            "a full list can still be edited"
        );

        let (a, b) = (pomos[0]["id"].clone(), pomos[1]["id"].clone());
        assert_eq!(
            app.rpc("schedules.save", json!({ "schedule": { "name": " " } })).await.unwrap_err().code,
            "invalid"
        );
        let monday =
            app.rpc("schedules.save", json!({ "schedule": { "name": "Monday", "pomos": [a, b, a] } })).await.unwrap();
        assert!(monday["id"].as_str().unwrap().starts_with("schedule_"));
        app.rpc("draft.set", json!({ "draft": monday })).await.unwrap();

        // A deleted pomo leaves every schedule, also the session being put together.
        app.rpc("pomos.delete", json!({ "id": a })).await.unwrap();
        assert_eq!(app.rpc("schedules.list", json!({})).await.unwrap()[0]["pomos"], json!([b]));
        assert_eq!(app.rpc("draft.get", json!({})).await.unwrap()["pomos"], json!([b]));

        for i in 1..10 {
            app.rpc("schedules.save", json!({ "schedule": { "name": format!("d{i}") } })).await.unwrap();
        }
        assert_eq!(
            app.rpc("schedules.save", json!({ "schedule": { "name": "Eleventh" } })).await.unwrap_err().code,
            "invalid"
        );
        app.rpc("schedules.delete", json!({ "id": monday["id"] })).await.unwrap();
        assert_eq!(app.rpc("schedules.list", json!({})).await.unwrap().as_array().unwrap().len(), 9);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn an_albums_later_songs_can_be_asked_for() {
        let (app, dir) = app();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        let id = app.rpc("library.albums", json!({})).await.unwrap()["items"][0]["id"].clone();
        let all = app.rpc("catalog.album", json!({ "id": id })).await.unwrap();
        let rest = app.rpc("catalog.album", json!({ "id": id, "offset": 1 })).await.unwrap();
        assert!(all["tracks"]["items"].as_array().unwrap().len() > 1);
        assert_eq!(rest["tracks"]["items"][0]["id"], all["tracks"]["items"][1]["id"]);
        assert_eq!(rest["tracks"]["items"][0]["album"]["id"], id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const DEEP_FOCUS: &str = "spotify:playlist:37i9dQZF1DX8NTLI2TtZa6";

    fn pomo_playing(focus: &Value, recharge: &Value) -> Value {
        json!({ "pomo": {
            "id": "",
            "name": "Linked",
            "focus": { "secs": 1500, "source": focus },
            "recharge": { "secs": 300, "source": recharge },
        } })
    }

    #[tokio::test]
    async fn music_is_added_by_pasting_a_link() {
        let (app, dir) = app();
        assert_eq!(app.rpc("music.list", json!({})).await.unwrap(), json!([]));

        let pasted = "Deep Focus https://open.spotify.com/playlist/37i9dQZF1DX8NTLI2TtZa6?si=xyz";
        let added = app.rpc("music.add", json!({ "link": pasted })).await.unwrap();
        assert_eq!(added["named"], true);
        let playlist = added["source"].clone();
        assert_eq!(playlist["uri"], DEEP_FOCUS);
        assert_eq!((playlist["kind"].as_str(), playlist["name"].as_str()), (Some("playlist"), Some("Deep Focus")));
        assert_eq!(playlist["image_url"], "https://image-cdn-ak.spotifycdn.com/image/ab67");

        // Spotify does not always say what a link is called. It plays all the same.
        let plain = app.rpc("music.add", json!({ "link": "spotify:album:unknown" })).await.unwrap();
        assert_eq!((plain["named"].as_bool(), plain["source"]["name"].as_str()), (Some(false), Some("Spotify album")));
        let shelf = app.rpc("music.list", json!({})).await.unwrap();
        let names: Vec<&str> = shelf.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Spotify album", "Deep Focus"], "the newest is first");

        // Added again, it is there once, in front.
        app.rpc("music.add", json!({ "link": DEEP_FOCUS })).await.unwrap();
        let shelf = app.rpc("music.list", json!({})).await.unwrap();
        assert_eq!(shelf.as_array().unwrap().len(), 2);
        assert_eq!(shelf[0]["uri"], DEEP_FOCUS);

        for (link, says) in [
            ("https://open.spotify.com/track/abc", "A block plays"),
            ("https://spotify.link/abc", "Short links"),
            ("https://example.com/playlist/abc", "not a Spotify link"),
            ("", "not a Spotify link"),
        ] {
            let err = app.rpc("music.add", json!({ "link": link })).await.unwrap_err();
            assert!(err.code == "invalid" && err.message.contains(says), "{link}: {}", err.message);
        }

        // Removed from the list, it stays in the pomos that play it.
        app.rpc("pomos.save", pomo_playing(&playlist, &json!(Source::silence()))).await.unwrap();
        app.rpc("music.remove", json!({ "uri": DEEP_FOCUS })).await.unwrap();
        assert_eq!(app.rpc("music.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
        let pomos = app.rpc("pomos.list", json!({})).await.unwrap();
        assert_eq!(pomos[0]["focus"]["source"]["name"], "Deep Focus");
        assert_eq!(pomos[0]["recharge"]["source"]["kind"], "silence");

        let err = app.rpc("pomos.save", pomo_playing(&json!(Source::silence()), &playlist)).await.unwrap_err();
        assert_eq!(err.message, "A Focus Block needs music.");

        // The list is kept.
        let again = App::new(options(&dir));
        assert_eq!(again.rpc("music.list", json!({})).await.unwrap()[0]["name"], "Spotify album");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_name_spotify_tells_later_reaches_the_pomos_that_play_it() {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        let offline = || App::new(AppOptions { describe: Some(Arc::new(|_| None)), ..options(&dir) });
        let plain = offline().rpc("music.add", json!({ "link": DEEP_FOCUS })).await.unwrap();
        assert_eq!(plain["source"]["name"], "Spotify playlist");
        offline().rpc("pomos.save", pomo_playing(&plain["source"], &plain["source"])).await.unwrap();

        let online = App::new(options(&dir));
        online.rpc("music.add", json!({ "link": DEEP_FOCUS })).await.unwrap();
        let pomos = online.rpc("pomos.list", json!({})).await.unwrap();
        assert_eq!(pomos[0]["focus"]["source"]["name"], "Deep Focus");
        assert_eq!(pomos[0]["recharge"]["source"]["image_url"], "https://image-cdn-ak.spotifycdn.com/image/ab67");

        // And a name that is known is not lost when Spotify cannot be asked.
        let kept = offline().rpc("music.add", json!({ "link": DEEP_FOCUS })).await.unwrap();
        assert_eq!((kept["named"].as_bool(), kept["source"]["name"].as_str()), (Some(false), Some("Deep Focus")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn the_demo_knows_its_own_spotify_made_playlist_by_its_link() {
        let (app, dir) = app();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        let lists = app.rpc("library.playlists", json!({})).await.unwrap();
        let in_library = |id: &str| lists["items"].as_array().unwrap().iter().any(|p| p["id"] == id);
        assert!(!in_library(Sim::SPOTIFYS_OWN), "Spotify's own playlists are in nobody's library");

        let link = format!("https://open.spotify.com/playlist/{}", Sim::SPOTIFYS_OWN);
        let added = app.rpc("music.add", json!({ "link": link })).await.unwrap();
        assert_eq!(
            (added["named"].as_bool(), added["source"]["name"].as_str()),
            (Some(true), Some("Still Water Focus"))
        );
        app.rpc("player.play", json!({ "source": added["source"] })).await.unwrap();
        tokio::time::sleep(Duration::from_secs(3)).await;
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!(snap["playback"]["context_uri"], added["source"]["uri"]);
        assert_eq!(snap["playback"]["is_playing"], true);

        let err = app.rpc("music.add", json!({ "link": DEEP_FOCUS })).await.unwrap_err();
        assert!(err.message.starts_with("The demo plays its own music."), "{}", err.message);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn an_artist_page_stays_inside_spotifys_limits() {
        let (app, dir) = app();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        let artist = app.rpc("catalog.artist", json!({ "id": "simar0" })).await.unwrap();
        let albums = artist["albums"]["items"].as_array().unwrap();
        assert_eq!(albums.len(), 12, "more than one request's worth");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What `connected` is told about the Spotify app on the computer.
    #[derive(Clone, Copy)]
    struct Local {
        /// How starting it goes. When it starts, it shows up three seconds later.
        launch: Launch,
        /// What the computer is called.
        name: &'static str,
    }

    /// A connection like the real one, to a simulated Spotify. Also tells how
    /// many times the app was asked to start.
    async fn connected(local: Local) -> (App, Arc<Sim>, Arc<Mutex<u32>>, PathBuf) {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        let clock = Clock::virtual_now(1.0);
        let sim = Arc::new(Sim::new(clock.clone(), 7));
        let launches = Arc::new(Mutex::new(0));
        let (starts, count) = (sim.clone(), launches.clone());
        let app = App::new(AppOptions {
            launch_spotify: Arc::new(move || {
                *count.lock().unwrap() += 1;
                if local.launch == Launch::Started {
                    starts.open_app_in(3_000);
                }
                local.launch
            }),
            computer_names: vec![local.name.to_string()],
            describe: None,
            ..options(&dir)
        });
        let user = sim.me().await.unwrap();
        app.install(sim.clone(), clock, user, None).await;
        (app, sim, launches, dir)
    }

    /// Start some music, then put it on the speaker.
    async fn music_on_the_speaker(app: &App, sim: &Sim) {
        let lists = app.rpc("library.playlists", json!({})).await.unwrap();
        let pl = &lists["items"][0];
        let source = json!({ "uri": pl["uri"], "kind": "playlist", "name": pl["name"], "total": pl["total"] });
        app.rpc("player.play", json!({ "source": source })).await.unwrap();
        sim.transfer("sim-speaker", true).await.unwrap();
        app.rpc("player.refresh", json!({})).await.unwrap();
    }

    /// Where the app shows the music, a few seconds on: `(device, is it this computer, playing)`.
    async fn where_it_plays(app: &App) -> (Value, bool, Value) {
        tokio::time::sleep(Duration::from_secs(8)).await;
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!(snap["moving_to"], Value::Null, "the move is over");
        let device = snap["playback"]["device"]["id"].clone();
        (device.clone(), snap["here_device"] == device, snap["playback"]["is_playing"].clone())
    }

    #[tokio::test(start_paused = true)]
    async fn this_computer_is_one_click_away_while_its_spotify_app_is_closed() {
        let (app, dir) = app();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        let lists = app.rpc("library.playlists", json!({})).await.unwrap();
        let pl = &lists["items"][0];
        let source = json!({ "uri": pl["uri"], "kind": "playlist", "name": pl["name"], "total": pl["total"] });
        app.rpc("player.play", json!({ "source": source })).await.unwrap();
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!(snap["here_device"], "sim-mac");

        // The music is on a speaker and Spotify on this computer is closed:
        // the list has the speaker only.
        app.rpc("demo.scene", json!({ "name": "speaker" })).await.unwrap();
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!(snap["devices"].as_array().unwrap().len(), 1);
        assert_eq!((&snap["playback"]["device"]["id"], &snap["here_device"]), (&json!("sim-speaker"), &Value::Null));
        assert_eq!(snap["playback"]["is_playing"], true);

        app.rpc("player.transfer_here", json!({})).await.unwrap();
        assert_eq!(where_it_plays(&app).await, (json!("sim-mac"), true, json!(true)));
        assert_eq!(app.rpc("demo.scene", json!({ "name": "nope" })).await.unwrap_err().code, "invalid");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_spotify_app_is_found_by_the_computers_name_and_not_started_again() {
        let (app, sim, launches, dir) = connected(Local { launch: Launch::Running, name: "this-mac" }).await;
        music_on_the_speaker(&app, &sim).await;
        app.rpc("player.transfer_here", json!({})).await.unwrap();
        assert_eq!(where_it_plays(&app).await, (json!("sim-mac"), true, json!(true)));
        assert_eq!(*launches.lock().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn a_spotify_app_under_another_name_is_known_by_showing_up_when_it_is_started() {
        let (app, sim, launches, dir) = connected(Local { launch: Launch::Started, name: "Somebody's Laptop" }).await;
        music_on_the_speaker(&app, &sim).await;
        sim.close_app();
        app.rpc("player.transfer_here", json!({})).await.unwrap();
        assert_eq!(where_it_plays(&app).await, (json!("sim-mac"), true, json!(true)));
        assert_eq!(*launches.lock().unwrap(), 1);

        // From then on it is known without starting anything.
        sim.transfer("sim-speaker", true).await.unwrap();
        app.rpc("player.refresh", json!({})).await.unwrap();
        app.rpc("player.transfer_here", json!({})).await.unwrap();
        assert_eq!(where_it_plays(&app).await, (json!("sim-mac"), true, json!(true)));
        assert_eq!(*launches.lock().unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_spotify_app_under_another_name_is_the_only_computer_listed() {
        let (app, sim, _, dir) = connected(Local { launch: Launch::Running, name: "Somebody's Laptop" }).await;
        music_on_the_speaker(&app, &sim).await;
        app.rpc("player.transfer_here", json!({})).await.unwrap();
        assert_eq!(where_it_plays(&app).await, (json!("sim-mac"), true, json!(true)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn a_spotify_app_that_is_missing_or_never_shows_up_is_said_plainly() {
        let (app, sim, _, dir) = connected(Local { launch: Launch::Missing, name: "Somebody's Laptop" }).await;
        music_on_the_speaker(&app, &sim).await;
        sim.close_app();
        let err = app.rpc("player.transfer_here", json!({})).await.unwrap_err();
        assert_eq!(err.code, "no_spotify_app");
        assert_eq!(app.rpc("spotify.launch", json!({})).await.unwrap_err().code, "no_spotify_app");

        // Open, but signed out: it never becomes a device.
        let (app, sim, _, dir2) = connected(Local { launch: Launch::Running, name: "Somebody's Laptop" }).await;
        music_on_the_speaker(&app, &sim).await;
        sim.close_app();
        let err = app.rpc("player.transfer_here", json!({})).await.unwrap_err();
        assert_eq!(err.code, "no_device");
        assert!(err.message.contains("signed in"), "{}", err.message);
        assert_eq!(sim.active_device().as_deref(), Some("sim-speaker"), "the music stays where it is");
        for d in [dir, dir2] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn a_computer_is_only_taken_for_this_one_when_there_is_no_doubt() {
        let computer = |id: &str| Device {
            id: id.into(),
            name: id.to_uppercase(),
            kind: "Computer".into(),
            is_active: false,
            volume_percent: None,
            supports_volume: true,
            is_restricted: false,
        };
        let speaker = Device { kind: "Speaker".into(), ..computer("s") };
        let guess =
            |before: &[Device], now: &[Device], launch| app_under_another_name(before, now, launch).map(|d| d.id);
        let (a, b) = (computer("a"), computer("b"));
        let both = [a.clone(), b.clone(), speaker.clone()];
        // Started here: the computer that was not there before.
        assert_eq!(guess(std::slice::from_ref(&a), &both, Launch::Started), Some("b".into()));
        assert_eq!(guess(&[], &both, Launch::Started), None, "two showed up");
        assert_eq!(guess(&both, &both, Launch::Started), None, "none showed up");
        // Open all along: the only computer.
        assert_eq!(guess(&[], &[a.clone(), speaker.clone()], Launch::Running), Some("a".into()));
        assert_eq!(guess(&[], &both, Launch::Running), None);
        assert_eq!(guess(&[], &[speaker], Launch::Running), None);
        let locked = Device { is_restricted: true, ..a };
        assert_eq!(guess(&[], &[locked, b], Launch::Running), Some("b".into()));
    }

    #[tokio::test]
    async fn only_known_sites_can_be_opened() {
        let (app, dir) = app();
        // Every link in the How it works text has to open.
        let words = include_str!("../../../docs/How_dialedin_works.md");
        let links: Vec<&str> = words.split("](").skip(1).filter_map(|rest| rest.split(')').next()).collect();
        assert!(!links.is_empty());
        for url in links.into_iter().chain(["https://developer.spotify.com/dashboard"]) {
            let opened = app.rpc("app.open", json!({ "url": url })).await;
            assert!(opened.is_ok(), "{url} is on no site that `app.open` allows");
        }
        for url in ["https://example.com/", "file:///etc/passwd", "https://en.wikipedia.org.example.com/"] {
            assert!(app.rpc("app.open", json!({ "url": url })).await.is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn client_id_is_validated() {
        let (app, dir) = app();
        assert!(app.rpc("auth.set_client_id", json!({ "client_id": "nope" })).await.is_err());
        assert_eq!(app.rpc("auth.connect", json!({})).await.unwrap_err().code, "invalid");
        app.rpc("auth.set_client_id", json!({ "client_id": " 0123456789abcdef0123456789abcdef " })).await.unwrap();
        let st = app.status().await;
        assert_eq!(st.client_id.as_deref(), Some("0123456789abcdef0123456789abcdef"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An app with a Client ID and saved tokens that reach `sim`, and the
    /// sign-in links it opened in the browser.
    fn signed_in_before(sim: &Arc<Sim>) -> (App, Arc<Mutex<Vec<String>>>, PathBuf) {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let seen = opened.clone();
        let app = App::new(AppOptions {
            open_url: Arc::new(move |url| seen.lock().unwrap().push(url.to_string())),
            ..options(&dir)
        });
        *app.0.saved_spotify.lock().unwrap() = Some(sim.clone());
        {
            let mut store = app.0.store.lock().unwrap();
            store.data.client_id = Some("0123456789abcdef0123456789abcdef".into());
            store.save().unwrap();
            let tokens = Tokens { access_token: "a".into(), refresh_token: Some("r".into()), expires_at_ms: i64::MAX };
            store::save_tokens(&dir, &tokens).unwrap();
        }
        (app, opened, dir)
    }

    #[tokio::test(start_paused = true)]
    async fn a_saved_sign_in_that_failed_at_launch_is_used_again_by_connect() {
        let sim = Arc::new(Sim::new(Clock::virtual_now(1.0), 7));
        let (app, opened, dir) = signed_in_before(&sim);
        sim.fail_next(1);
        app.boot().await;
        let st = app.status().await;
        assert_eq!(
            (st.connection, st.auth_error.as_deref()),
            ("disconnected", Some("Could not reach Spotify: simulated outage"))
        );
        assert!(store::load_tokens(&dir).is_some(), "the tokens are kept");

        // Still no network: Connect says so, and opens no browser.
        sim.fail_next(1);
        assert_eq!(app.rpc("auth.connect", json!({})).await.unwrap_err().code, "network");
        assert!(opened.lock().unwrap().is_empty() && store::load_tokens(&dir).is_some());

        // The network is back.
        app.rpc("auth.connect", json!({})).await.unwrap();
        let st = app.status().await;
        assert_eq!((st.connection, st.auth_url, st.auth_error), ("connected", None, None));
        assert!(opened.lock().unwrap().is_empty(), "no browser sign-in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn connect_without_a_saved_sign_in_signs_in_in_the_browser() {
        let sim = Arc::new(Sim::new(Clock::virtual_now(1.0), 7));
        let (app, opened, dir) = signed_in_before(&sim);
        store::clear_tokens(&dir);
        match app.rpc("auth.connect", json!({})).await {
            Ok(r) => {
                assert_eq!(*opened.lock().unwrap(), vec![r["url"].as_str().unwrap().to_string()]);
                assert_eq!(app.status().await.connection, "connecting");
                app.rpc("auth.cancel", json!({})).await.unwrap();
            }
            // shortcut: where no local port can be opened (a sandbox) the browser
            // sign-in stops at its listener, past the saved sign-in.
            Err(e) => assert_eq!(e.code, "auth", "{}", e.message),
        }
        assert!(app.0.conn.read().await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn status_says_the_saved_sign_in_is_being_restored() {
        let sim = Arc::new(Sim::new(Clock::virtual_now(1.0), 7));
        let (app, _, dir) = signed_in_before(&sim);
        let mut events = app.subscribe();
        sim.fail_next(1);
        app.boot().await;
        let mut said = Vec::new();
        while let Ok(e) = events.try_recv() {
            if let AppEvent::Status { status } = e {
                said.push(status.connection);
            }
        }
        assert_eq!(said, ["restoring", "disconnected"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What `pomos.save` takes for a new pomo.
    fn new_pomo() -> Value {
        json!({ "pomo": { "id": "", "name": "p",
            "focus": { "secs": 1500, "order": "shuffle" }, "recharge": { "secs": 300, "order": "shuffle" } } })
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_made_in_the_demo_stays_with_the_demo_when_connecting_fails() {
        let (app, dir) = app();
        // A saved sign-in and no Client ID: connecting fails before Spotify is asked.
        let tokens = Tokens { access_token: "a".into(), refresh_token: None, expires_at_ms: i64::MAX };
        store::save_tokens(&dir, &tokens).unwrap();
        app.rpc("demo.start", json!({})).await.unwrap();
        assert_eq!(app.rpc("auth.connect", json!({})).await.unwrap_err().code, "invalid");
        assert!(app.status().await.demo);
        app.rpc("pomos.save", new_pomo()).await.unwrap();
        let pomos = |demo| Store::load(&dir, demo).data.pomos.len();
        assert_eq!((pomos(true), pomos(false)), (1, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn settings_and_the_client_id_set_in_the_demo_are_kept() {
        let (app, dir) = app();
        app.rpc("demo.start", json!({})).await.unwrap();
        let mut settings = app.status().await.settings;
        settings.bell = false;
        app.rpc("settings.set", json!({ "settings": settings })).await.unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        app.rpc("auth.set_client_id", json!({ "client_id": id })).await.unwrap();
        // The app starts again, outside the demo.
        let st = App::new(options(&dir)).status().await;
        assert_eq!((st.settings.bell, st.client_id.as_deref()), (false, Some(id)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_schedule_names_only_pomos_that_exist() {
        let (app, dir) = app();
        let id = app.rpc("pomos.save", new_pomo()).await.unwrap()["id"].clone();
        let schedule = json!({ "schedule": { "id": "", "name": "s", "pomos": [id, "ghost", id] } });
        assert_eq!(app.rpc("schedules.save", schedule).await.unwrap()["pomos"], json!([id, id]));
        app.rpc("draft.set", json!({ "draft": { "id": "", "name": "", "pomos": ["ghost", id] } })).await.unwrap();
        assert_eq!(app.rpc("draft.get", json!({})).await.unwrap()["pomos"], json!([id]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn signing_out_of_the_demo_keeps_the_saved_sign_in() {
        let sim = Arc::new(Sim::new(Clock::virtual_now(1.0), 7));
        let (app, _, dir) = signed_in_before(&sim);
        app.rpc("demo.start", json!({})).await.unwrap();
        app.rpc("auth.logout", json!({})).await.unwrap();
        assert!(store::load_tokens(&dir).is_some());
        // Signing out of the person's own account forgets it.
        app.boot().await;
        assert_eq!(app.status().await.connection, "connected");
        app.rpc("auth.logout", json!({})).await.unwrap();
        assert!(store::load_tokens(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_events_reach_the_window_as_the_engine_writes_them() {
        let json = |e: EngineEvent| serde_json::to_string(&AppEvent::Engine(e)).unwrap();
        assert_eq!(json(EngineEvent::Bell), r#"{"type":"bell"}"#);
        assert_eq!(json(EngineEvent::SessionDone), r#"{"type":"session_done"}"#);
        assert_eq!(
            json(EngineEvent::Toast { level: "error".into(), message: "m".into() }),
            r#"{"type":"toast","level":"error","message":"m"}"#
        );
        let changed = EngineEvent::PhaseChanged {
            kind: crate::model::PhaseKind::Recharge,
            pomo_name: "p".into(),
            source_name: "s".into(),
            index: 3,
        };
        assert_eq!(
            json(changed),
            r#"{"type":"phase_changed","kind":"recharge","pomo_name":"p","source_name":"s","index":3}"#
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_says_it_is_not_connected_before_it_says_the_offset_is_wrong() {
        let (app, dir) = app();
        let lists =
            ["library.playlists", "library.albums", "library.liked", "catalog.playlist_tracks", "catalog.album"];
        let ask = json!({ "id": "x", "q": "", "offset": "x" });
        for method in lists.into_iter().chain(["catalog.search"]) {
            assert_eq!(app.rpc(method, ask.clone()).await.unwrap_err().code, "not_connected", "{method}");
        }
        app.rpc("demo.start", json!({})).await.unwrap();
        for method in lists.into_iter().chain(["catalog.search"]) {
            let err = app.rpc(method, ask.clone()).await.unwrap_err();
            assert!(err.code == "invalid" && err.message.starts_with("Bad parameter \"offset\""), "{method}: {err:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
