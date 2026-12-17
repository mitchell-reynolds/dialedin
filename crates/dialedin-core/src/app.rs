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
use crate::spotify::sim::Sim;
use crate::spotify::{ARTIST_ALBUMS_MAX, AlbumRef, RepeatMode, SpotifyApi, SpotifyError, UserProfile};
use crate::store::{Store, save_tokens_in};
use crate::timeline;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{RwLock, broadcast};
use tokio::task::JoinHandle;

pub struct AppOptions {
    pub data_dir: PathBuf,
    /// Opens a URL in the person's browser (for the Spotify sign-in).
    pub open_url: Arc<dyn Fn(&str) + Send + Sync>,
    /// Starts the Spotify app in the background, if it is installed.
    pub launch_spotify: Arc<dyn Fn() + Send + Sync>,
    pub platform: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    Status { status: Box<Status> },
    Snapshot { snapshot: Arc<Snapshot> },
    Bell,
    Toast { level: String, message: String },
    PhaseChanged { kind: PhaseKind, pomo_name: String, source_name: String, index: usize },
    SessionDone,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Status {
    /// "disconnected", "connecting" or "connected".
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
    demo: bool,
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
    http: reqwest::Client,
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

impl App {
    pub fn new(opts: AppOptions) -> App {
        let store = Store::load(&opts.data_dir);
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
            http,
        }))
    }

    /// Reconnect with saved tokens, if there are any. Call once at startup.
    pub async fn boot(&self) {
        let tokens = self.0.store.lock().unwrap().load_tokens();
        if let Some(t) = tokens
            && let Err(e) = self.connect_real(t).await
        {
            tracing::warn!("saved Spotify session could not be restored: {}", e.message);
            if e.code == "unauthorized" {
                self.0.store.lock().unwrap().clear_tokens();
            }
            self.emit_status().await;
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
                _ => "disconnected",
            },
            demo: conn.as_ref().is_some_and(|c| c.demo),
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

    /// The latest engine snapshot, if connected.
    pub async fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.0.conn.read().await.as_ref().map(|c| c.engine.snapshot())
    }

    async fn emit_status(&self) {
        let status = self.status().await;
        let _ = self.0.events.send(AppEvent::Status { status: Box::new(status) });
    }

    // ---- Connections ----

    async fn install(&self, api: Arc<dyn SpotifyApi>, clock: Clock, user: UserProfile, demo: bool) {
        let settings = self.0.store.lock().unwrap().data.settings.clone();
        let engine = engine::spawn(api.clone(), clock.clone(), settings);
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
                let _ = events.send(match e {
                    EngineEvent::Bell => AppEvent::Bell,
                    EngineEvent::Toast { level, message } => AppEvent::Toast { level, message },
                    EngineEvent::SessionDone => AppEvent::SessionDone,
                    EngineEvent::PhaseChanged { kind, pomo_name, source_name, index } => {
                        AppEvent::PhaseChanged { kind, pomo_name, source_name, index }
                    }
                });
            }
        }));

        let old = self.0.conn.write().await.replace(Conn { api, engine, user, demo, clock, tasks });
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

    async fn connect_real(&self, tokens: Tokens) -> Result<(), RpcError> {
        let (client_id, dir) = {
            let s = self.0.store.lock().unwrap();
            (s.data.client_id.clone(), s.dir().to_path_buf())
        };
        let client_id = client_id.ok_or_else(|| RpcError::invalid("Add your Spotify Client ID first."))?;
        let source = Arc::new(TokenSource::new(client_id, self.0.http.clone(), tokens, move |t| {
            if let Err(e) = save_tokens_in(&dir, t) {
                tracing::warn!("could not save Spotify tokens: {e}");
            }
        }));
        let api: Arc<dyn SpotifyApi> = Arc::new(HttpSpotify::new(self.0.http.clone(), source));
        let user = api.me().await?;
        self.install(api, Clock::wall(), user, false).await;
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
                    if let Err(e) = app.0.store.lock().unwrap().save_tokens(&tokens) {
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
        self.install(sim, clock, user, true).await;
    }

    async fn conn(&self) -> Result<(Arc<dyn SpotifyApi>, EngineHandle, Clock), RpcError> {
        let c = self.0.conn.read().await;
        let c = c.as_ref().ok_or_else(|| RpcError::new("not_connected", "Connect to Spotify first."))?;
        Ok((c.api.clone(), c.engine.clone(), c.clock.clone()))
    }

    fn save(&self) -> Result<(), RpcError> {
        self.0.store.lock().unwrap().save().map_err(|e| RpcError::new("error", format!("Could not save: {e}")))
    }

    // ---- The command surface ----

    pub async fn rpc(&self, method: &str, p: Value) -> Rpc {
        match method {
            "app.status" => ok(self.status().await),
            "app.snapshot" => ok(self.snapshot().await),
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
                let _ = self.0.events.send(AppEvent::Bell);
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
            "auth.connect" => self.start_login().await,
            "auth.cancel" => {
                self.cancel_login();
                self.emit_status().await;
                ok(())
            }
            "auth.logout" | "demo.stop" => {
                self.cancel_login();
                let was_demo = self.0.conn.read().await.as_ref().is_some_and(|c| c.demo);
                self.disconnect().await;
                if !was_demo {
                    self.0.store.lock().unwrap().clear_tokens();
                }
                self.emit_status().await;
                ok(())
            }
            "demo.start" => {
                let rate: Option<f64> = arg(&p, "rate")?;
                self.start_demo(rate.unwrap_or(1.0)).await;
                ok(())
            }
            "spotify.launch" => {
                (self.0.opts.launch_spotify)();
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

            "library.playlists" => {
                let (api, ..) = self.conn().await?;
                let offset: Option<u32> = arg(&p, "offset")?;
                ok(api.my_playlists(offset.unwrap_or(0), 50).await?)
            }
            "library.albums" => {
                let (api, ..) = self.conn().await?;
                let offset: Option<u32> = arg(&p, "offset")?;
                ok(api.saved_albums(offset.unwrap_or(0), 50).await?)
            }
            "library.artists" => {
                let (api, ..) = self.conn().await?;
                ok(api.followed_artists(arg(&p, "after")?, 50).await?)
            }
            "library.liked" => {
                let (api, ..) = self.conn().await?;
                let offset: Option<u32> = arg(&p, "offset")?;
                ok(api.liked_tracks(offset.unwrap_or(0), 50).await?)
            }
            "catalog.playlist" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                let playlist = api.playlist(&id).await?;
                // Spotify shares the contents only for playlists the user owns
                // or collaborates on. Others can still be played.
                let tracks = match api.playlist_tracks(&id, 0, 100).await {
                    Ok(t) => Some(t),
                    Err(SpotifyError::Forbidden(_) | SpotifyError::NotFound) => None,
                    Err(e) => return Err(e.into()),
                };
                ok(json!({ "playlist": playlist, "tracks": tracks }))
            }
            "catalog.playlist_tracks" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                let offset: Option<u32> = arg(&p, "offset")?;
                ok(api.playlist_tracks(&id, offset.unwrap_or(0), 100).await?)
            }
            "catalog.album" => {
                let (api, ..) = self.conn().await?;
                let id: String = arg(&p, "id")?;
                let album = api.album(&id).await?;
                let mut tracks = api.album_tracks(&id, 0, 50).await?;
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
                let mut albums = api.artist_albums(&id, 0, ARTIST_ALBUMS_MAX).await?;
                while albums.items.len() < 50
                    && let Some(next) = albums.next.as_deref().and_then(|n| n.parse().ok())
                {
                    let more = api.artist_albums(&id, next, ARTIST_ALBUMS_MAX).await?;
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
                let offset: Option<u32> = arg(&p, "offset")?;
                if q.trim().is_empty() {
                    return ok(crate::spotify::SearchResults::default());
                }
                ok(api.search(q.trim(), offset.unwrap_or(0)).await?)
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
            "player.queue" => self.engine(Command::QueueAdd(arg(&p, "uri")?)).await,
            "player.refresh" => self.engine(Command::Refresh).await,

            "pomos.list" => ok(self.0.store.lock().unwrap().data.pomos.clone()),
            "pomos.save" => {
                let mut pomo: Pomo = arg(&p, "pomo")?;
                if pomo.name.trim().is_empty() {
                    return Err(RpcError::invalid("Give the pomo a name."));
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
                if schedule.id.is_empty() {
                    schedule.id = crate::util::new_id("schedule");
                }
                keep(&mut self.0.store.lock().unwrap().data.schedules, schedule.clone(), |x| &x.id, "schedules")?;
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
                let draft: Schedule = arg(&p, "draft")?;
                self.0.store.lock().unwrap().data.draft = draft;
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
                (self.0.opts.launch_spotify)();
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
}

/// Open a URL in the default browser.
pub fn open_in_browser(url: &str) {
    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = result {
        tracing::warn!("could not open the browser: {e}");
    }
}

/// Start the Spotify desktop app without bringing it to the front.
pub fn launch_spotify_app() {
    let result = if cfg!(target_os = "macos") {
        // -g: do not activate, -j: launch hidden.
        std::process::Command::new("open").args(["-g", "-j", "-a", "Spotify"]).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd").args(["/C", "start", "", "spotify:"]).spawn()
    } else {
        std::process::Command::new("spotify").spawn()
    };
    if let Err(e) = result {
        tracing::warn!("could not start Spotify: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (App, PathBuf) {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        let app = App::new(AppOptions {
            data_dir: dir.clone(),
            open_url: Arc::new(|_| {}),
            launch_spotify: Arc::new(|| {}),
            platform: "test".into(),
        });
        (app, dir)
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

        // The second pomo can move and go; the running one cannot.
        let (running, later) = (&snap["session"]["phases"][0]["entry"], &snap["session"]["phases"][2]["entry"]);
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

        // Saved data survives a restart.
        let again = App::new(AppOptions {
            data_dir: dir.clone(),
            open_url: Arc::new(|_| {}),
            launch_spotify: Arc::new(|| {}),
            platform: "test".into(),
        });
        assert_eq!(again.rpc("pomos.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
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

    #[tokio::test(start_paused = true)]
    async fn an_artist_page_stays_inside_spotifys_limits() {
        let (app, dir) = app();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        let artist = app.rpc("catalog.artist", json!({ "id": "simar0" })).await.unwrap();
        let albums = artist["albums"]["items"].as_array().unwrap();
        assert_eq!(albums.len(), 12, "more than one request's worth");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn only_known_sites_can_be_opened() {
        let (app, dir) = app();
        for url in [
            "https://developer.spotify.com/dashboard",
            "https://en.wikipedia.org/wiki/Pomodoro_Technique",
            "https://en.wikipedia.org/wiki/Cal_Newport#Attention_management",
            "https://www.paulgraham.com/makersschedule.html",
        ] {
            app.rpc("app.open", json!({ "url": url })).await.unwrap();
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
}
