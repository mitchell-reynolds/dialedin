//! The application facade.
//!
//! Everything a UI can do goes through `App::rpc(method, params)` and
//! everything it needs to know arrives as an `AppEvent`. The desktop shell and
//! the browser dev server are both thin adapters over these two things, which
//! keeps the platform code tiny and lets the whole app be tested headless.

use crate::clock::Clock;
use crate::engine::{self, Command, EngineError, EngineEvent, EngineHandle, NoticeCode, SessionStatus, Snapshot};
use crate::model::*;
use crate::spotify::link::{self, Link, Meta};
use crate::spotify::script::ScriptPlayer;
use crate::spotify::sim::Sim;
use crate::spotify::{Player, SpotifyError};
use crate::store::Store;
use crate::timeline;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::{RwLock, broadcast};
use tokio::task::JoinHandle;

/// Tells what a Spotify link is called, and gives its cover.
pub type Describe = Arc<dyn Fn(&Link) -> Option<Meta> + Send + Sync>;

pub struct AppOptions {
    pub data_dir: PathBuf,
    /// Opens a link: a page in the browser, or something in the Spotify app.
    pub open_url: Arc<dyn Fn(&str) + Send + Sync>,
    /// Starts the Spotify app in the background and tells how that went.
    pub launch_spotify: Arc<dyn Fn() -> Launch + Send + Sync>,
    /// Tells what a Spotify link is called. `None` asks Spotify.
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

/// How long the Spotify app gets to answer after it was started.
const APP_START_SECS: u32 = 25;
/// A Spotify app that has just started takes this long before it plays what
/// it is told to.
const APP_SETTLE_MS: u64 = 1_500;
/// How long Spotify gets to say what a link is called.
const DESCRIBE_SECS: u64 = 6;
/// The pane of System Settings where dialedin is allowed to control Spotify.
const AUTOMATION_SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation";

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
    /// True while the music is simulated.
    pub demo: bool,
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
            SpotifyError::NotRunning => "not_running",
            SpotifyError::NotAllowed => "not_allowed",
            SpotifyError::NotInstalled => "not_installed",
            SpotifyError::Timeout => "no_answer",
            SpotifyError::Unsupported => "unsupported",
            SpotifyError::Failed(_) => "error",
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
            EngineError::Gone => not_ready(),
        }
    }
}

fn not_ready() -> RpcError {
    RpcError::new("not_ready", "dialedin is still starting. Try again in a moment.")
}

type Rpc = Result<Value, RpcError>;

/// The Spotify the app talks to, and the engine that runs sessions on it.
struct Conn {
    api: Arc<dyn Player>,
    engine: EngineHandle,
    /// The simulated Spotify, in demo mode.
    sim: Option<Arc<Sim>>,
    clock: Clock,
    tasks: Vec<JoinHandle<()>>,
}

struct Inner {
    opts: AppOptions,
    store: Mutex<Store>,
    conn: RwLock<Option<Conn>>,
    events: broadcast::Sender<AppEvent>,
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
/// How many playlists, albums and artists can be kept.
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

impl App {
    pub fn new(opts: AppOptions) -> App {
        let store = Store::load(&opts.data_dir);
        let (events, _) = broadcast::channel(256);
        let http = reqwest::Client::builder()
            .user_agent(concat!("dialedin/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        App(Arc::new(Inner { opts, store: Mutex::new(store), conn: RwLock::new(None), events, http }))
    }

    /// Start working with the Spotify app on this Mac. Call once at startup.
    pub async fn boot(&self) {
        self.install(Arc::new(ScriptPlayer::new()), Clock::wall(), None).await;
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.0.events.subscribe()
    }

    pub async fn status(&self) -> Status {
        let settings = self.0.store.lock().unwrap().data.settings.clone();
        Status {
            demo: self.0.conn.read().await.as_ref().is_some_and(|c| c.sim.is_some()),
            settings,
            version: env!("CARGO_PKG_VERSION"),
            platform: self.0.opts.platform.clone(),
        }
    }

    /// The latest engine snapshot, once the app has started.
    pub async fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.0.conn.read().await.as_ref().map(|c| c.engine.snapshot())
    }

    async fn emit_status(&self) {
        let status = self.status().await;
        let _ = self.0.events.send(AppEvent::Status { status: Box::new(status) });
    }

    // ---- The Spotify in use ----

    async fn install(&self, api: Arc<dyn Player>, clock: Clock, sim: Option<Arc<Sim>>) {
        let settings = self.0.store.lock().unwrap().data.settings.clone();
        let engine = engine::spawn(api.clone(), clock.clone(), settings);
        let mut tasks = Vec::new();

        // Snapshots go to the UI. A block whose music cannot play because
        // Spotify is closed gets Spotify opened, once each time that happens.
        let mut watch = engine.watch();
        let events = self.0.events.clone();
        let app = Arc::downgrade(&self.0);
        tasks.push(tokio::spawn(async move {
            let mut was_closed = false;
            loop {
                let snapshot = watch.borrow_and_update().clone();
                let closed = snapshot.core.session.as_ref().is_some_and(|s| s.status == SessionStatus::Running)
                    && snapshot.core.notice.as_ref().is_some_and(|n| n.code == NoticeCode::NotRunning);
                let _ = events.send(AppEvent::Snapshot { snapshot });
                if closed && !was_closed {
                    App::open_spotify_for_a_block(&app).await;
                }
                was_closed = closed;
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

        let old = self.0.conn.write().await.replace(Conn { api, engine, sim, clock, tasks });
        if let Some(old) = old {
            // A session that was running there is over. Its volume comes back.
            let _ = old.engine.send(Command::Stop).await;
            for t in old.tasks {
                t.abort();
            }
        }
        self.emit_status().await;
    }

    async fn open_spotify_for_a_block(app: &Weak<Inner>) {
        let Some(app) = app.upgrade().map(App) else { return };
        if !app.0.store.lock().unwrap().data.settings.launch_spotify {
            return;
        }
        if app.launch().await == Launch::Missing {
            let _ = app.0.events.send(AppEvent::Toast { level: "error".into(), message: no_app().message });
        }
    }

    /// Work with the demo's own pomos and schedules, or with the person's.
    /// The demo's play music that only the demo has, so the two are kept
    /// apart. The settings are the same in both.
    fn use_data(&self, demo: bool) {
        let mut store = self.0.store.lock().unwrap();
        if store.is_demo() == demo {
            return;
        }
        let mut other = if demo { Store::load_demo(store.dir()) } else { Store::load(store.dir()) };
        other.data.settings = store.data.settings.clone();
        if let Err(e) = other.save() {
            tracing::warn!("could not save: {e}");
        }
        *store = other;
    }

    /// Run against the simulated Spotify at `rate` times real speed.
    pub async fn start_demo(&self, rate: f64) {
        self.use_data(true);
        let clock = Clock::virtual_now(rate.clamp(1.0, 600.0));
        let sim = Arc::new(Sim::new(clock.clone(), 2026));
        self.install(sim.clone(), clock, Some(sim)).await;
    }

    /// Start the Spotify app on this computer: in demo mode, the simulated one.
    async fn launch(&self) -> Launch {
        let sim = self.0.conn.read().await.as_ref().and_then(|c| Some((c.sim.clone()?, c.clock.rate())));
        if let Some((sim, rate)) = sim {
            if sim.is_open() {
                return Launch::Running;
            }
            // A second and a half of real time, however fast the demo runs.
            sim.open_in((1_500.0 * rate) as i64);
            return Launch::Started;
        }
        let start = self.0.opts.launch_spotify.clone();
        tokio::task::spawn_blocking(move || start()).await.unwrap_or(Launch::Missing)
    }

    async fn conn(&self) -> Result<(Arc<dyn Player>, EngineHandle, Clock), RpcError> {
        let c = self.0.conn.read().await;
        let c = c.as_ref().ok_or_else(not_ready)?;
        Ok((c.api.clone(), c.engine.clone(), c.clock.clone()))
    }

    async fn sim(&self) -> Option<Arc<Sim>> {
        self.0.conn.read().await.as_ref().and_then(|c| c.sim.clone())
    }

    fn save(&self) -> Result<(), RpcError> {
        self.0.store.lock().unwrap().save().map_err(|e| RpcError::new("error", format!("Could not save: {e}")))
    }

    // ---- Music ----

    /// The music a block can play: Liked Songs, and what was added by link.
    /// The demo has a shelf of its own.
    async fn music(&self) -> Vec<Source> {
        if let Some(sim) = self.sim().await {
            return sim.shelf();
        }
        let mut all = vec![Source::liked()];
        all.extend(self.0.store.lock().unwrap().data.music.iter().cloned());
        all
    }

    /// Add the playlist, album or artist a pasted link leads to.
    async fn add_music(&self, text: &str) -> Rpc {
        let link = link::parse(text).map_err(RpcError::invalid)?;
        if self.sim().await.is_some() {
            return Err(RpcError::invalid("The demo plays its own music. Leave the demo to add yours."));
        }
        let meta = match &self.0.opts.describe {
            Some(describe) => describe(&link),
            None => {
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
                        "You can keep up to {MAX_MUSIC} playlists, albums and artists. Remove one to make room."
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
            "app.snapshot" => ok(self.snapshot().await),
            "app.open" => {
                // Only a few known places can be opened from the UI.
                const SITES: &[&str] = &[
                    "https://open.spotify.com/",
                    "https://www.spotify.com/",
                    "https://github.com/",
                    "https://en.wikipedia.org/",
                    "https://www.paulgraham.com/",
                ];
                let url: String = arg(&p, "url")?;
                // The Spotify app itself, or something in it.
                let in_spotify = url
                    .strip_prefix("spotify:")
                    .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || c == ':'));
                if !(in_spotify || url == AUTOMATION_SETTINGS || SITES.iter().any(|a| url.starts_with(a))) {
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

            "demo.start" => {
                let rate: Option<f64> = arg(&p, "rate")?;
                self.start_demo(rate.unwrap_or(1.0)).await;
                ok(())
            }
            "demo.stop" => {
                if self.sim().await.is_some() {
                    self.use_data(false);
                    self.boot().await;
                }
                ok(())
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

            "music.list" => ok(self.music().await),
            "music.add" => self.add_music(&arg::<String>(&p, "link")?).await,
            "music.remove" => {
                let uri: String = arg(&p, "uri")?;
                self.0.store.lock().unwrap().data.music.retain(|m| m.uri != uri);
                self.save()?;
                ok(())
            }
            // Show a playlist, an album, an artist or Liked Songs in the Spotify app.
            "music.open" => {
                let uri: String = arg(&p, "uri")?;
                let source = self.music().await.into_iter().find(|m| m.uri == uri);
                let source = source.or_else(|| link::of_uri(&uri).map(|l| l.plain_source()));
                match source.as_ref().and_then(|s| s.plays()) {
                    Some(_) if self.sim().await.is_some() => {
                        Err(RpcError::invalid("The demo's music is not on Spotify."))
                    }
                    Some(plays) => {
                        (self.0.opts.open_url)(plays);
                        ok(())
                    }
                    None => Err(RpcError::invalid("That cannot be opened in Spotify.")),
                }
            }

            "player.play" => {
                let cmd = Command::PlaySource { source: arg(&p, "source")?, order: arg(&p, "order")? };
                self.engine_waking_spotify(cmd).await
            }
            "player.pause" => self.engine(Command::Pause).await,
            "player.resume" => self.engine_waking_spotify(Command::Resume).await,
            "player.next" => self.engine(Command::Next).await,
            "player.previous" => self.engine(Command::Previous).await,
            "player.seek" => self.engine(Command::Seek(arg(&p, "ms")?)).await,
            "player.volume" => self.engine(Command::Volume(arg(&p, "percent")?)).await,
            "player.shuffle" => self.engine(Command::Shuffle(arg(&p, "on")?)).await,
            "player.repeat" => self.engine(Command::Repeat(arg(&p, "on")?)).await,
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

    /// Like `engine`, for commands that start music. If the Spotify app is
    /// closed, open it in the background, wait until it answers, and try
    /// once more.
    async fn engine_waking_spotify(&self, cmd: Command) -> Rpc {
        let (api, engine, _) = self.conn().await?;
        let auto = self.0.store.lock().unwrap().data.settings.launch_spotify;
        match engine.send(cmd.clone()).await {
            Err(EngineError::Spotify(SpotifyError::NotRunning)) if auto => {
                if self.launch().await == Launch::Missing {
                    return Err(no_app());
                }
                let mut answered = false;
                for _ in 0..APP_START_SECS * 2 {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    // Open, or open and not to be controlled: the command says which.
                    answered =
                        !matches!(api.state().await, Ok(None) | Err(SpotifyError::NotRunning | SpotifyError::Timeout));
                    if answered {
                        break;
                    }
                }
                if !answered {
                    return Err(RpcError::new(
                        "not_running",
                        "Spotify was started and has not answered yet. Try again in a moment.",
                    ));
                }
                tokio::time::sleep(Duration::from_millis(APP_SETTLE_MS)).await;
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

fn no_app() -> RpcError {
    RpcError::new("no_spotify_app", "Spotify could not be started on this Mac. Is the Spotify app installed?")
}

/// Open a link the way the system does: a web page in the browser, a
/// `spotify:` link in the Spotify app.
pub fn open_link(url: &str) {
    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = result {
        tracing::warn!("could not open {url}: {e}");
    }
}

/// Start the Spotify app without bringing it to the front.
pub fn launch_spotify_app() -> Launch {
    use std::process::{Command, Stdio};
    if !cfg!(target_os = "macos") {
        return Launch::Missing;
    }
    let quiet = |cmd: &mut Command| cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    // The app itself is the one process called exactly "Spotify".
    let was_open = quiet(Command::new("pgrep").args(["-x", "Spotify"])).is_ok_and(|s| s.success());
    // -g: do not activate, -j: launch hidden, -b: the app with this id.
    // `open` fails when there is no such app.
    match quiet(Command::new("open").args(["-g", "-j", "-b", "com.spotify.client"])) {
        Ok(status) if !status.success() => Launch::Missing,
        Ok(_) if was_open => Launch::Running,
        Ok(_) => Launch::Started,
        Err(e) => {
            tracing::warn!("could not start Spotify: {e}");
            Launch::Missing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Spotify would say a link is called.
    fn described(link: &Link) -> Option<Meta> {
        (link.id != "unknown").then(|| Meta {
            name: format!("Named {}", link.id),
            image_url: Some(format!("https://i.scdn.co/image/{}", link.id)),
        })
    }

    fn options(dir: &std::path::Path) -> AppOptions {
        AppOptions {
            data_dir: dir.to_path_buf(),
            open_url: Arc::new(|_| {}),
            launch_spotify: Arc::new(|| Launch::Started),
            describe: Some(Arc::new(described)),
            platform: "test".into(),
        }
    }

    fn app() -> (App, PathBuf) {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        (App::new(options(&dir)), dir)
    }

    fn pomo_playing(focus: &Value, recharge: &Value) -> Value {
        json!({ "pomo": { "id": "", "name": "Metal 45/15",
            "focus": { "secs": 2700, "source": focus, "order": "shuffle" },
            "recharge": { "secs": 900, "source": recharge, "order": "shuffle" } } })
    }

    #[tokio::test(start_paused = true)]
    async fn demo_session_over_rpc() {
        let (app, dir) = app();
        let st = app.rpc("app.status", json!({})).await.unwrap();
        assert_eq!((st["demo"].as_bool(), st["platform"].as_str()), (Some(false), Some("test")));
        assert_eq!(app.rpc("player.pause", json!({})).await.unwrap_err().code, "not_ready");
        assert_eq!(app.rpc("app.snapshot", json!({})).await.unwrap(), Value::Null);

        let mut events = app.subscribe();
        app.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
        assert_eq!(app.rpc("app.status", json!({})).await.unwrap()["demo"], true);

        // The demo has music of its own, and takes no links.
        let shelf = app.rpc("music.list", json!({})).await.unwrap();
        assert_eq!(shelf.as_array().unwrap().len(), 18);
        let (liked, focus, recharge) = (&shelf[0], &shelf[1], &shelf[4]);
        assert_eq!((liked["kind"].as_str(), focus["name"].as_str()), (Some("liked"), Some("Iron Hours")));
        let err = app.rpc("music.add", json!({ "link": "spotify:playlist:abc" })).await.unwrap_err();
        assert!(err.message.contains("demo"), "{}", err.message);
        assert_eq!(app.rpc("music.open", json!({ "uri": focus["uri"] })).await.unwrap_err().code, "invalid");

        let pomo = app.rpc("pomos.save", pomo_playing(focus, recharge)).await.unwrap();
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
        assert_eq!(snap["notice"], Value::Null);
        let err = app.rpc("player.play", json!({ "source": recharge })).await.unwrap_err();
        assert_eq!(err.code, "locked");

        // The second pomo can move and go; the running one cannot.
        let (running, later) = (&snap["session"]["phases"][0]["entry"], &snap["session"]["phases"][2]["entry"]);
        app.rpc("session.move", json!({ "entry": later, "to": 0 })).await.unwrap();
        app.rpc("session.remove", json!({ "entry": later })).await.unwrap();
        assert_eq!(app.rpc("session.remove", json!({ "entry": running })).await.unwrap_err().code, "invalid");

        // Events reached subscribers.
        let mut kinds = std::collections::HashSet::new();
        while let Ok(e) = events.try_recv() {
            kinds.insert(serde_json::to_value(&e).unwrap()["type"].as_str().unwrap().to_string());
        }
        assert!(kinds.contains("status") && kinds.contains("snapshot") && kinds.contains("phase_changed"), "{kinds:?}");

        // What is made in the demo stays in the demo, also after a restart.
        // The settings are the same in and out of it.
        let mut settings = st["settings"].clone();
        settings["bell"] = json!(false);
        app.rpc("settings.set", json!({ "settings": settings })).await.unwrap();
        app.rpc("demo.stop", json!({})).await.unwrap();
        let st = app.rpc("app.status", json!({})).await.unwrap();
        assert_eq!((st["demo"].as_bool(), st["settings"]["bell"].as_bool()), (Some(false), Some(false)));
        assert_eq!(app.rpc("pomos.list", json!({})).await.unwrap(), json!([]));
        assert_eq!(app.rpc("music.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);

        let again = App::new(options(&dir));
        assert_eq!(again.rpc("pomos.list", json!({})).await.unwrap(), json!([]));
        again.rpc("demo.start", json!({ "rate": 1 })).await.unwrap();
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

    #[tokio::test]
    async fn a_schedule_saved_without_an_id_is_a_new_one_every_time() {
        let (app, dir) = app();
        let save = |id: &str, name: &str| json!({ "schedule": { "id": id, "name": name, "pomos": ["a"] } });
        let first = app.rpc("schedules.save", save("", "Focus")).await.unwrap();
        let second = app.rpc("schedules.save", save("", "Deep")).await.unwrap();
        assert_ne!(first["id"], second["id"]);
        // With its id, a schedule is saved over itself.
        app.rpc("schedules.save", save(first["id"].as_str().unwrap(), "Focus, longer")).await.unwrap();
        let all = app.rpc("schedules.list", json!({})).await.unwrap();
        let names: Vec<&str> = all.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Deep", "Focus, longer"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn music_is_added_by_pasting_a_link() {
        let (app, dir) = app();
        let only_liked = app.rpc("music.list", json!({})).await.unwrap();
        assert_eq!(only_liked, json!([Source::liked()]));

        let added = app
            .rpc("music.add", json!({ "link": "Deep Focus https://open.spotify.com/playlist/abc123?si=xyz" }))
            .await
            .unwrap();
        assert_eq!(added["named"], true);
        let playlist = added["source"].clone();
        assert_eq!(playlist["uri"], "spotify:playlist:abc123");
        assert_eq!((playlist["kind"].as_str(), playlist["name"].as_str()), (Some("playlist"), Some("Named abc123")));
        assert_eq!(playlist["image_url"], "https://i.scdn.co/image/abc123");

        // Spotify does not always say what a link is called. It plays all the same.
        let plain = app.rpc("music.add", json!({ "link": "spotify:album:unknown" })).await.unwrap();
        assert_eq!((plain["named"].as_bool(), plain["source"]["name"].as_str()), (Some(false), Some("Spotify album")));
        let shelf = app.rpc("music.list", json!({})).await.unwrap();
        let names: Vec<&str> = shelf.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Liked Songs", "Spotify album", "Named abc123"], "the newest is first, after Liked Songs");

        // Added again, it is there once, in front.
        app.rpc("music.add", json!({ "link": "spotify:playlist:abc123" })).await.unwrap();
        let shelf = app.rpc("music.list", json!({})).await.unwrap();
        assert_eq!(shelf.as_array().unwrap().len(), 3);
        assert_eq!(shelf[1]["uri"], "spotify:playlist:abc123");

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
        app.rpc("music.remove", json!({ "uri": "spotify:playlist:abc123" })).await.unwrap();
        assert_eq!(app.rpc("music.list", json!({})).await.unwrap().as_array().unwrap().len(), 2);
        let pomos = app.rpc("pomos.list", json!({})).await.unwrap();
        assert_eq!(pomos[0]["focus"]["source"]["name"], "Named abc123");
        assert_eq!(pomos[0]["recharge"]["source"]["kind"], "silence");

        // A Focus Block cannot be silent.
        let err = app.rpc("pomos.save", pomo_playing(&json!(Source::silence()), &playlist)).await.unwrap_err();
        assert_eq!(err.message, "A Focus Block needs music.");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_name_spotify_tells_later_reaches_the_pomos_that_play_it() {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        let offline = App::new(AppOptions { describe: Some(Arc::new(|_| None)), ..options(&dir) });
        let plain = offline.rpc("music.add", json!({ "link": "spotify:playlist:abc123" })).await.unwrap();
        offline.rpc("pomos.save", pomo_playing(&plain["source"], &plain["source"])).await.unwrap();

        let online = App::new(options(&dir));
        online.rpc("music.add", json!({ "link": "spotify:playlist:abc123" })).await.unwrap();
        let pomos = online.rpc("pomos.list", json!({})).await.unwrap();
        assert_eq!(pomos[0]["focus"]["source"]["name"], "Named abc123");
        assert_eq!(pomos[0]["recharge"]["source"]["image_url"], "https://i.scdn.co/image/abc123");

        // And a name that is known is not lost when Spotify cannot be asked.
        let offline = App::new(AppOptions { describe: Some(Arc::new(|_| None)), ..options(&dir) });
        let kept = offline.rpc("music.add", json!({ "link": "spotify:playlist:abc123" })).await.unwrap();
        assert_eq!(kept["source"]["name"], "Named abc123");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What `on_this_mac` is told about the Spotify app.
    #[derive(Clone, Copy)]
    struct Local {
        /// How starting it goes. When it starts, it is open three seconds later.
        launch: Launch,
        /// Whether dialedin opens it when music should play.
        auto: bool,
    }

    /// An app like the real one, on a simulated Spotify. Also tells how many
    /// times the Spotify app was asked to start, and what was opened.
    async fn on_this_mac(local: Local) -> (App, Arc<Sim>, Arc<Mutex<u32>>, Arc<Mutex<Vec<String>>>, PathBuf) {
        let dir = std::env::temp_dir().join(crate::util::new_id("dialedin-app"));
        let clock = Clock::virtual_now(1.0);
        let sim = Arc::new(Sim::new(clock.clone(), 7));
        let launches = Arc::new(Mutex::new(0));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let (starts, count, links) = (sim.clone(), launches.clone(), opened.clone());
        let app = App::new(AppOptions {
            open_url: Arc::new(move |url| links.lock().unwrap().push(url.to_string())),
            launch_spotify: Arc::new(move || {
                *count.lock().unwrap() += 1;
                if local.launch == Launch::Started {
                    starts.open_in(3_000);
                }
                local.launch
            }),
            ..options(&dir)
        });
        let settings = Settings { launch_spotify: local.auto, ..Settings::default() };
        app.rpc("settings.set", json!({ "settings": settings })).await.unwrap();
        app.install(sim.clone(), clock, None).await;
        (app, sim, launches, opened, dir)
    }

    /// A session of one long pomo on the simulated Spotify's first playlist.
    fn plan(sim: &Sim) -> Value {
        let playlist = json!(sim.shelf()[1]);
        let mut pomo = pomo_playing(&playlist, &playlist)["pomo"].clone();
        pomo["id"] = json!("p1");
        json!({ "plan": { "pomos": [pomo] } })
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_spotify_is_opened_when_a_session_starts() {
        let (app, sim, launches, _, dir) = on_this_mac(Local { launch: Launch::Started, auto: true }).await;
        sim.quit();
        app.rpc("session.start", plan(&sim)).await.unwrap();
        assert_eq!(*launches.lock().unwrap(), 1);
        tokio::time::sleep(Duration::from_secs(6)).await;
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!(snap["session"]["status"], "running");
        assert_eq!((&snap["playback"]["is_playing"], &snap["notice"]), (&json!(true), &Value::Null));
        // The block began when its music did, not while Spotify was starting.
        let started = snap["session"]["started_at_ms"].as_i64().unwrap();
        assert!(snap["now_ms"].as_i64().unwrap() - started < 8_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn a_spotify_that_is_quit_in_a_session_is_opened_again_and_plays_on() {
        let (app, sim, launches, _, dir) = on_this_mac(Local { launch: Launch::Started, auto: true }).await;
        app.rpc("session.start", plan(&sim)).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(*launches.lock().unwrap(), 0);
        sim.quit();
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert_eq!(*launches.lock().unwrap(), 1, "once, however often the music is tried");
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!((&snap["playback"]["is_playing"], &snap["notice"]), (&json!(true), &Value::Null));
        assert_eq!(snap["session"]["current"], 0, "the block went on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn spotify_stays_closed_for_someone_who_turned_that_off() {
        let (app, sim, launches, _, dir) = on_this_mac(Local { launch: Launch::Started, auto: false }).await;
        sim.quit();
        let err = app.rpc("session.start", plan(&sim)).await.unwrap_err();
        assert_eq!((err.code.as_str(), err.message.as_str()), ("not_running", "Spotify is not open on this Mac."));
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(*launches.lock().unwrap(), 0);
        // The button in the app still opens it.
        app.rpc("spotify.launch", json!({})).await.unwrap();
        assert_eq!(*launches.lock().unwrap(), 1);
        tokio::time::sleep(Duration::from_secs(4)).await;
        app.rpc("session.start", plan(&sim)).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn a_spotify_that_is_missing_or_may_not_be_controlled_is_said_plainly() {
        let (app, sim, _, _, dir) = on_this_mac(Local { launch: Launch::Missing, auto: true }).await;
        sim.quit();
        assert_eq!(app.rpc("session.start", plan(&sim)).await.unwrap_err().code, "no_spotify_app");
        assert_eq!(app.rpc("spotify.launch", json!({})).await.unwrap_err().code, "no_spotify_app");

        // Open, and macOS does not let dialedin control it.
        let (app, sim, launches, _, dir2) = on_this_mac(Local { launch: Launch::Running, auto: true }).await;
        sim.allow(false);
        let err = app.rpc("session.start", plan(&sim)).await.unwrap_err();
        assert_eq!(err.code, "not_allowed");
        assert!(err.message.contains("Automation"), "{}", err.message);
        assert_eq!(*launches.lock().unwrap(), 0);
        tokio::time::sleep(Duration::from_secs(5)).await;
        let snap = app.rpc("app.snapshot", json!({})).await.unwrap();
        assert_eq!((&snap["notice"]["code"], &snap["session"]), (&json!("not_allowed"), &Value::Null));
        // Allowed in System Settings: the notice goes away by itself.
        sim.allow(true);
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(app.rpc("app.snapshot", json!({})).await.unwrap()["notice"], Value::Null);
        for d in [dir, dir2] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn music_opens_in_spotify_by_its_own_address() {
        let (app, _, _, opened, dir) = on_this_mac(Local { launch: Launch::Running, auto: true }).await;
        app.rpc("music.add", json!({ "link": "https://open.spotify.com/artist/abc123" })).await.unwrap();
        app.rpc("music.open", json!({ "uri": "spotify:artist:abc123" })).await.unwrap();
        app.rpc("music.open", json!({ "uri": LIKED_URI })).await.unwrap();
        // Music a pomo still plays opens too, once it is off the list.
        app.rpc("music.open", json!({ "uri": "spotify:album:xyz" })).await.unwrap();
        for uri in [SILENCE_URI, "spotify:track:abc", "https://example.com/"] {
            assert_eq!(app.rpc("music.open", json!({ "uri": uri })).await.unwrap_err().code, "invalid", "{uri}");
        }
        assert_eq!(
            *opened.lock().unwrap(),
            ["spotify:artist:abc123", "spotify:collection:tracks", "spotify:album:xyz"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn only_known_places_can_be_opened() {
        let (app, dir) = app();
        for url in [
            "https://open.spotify.com/playlist/abc",
            "https://en.wikipedia.org/wiki/Pomodoro_Technique",
            "https://en.wikipedia.org/wiki/Cal_Newport#Attention_management",
            "https://www.paulgraham.com/makersschedule.html",
            "spotify:",
            "spotify:playlist:37i9dQZF1DX8NTLI2TtZa6",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation",
        ] {
            app.rpc("app.open", json!({ "url": url })).await.unwrap();
        }
        for url in [
            "https://example.com/",
            "file:///etc/passwd",
            "https://en.wikipedia.org.example.com/",
            "spotify:playlist:abc def",
            "spotify:../x",
            "x-apple.systempreferences:com.apple.preference.security",
            "-a Calculator",
        ] {
            assert!(app.rpc("app.open", json!({ "url": url })).await.is_err(), "{url}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
