//! The session engine.
//!
//! One async task owns all playback state. It mirrors what Spotify is doing
//! (by polling, and by predicting when the current song ends), runs the active
//! session, and publishes snapshots for the UI.
//!
//! Design in one line: **Spotify drives, DialedIn lands.** A block plays its
//! playlist as a normal Spotify context, so shuffle, repeat and skipping behave
//! exactly as people expect, from any device or media key. The engine only
//! decides where each block ends (see `landing`) and switches context there.

use crate::clock::Clock;
use crate::landing::{self, Cand, LandingInput, LandingPlan, Tolerance, Window};
use crate::model::*;
use crate::schedule::{self, PhaseSpec};
use crate::spotify::*;
use crate::util::Rng;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::result::Result;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// Poll cadence in clock millis.
const POLL_SESSION_MS: i64 = 5_000;
const POLL_IDLE_MS: i64 = 8_000;
const POLL_HIDDEN_MS: i64 = 30_000;
/// A landing track is queued only this close to the end of the current song,
/// so a skip does not burn it.
const QUEUE_AHEAD_MS: i64 = 60_000;
/// Landing tracks longer than this are not considered.
const MAX_LANDING_MS: i64 = 15 * 60_000;
/// After our own play command, ignore "not playing" for this long.
const GRACE_MS: i64 = 4_000;
/// Liked Songs are played as an explicit list; this is how many we send.
const LIKED_BATCH: usize = 200;

#[derive(Debug, Clone)]
pub enum Command {
    Refresh,
    SetVisible(bool),
    UpdateSettings(Settings),
    PlaySource {
        source: Source,
        order: Option<PlayOrder>,
        track_uri: Option<String>,
    },
    Pause,
    Resume,
    Next,
    Previous,
    Seek(i64),
    Volume(u8),
    Shuffle(bool),
    Repeat(RepeatMode),
    Transfer(String),
    QueueAdd(String),
    Start(StackPlan),
    /// Add more splits to the end of the running stack.
    Append(Vec<StackEntry>),
    Stop,
    SkipPhase,
    Extend(i64),
    SetSource {
        kind: PhaseKind,
        source: Source,
        order: Option<PlayOrder>,
    },
    Dismiss,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum EngineError {
    #[error("{0}")]
    Spotify(#[from] SpotifyError),
    #[error("{0}")]
    Locked(String),
    #[error("{0}")]
    Invalid(String),
    #[error("The engine has stopped.")]
    Gone,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    /// The stack is over: ring the bell.
    Bell,
    PhaseChanged {
        kind: PhaseKind,
        split_name: String,
        source_name: String,
        index: usize,
    },
    SessionDone,
    Toast {
        level: String,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Running,
    Paused,
    WindDown,
    Done,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LandingMode {
    /// Too early to say where the block ends.
    Open,
    /// Ends when the current song does.
    TrackEnd,
    /// Ends after the next song.
    AfterNext,
    /// A landing track will be queued (or was) and the block ends after it.
    Landing,
    /// Ends in the middle of a song with a short fade.
    Cut,
    /// Last block: fades out to the bell.
    Final,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct LandingView {
    pub mode: LandingMode,
    pub at_ms: Option<i64>,
    pub track_uri: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PhaseView {
    pub index: usize,
    pub entry: usize,
    pub round: u32,
    pub split_name: String,
    pub kind: PhaseKind,
    pub source: Source,
    pub order: PlayOrder,
    pub nominal_ms: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    /// "done", "current" or "upcoming".
    pub state: &'static str,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SessionView {
    pub id: u64,
    pub status: SessionStatus,
    pub phases: Vec<PhaseView>,
    pub current: usize,
    pub started_at_ms: i64,
    pub ends_at_ms: i64,
    pub anchored: bool,
    /// Target end of the current block.
    pub target_ms: i64,
    pub window: Window,
    pub landing: LandingView,
    /// True while a focus block runs: its music cannot be swapped.
    pub locked: bool,
    pub paused_since_ms: Option<i64>,
    pub wind_down_from_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Notice {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct SnapshotCore {
    pub playback: Option<Playback>,
    pub upcoming: Vec<Track>,
    pub devices: Vec<Device>,
    pub session: Option<SessionView>,
    pub notice: Option<Notice>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Snapshot {
    pub seq: u64,
    pub now_ms: i64,
    /// Clock millis per real milli (1 unless demo mode is sped up).
    pub rate: f64,
    #[serde(flatten)]
    pub core: SnapshotCore,
}

struct Msg {
    cmd: Command,
    reply: oneshot::Sender<Result<(), EngineError>>,
}

#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<Msg>,
    snapshot: watch::Receiver<Arc<Snapshot>>,
    events: broadcast::Sender<EngineEvent>,
}

impl EngineHandle {
    pub async fn send(&self, cmd: Command) -> Result<(), EngineError> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Msg { cmd, reply }).await.map_err(|_| EngineError::Gone)?;
        rx.await.map_err(|_| EngineError::Gone)?
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.snapshot.clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FadeKind {
    Cut,
    WindDown,
}

#[derive(Clone, Debug)]
struct Fade {
    kind: FadeKind,
    from: u8,
    to: u8,
    start_ms: i64,
    end_ms: i64,
    step_ms: i64,
    next_step_ms: i64,
    last_sent: Option<u8>,
}

struct PhaseRt {
    spec: PhaseSpec,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
}

struct Session {
    id: u64,
    phases: Vec<PhaseRt>,
    idx: usize,
    status: SessionStatus,
    anchor_ms: Option<i64>,
    started_at_ms: i64,
    target_ms: i64,
    window: Window,
    plan: LandingPlan,
    /// Landing track we queued that has not started playing yet.
    pending: Option<Cand>,
    switch_at_ms: Option<i64>,
    cut: bool,
    fade: Option<Fade>,
    paused_since_ms: Option<i64>,
    paused_by_user: bool,
    grace_until_ms: i64,
    precision_done: bool,
    /// Blocks failed to start (network, no device): try again at this time.
    restart_at_ms: Option<i64>,
    seen: Vec<Cand>,
    played: HashSet<String>,
    last_uri: Option<String>,
    wind_from_ms: Option<i64>,
    /// Next moment the timeline itself needs attention (wind-down start, end).
    deadline_ms: Option<i64>,
    /// When to verify that shuffle and repeat took effect for this block.
    modes_check_at_ms: Option<i64>,
}

pub struct Engine {
    api: Arc<dyn SpotifyApi>,
    clock: Clock,
    rx: mpsc::Receiver<Msg>,
    snap_tx: watch::Sender<Arc<Snapshot>>,
    events: broadcast::Sender<EngineEvent>,
    settings: Settings,
    tol: Tolerance,
    rng: Rng,
    playback: Option<Playback>,
    upcoming: Vec<Track>,
    devices: Vec<Device>,
    notice: Option<Notice>,
    visible: bool,
    next_sync_ms: i64,
    last_ok_sync_ms: i64,
    devices_at_ms: i64,
    queue_stale: bool,
    backoff_until_ms: i64,
    seq: u64,
    last_core: Option<SnapshotCore>,
    last_publish_ms: i64,
    session: Option<Session>,
    liked: Option<Vec<Track>>,
    cursors: HashMap<String, String>,
    next_session_id: u64,
}

/// Start the engine task and return a handle to it.
pub fn spawn(api: Arc<dyn SpotifyApi>, clock: Clock, settings: Settings) -> EngineHandle {
    let (tx, rx) = mpsc::channel(64);
    let (snap_tx, snapshot) = watch::channel(Arc::new(Snapshot { rate: clock.rate(), ..Default::default() }));
    let (events, _) = broadcast::channel(64);
    let engine = Engine {
        api,
        clock,
        rx,
        snap_tx,
        events: events.clone(),
        settings,
        tol: Tolerance::default(),
        rng: Rng::from_os(),
        playback: None,
        upcoming: Vec::new(),
        devices: Vec::new(),
        notice: None,
        visible: true,
        next_sync_ms: 0,
        last_ok_sync_ms: 0,
        devices_at_ms: i64::MIN / 2,
        queue_stale: true,
        backoff_until_ms: 0,
        seq: 0,
        last_core: None,
        last_publish_ms: 0,
        session: None,
        liked: None,
        cursors: HashMap::new(),
        next_session_id: 1,
    };
    tokio::spawn(engine.run());
    EngineHandle { tx, snapshot, events }
}

fn cand(t: &Track) -> Cand {
    Cand { uri: t.uri.clone(), duration_ms: t.duration_ms }
}

impl Engine {
    async fn run(mut self) {
        self.sync().await;
        self.publish();
        loop {
            let wait = self.wait_ms();
            tokio::select! {
                biased;
                msg = self.rx.recv() => {
                    let Some(msg) = msg else { break };
                    let res = self.handle(msg.cmd).await;
                    if let Err(e) = &res {
                        tracing::debug!("command failed: {e}");
                    }
                    let _ = msg.reply.send(res);
                }
                _ = self.clock.sleep_ms(wait) => {}
            }
            self.tick().await;
            self.publish();
        }
    }

    /// Millis until something needs attention, at most one second.
    fn wait_ms(&self) -> i64 {
        let now = self.clock.now_ms();
        let mut at = self.next_sync_ms.max(self.backoff_until_ms);
        if let Some(s) = &self.session {
            let live = matches!(s.status, SessionStatus::Running | SessionStatus::WindDown);
            let mut consider = |t: Option<i64>| {
                if let Some(t) = t {
                    at = at.min(t);
                }
            };
            if live {
                consider(s.switch_at_ms);
                consider(s.fade.as_ref().map(|f| f.next_step_ms));
            }
            if !s.paused_by_user && s.status != SessionStatus::Done {
                consider(s.restart_at_ms);
            }
            consider(s.deadline_ms);
        }
        (at - now).clamp(10, 1_000)
    }

    async fn tick(&mut self) {
        let now = self.clock.now_ms();
        if now >= self.next_sync_ms && now >= self.backoff_until_ms {
            self.sync().await;
        }
        if let Some(mut s) = self.session.take() {
            self.drive(&mut s).await;
            self.session = Some(s);
        }
    }

    // ------------------------------------------------------------------
    // Mirroring Spotify
    // ------------------------------------------------------------------

    fn soon(&mut self, ms: i64) {
        let at = self.clock.now_ms() + ms;
        if at < self.next_sync_ms {
            self.next_sync_ms = at;
        }
    }

    async fn sync(&mut self) {
        let prev_uri = self.current_uri();
        let prev_progress = self.playback.as_ref().map(|p| p.progress_ms);
        match self.api.playback().await {
            Ok(pb) => {
                let now = self.clock.now_ms();
                self.last_ok_sync_ms = now;
                self.playback = pb.map(|mut p| {
                    p.fetched_at_ms = now;
                    p
                });
                let uri = self.current_uri();
                let restarted = uri.is_some()
                    && uri == prev_uri
                    && matches!((prev_progress, self.playback.as_ref()), (Some(a), Some(p)) if p.progress_ms + 5_000 < a);
                if uri != prev_uri || restarted {
                    self.queue_stale = true;
                    self.on_track_change(uri, prev_uri);
                }
                match &self.notice {
                    Some(n) if n.code == "no_device" && self.playback.is_some() => self.notice = None,
                    Some(n) if matches!(n.code.as_str(), "network" | "rate_limited" | "error") => self.notice = None,
                    _ => {}
                }
            }
            Err(e) => self.problem(e),
        }
        if self.queue_stale && self.playback.is_some() {
            match self.api.queue().await {
                Ok(q) => {
                    self.upcoming = q.upcoming;
                    self.queue_stale = false;
                    self.absorb_queue();
                }
                Err(e) => self.problem(e),
            }
        } else if self.playback.is_none() {
            self.upcoming.clear();
        }
        let now = self.clock.now_ms();
        if (self.playback.is_none() && now - self.devices_at_ms > 15_000) || now - self.devices_at_ms > 60_000 {
            self.devices_at_ms = now;
            match self.api.devices().await {
                Ok(d) => self.devices = d,
                Err(e) => self.problem(e),
            }
        }
        self.schedule_sync();
    }

    fn schedule_sync(&mut self) {
        let now = self.clock.now_ms();
        let live = self.session.as_ref().is_some_and(|s| s.status != SessionStatus::Done);
        let base = if live {
            POLL_SESSION_MS
        } else if self.visible {
            POLL_IDLE_MS
        } else {
            POLL_HIDDEN_MS
        };
        let mut next = now + base;
        if let Some(end) = self.playback.as_ref().and_then(|p| p.track_end_ms()) {
            let boundary = end + 400;
            if boundary > now && boundary < next {
                next = boundary;
            }
        }
        self.next_sync_ms = next;
    }

    fn current_uri(&self) -> Option<String> {
        self.playback.as_ref().and_then(|p| p.item.as_ref()).map(|t| t.uri.clone())
    }

    fn on_track_change(&mut self, uri: Option<String>, prev: Option<String>) {
        if let Some(s) = &mut self.session {
            if let Some(p) = prev {
                s.played.insert(p);
            }
            if let (Some(c), Some(u)) = (&s.pending, &uri)
                && &c.uri == u
            {
                s.pending = None;
            }
            s.last_uri = uri;
            s.precision_done = false;
        }
    }

    /// Remember tracks seen in the queue as landing candidates.
    fn absorb_queue(&mut self) {
        let Some(s) = &mut self.session else { return };
        for t in &self.upcoming {
            if t.duration_ms >= 30_000 && !s.seen.iter().any(|c| c.uri == t.uri) {
                s.seen.push(cand(t));
            }
        }
        if s.seen.len() > 80 {
            let drop = s.seen.len() - 80;
            s.seen.drain(0..drop);
        }
        // A queued landing track that is no longer upcoming was consumed.
        if let Some(p) = &s.pending {
            let is_current = self.playback.as_ref().and_then(|pb| pb.item.as_ref()).is_some_and(|t| t.uri == p.uri);
            if is_current || !self.upcoming.iter().any(|t| t.uri == p.uri) {
                s.pending = None;
            }
        }
    }

    fn problem(&mut self, e: SpotifyError) {
        let now = self.clock.now_ms();
        let code = match &e {
            SpotifyError::Unauthorized => "unauthorized",
            SpotifyError::PremiumRequired => "premium",
            SpotifyError::NoDevice => "no_device",
            SpotifyError::RateLimited(secs) => {
                self.backoff_until_ms = now + (*secs as i64).clamp(1, 120) * 1000;
                "rate_limited"
            }
            SpotifyError::Network(_) => "network",
            _ => "error",
        };
        let n = Notice { code: code.to_string(), message: e.to_string() };
        if self.notice.as_ref() != Some(&n) {
            tracing::warn!("spotify: {e}");
            self.notice = Some(n);
        }
    }

    fn toast(&self, level: &str, message: impl Into<String>) {
        let _ = self.events.send(EngineEvent::Toast { level: level.into(), message: message.into() });
    }

    fn volume(&self) -> Option<u8> {
        let d = &self.playback.as_ref()?.device;
        if d.supports_volume { d.volume_percent } else { None }
    }

    fn mirror_volume(&mut self, v: u8) {
        if let Some(p) = &mut self.playback {
            p.device.volume_percent = Some(v);
        }
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    async fn handle(&mut self, cmd: Command) -> Result<(), EngineError> {
        match cmd {
            Command::Refresh => {
                self.queue_stale = true;
                self.devices_at_ms = i64::MIN / 2;
                self.sync().await;
            }
            Command::SetVisible(v) => {
                self.visible = v;
                if v {
                    self.soon(0);
                }
            }
            Command::UpdateSettings(s) => self.settings = s,
            Command::PlaySource { source, order, track_uri } => self.play_source(source, order, track_uri).await?,
            Command::Pause => {
                self.api.pause().await?;
                let now = self.clock.now_ms();
                if let Some(p) = &mut self.playback {
                    p.progress_ms = p.progress_at(now);
                    p.fetched_at_ms = now;
                    p.is_playing = false;
                }
                if let Some(s) = &mut self.session
                    && s.status == SessionStatus::Running
                {
                    s.status = SessionStatus::Paused;
                    s.paused_since_ms = Some(now);
                    s.paused_by_user = true;
                    s.grace_until_ms = now + GRACE_MS;
                }
                self.soon(700);
            }
            Command::Resume => self.resume().await?,
            Command::Next => {
                self.api.next().await?;
                self.queue_stale = true;
                self.soon(350);
            }
            Command::Previous => {
                self.api.previous().await?;
                self.queue_stale = true;
                self.soon(350);
            }
            Command::Seek(ms) => {
                self.api.seek(ms).await?;
                self.soon(300);
            }
            Command::Volume(v) => {
                let v = v.min(100);
                self.api.set_volume(v).await?;
                self.mirror_volume(v);
                if let Some(s) = &mut self.session
                    && let Some(f) = &mut s.fade
                {
                    f.from = v;
                }
            }
            Command::Shuffle(on) => {
                self.api.set_shuffle(on).await?;
                if let Some(p) = &mut self.playback {
                    p.shuffle = on;
                }
                if let Some(s) = &mut self.session
                    && s.status != SessionStatus::Done
                {
                    s.phases[s.idx].spec.order = if on { PlayOrder::Shuffle } else { PlayOrder::InOrder };
                }
                self.queue_stale = true;
                self.soon(500);
            }
            Command::Repeat(mode) => {
                self.api.set_repeat(mode).await?;
                if let Some(p) = &mut self.playback {
                    p.repeat = mode;
                }
                self.queue_stale = true;
                self.soon(500);
            }
            Command::Transfer(id) => {
                self.api.transfer(&id, true).await?;
                self.devices_at_ms = i64::MIN / 2;
                self.soon(900);
            }
            Command::QueueAdd(uri) => {
                self.api.add_to_queue(&uri).await?;
                self.queue_stale = true;
                self.soon(400);
            }
            Command::Start(plan) => self.start(plan).await?,
            Command::Append(entries) => {
                let Some(s) = &mut self.session else {
                    return Err(EngineError::Invalid("No session is running.".into()));
                };
                if matches!(s.status, SessionStatus::Done | SessionStatus::WindDown) {
                    return Err(EngineError::Invalid("This stack is already ending. Start a new one instead.".into()));
                }
                let plan = StackPlan { entries, finish_at_ms: None };
                validate_plan(&plan).map_err(EngineError::Invalid)?;
                let first_entry = s.phases.iter().map(|p| p.spec.entry).max().unwrap_or(0) + 1;
                for mut spec in schedule::expand(&plan) {
                    spec.index = s.phases.len();
                    spec.entry += first_entry;
                    s.phases.push(PhaseRt { spec, start_ms: None, end_ms: None });
                }
            }
            Command::Stop => {
                if let Some(s) = self.session.take()
                    && let Some(f) = &s.fade
                {
                    let _ = self.api.set_volume(f.from).await;
                    self.mirror_volume(f.from);
                }
            }
            Command::SkipPhase => {
                let Some(mut s) = self.session.take() else {
                    return Err(EngineError::Invalid("No session is running.".into()));
                };
                if s.status != SessionStatus::Done {
                    if s.idx + 1 >= s.phases.len() {
                        self.finish(&mut s, false).await;
                    } else {
                        if s.status == SessionStatus::Paused {
                            s.status = SessionStatus::Running;
                            s.paused_since_ms = None;
                        }
                        self.advance(&mut s).await;
                    }
                }
                self.session = Some(s);
            }
            Command::Extend(ms) => {
                let Some(s) = &mut self.session else {
                    return Err(EngineError::Invalid("No session is running.".into()));
                };
                if s.anchor_ms.is_some() {
                    return Err(EngineError::Invalid("This stack has a fixed finish time.".into()));
                }
                s.target_ms += ms;
                s.switch_at_ms = None;
            }
            Command::SetSource { kind, source, order } => self.set_source(kind, source, order).await?,
            Command::Dismiss => {
                if self.session.as_ref().is_some_and(|s| s.status == SessionStatus::Done) {
                    self.session = None;
                }
            }
        }
        Ok(())
    }

    fn focus_lock(&self) -> Option<String> {
        let s = self.session.as_ref()?;
        let p = &s.phases.get(s.idx)?.spec;
        (s.status != SessionStatus::Done && p.kind == PhaseKind::Focus).then(|| p.source.name.clone())
    }

    async fn play_source(
        &mut self,
        source: Source,
        order: Option<PlayOrder>,
        track_uri: Option<String>,
    ) -> Result<(), EngineError> {
        if let Some(name) = self.focus_lock() {
            return Err(EngineError::Locked(format!(
                "Focus is locked to \"{name}\". You can skip songs or queue from it until the block ends."
            )));
        }
        let shuffle = match order {
            Some(o) => o == PlayOrder::Shuffle,
            None => self.playback.as_ref().map(|p| p.shuffle).unwrap_or(false),
        };
        let mut req = match source.kind {
            SourceKind::Liked => {
                let mut uris: Vec<String> = self.liked_tracks().await?.iter().map(|t| t.uri.clone()).collect();
                if let Some(u) = &track_uri
                    && let Some(i) = uris.iter().position(|x| x == u)
                {
                    uris.rotate_left(i);
                }
                uris.truncate(LIKED_BATCH);
                PlayRequest::tracks(uris)
            }
            _ => {
                let mut r = PlayRequest::context(source.uri.clone());
                if source.kind != SourceKind::Artist
                    && let Some(u) = &track_uri
                {
                    r.offset = Some(Offset::Uri(u.clone()));
                }
                r
            }
        };
        if source.kind == SourceKind::Artist {
            req.offset = None;
        }
        self.play_with_fallback(req).await?;
        if order.is_some() {
            let _ = self.api.set_shuffle(shuffle).await;
        }
        // During a rest block, playing something else just changes what the
        // rest of this block sounds like.
        if let Some(s) = &mut self.session
            && s.status != SessionStatus::Done
        {
            let now = self.clock.now_ms();
            s.phases[s.idx].spec.source = source;
            s.grace_until_ms = now + GRACE_MS;
            s.seen.clear();
            if s.status == SessionStatus::Paused {
                Self::resume_clock(s, now);
            }
        }
        self.queue_stale = true;
        self.soon(600);
        Ok(())
    }

    async fn resume(&mut self) -> Result<(), EngineError> {
        let needs_restart = self.session.as_ref().is_some_and(|s| s.restart_at_ms.is_some());
        if needs_restart {
            if let Some(mut s) = self.session.take() {
                let r = self.begin_phase(&mut s).await;
                if r.is_ok() {
                    s.status = SessionStatus::Running;
                    s.paused_since_ms = None;
                }
                self.session = Some(s);
                r?;
            }
            return Ok(());
        }
        self.play_with_fallback(PlayRequest::resume()).await?;
        let now = self.clock.now_ms();
        if let Some(p) = &mut self.playback {
            p.fetched_at_ms = now;
            p.is_playing = true;
        }
        if let Some(s) = &mut self.session
            && s.status == SessionStatus::Paused
        {
            Self::resume_clock(s, now);
        }
        self.soon(700);
        Ok(())
    }

    /// Bookkeeping when a paused session continues.
    fn resume_clock(s: &mut Session, now: i64) {
        let since = s.paused_since_ms.take().unwrap_or(now);
        match s.anchor_ms {
            None => s.target_ms += now - since,
            Some(_) => {
                let left = (s.target_ms - since).max(0);
                let later: i64 = s.phases[s.idx + 1..].iter().map(|p| p.spec.nominal_ms).sum();
                s.target_ms = schedule::target_end(now, left, later, s.anchor_ms);
            }
        }
        s.status = SessionStatus::Running;
        s.paused_by_user = false;
        s.switch_at_ms = None;
        s.grace_until_ms = now + GRACE_MS;
    }

    async fn play_with_fallback(&mut self, mut req: PlayRequest) -> Result<(), SpotifyError> {
        if self.playback.is_none() && req.device_id.is_none() {
            req.device_id = self.pick_device().await?;
        }
        match self.api.play(req.clone()).await {
            Ok(()) => Ok(()),
            Err(SpotifyError::NoDevice) => {
                self.playback = None;
                req.device_id = self.pick_device().await?;
                if req.device_id.is_none() {
                    return Err(SpotifyError::NoDevice);
                }
                self.api.play(req).await
            }
            Err(e @ (SpotifyError::Unauthorized | SpotifyError::PremiumRequired | SpotifyError::RateLimited(_))) => {
                Err(e)
            }
            Err(e) if req.offset.is_some() => {
                // A stale offset (playlist changed) should not block playback.
                tracing::debug!("play with offset failed ({e}); retrying from the top");
                req.offset = None;
                self.api.play(req).await
            }
            Err(e) => Err(e),
        }
    }

    async fn pick_device(&mut self) -> Result<Option<String>, SpotifyError> {
        let devices = self.api.devices().await?;
        self.devices_at_ms = self.clock.now_ms();
        self.devices = devices;
        let pick = self
            .devices
            .iter()
            .find(|d| d.is_active)
            .or_else(|| self.devices.iter().find(|d| d.kind.eq_ignore_ascii_case("computer") && !d.is_restricted))
            .or_else(|| self.devices.iter().find(|d| !d.is_restricted));
        match pick {
            Some(d) => Ok(Some(d.id.clone())),
            None => Err(SpotifyError::NoDevice),
        }
    }

    async fn liked_tracks(&mut self) -> Result<Vec<Track>, SpotifyError> {
        if let Some(l) = &self.liked {
            return Ok(l.clone());
        }
        let mut all = Vec::new();
        let mut offset = 0;
        loop {
            let page = self.api.liked_tracks(offset, 50).await?;
            let n = page.items.len() as u32;
            all.extend(page.items.into_iter().filter(|t| t.playable));
            offset += n;
            if n == 0 || page.next.is_none() || all.len() >= 600 {
                break;
            }
        }
        if all.is_empty() {
            return Err(SpotifyError::NotFound);
        }
        self.liked = Some(all.clone());
        Ok(all)
    }

    // ------------------------------------------------------------------
    // Session lifecycle
    // ------------------------------------------------------------------

    async fn start(&mut self, plan: StackPlan) -> Result<(), EngineError> {
        validate_plan(&plan).map_err(EngineError::Invalid)?;
        let now = self.clock.now_ms();
        if let Some(a) = plan.finish_at_ms
            && a < now + 120_000
        {
            return Err(EngineError::Invalid("Pick a finish time at least 2 minutes from now.".into()));
        }
        let phases: Vec<PhaseRt> =
            schedule::expand(&plan).into_iter().map(|spec| PhaseRt { spec, start_ms: None, end_ms: None }).collect();
        if phases.is_empty() {
            return Err(EngineError::Invalid("This stack has nothing to play.".into()));
        }
        // Restore the volume if an earlier session was fading.
        if let Some(old) = self.session.take()
            && let Some(f) = &old.fade
        {
            let _ = self.api.set_volume(f.from).await;
            self.mirror_volume(f.from);
        }
        let mut s = Session {
            id: self.next_session_id,
            phases,
            idx: 0,
            status: SessionStatus::Running,
            anchor_ms: plan.finish_at_ms,
            started_at_ms: now,
            target_ms: now,
            window: Window { early_ms: 0, late_ms: 0 },
            plan: LandingPlan::Continue,
            pending: None,
            switch_at_ms: None,
            cut: false,
            fade: None,
            paused_since_ms: None,
            paused_by_user: false,
            grace_until_ms: 0,
            precision_done: false,
            restart_at_ms: None,
            seen: Vec::new(),
            played: HashSet::new(),
            last_uri: self.current_uri(),
            wind_from_ms: None,
            deadline_ms: None,
            modes_check_at_ms: None,
        };
        self.next_session_id += 1;
        self.begin_phase(&mut s).await?;
        self.session = Some(s);
        Ok(())
    }

    /// Start playing the block at `s.idx` and set its target.
    async fn begin_phase(&mut self, s: &mut Session) -> Result<(), SpotifyError> {
        let now = self.clock.now_ms();
        let spec = s.phases[s.idx].spec.clone();
        let later: i64 = s.phases[s.idx + 1..].iter().map(|p| p.spec.nominal_ms).sum();
        s.target_ms = schedule::target_end(now, spec.nominal_ms, later, s.anchor_ms);
        s.window = self.tol.window(s.target_ms - now);
        s.phases[s.idx].start_ms = Some(now);
        s.plan = LandingPlan::Continue;
        s.switch_at_ms = None;
        s.cut = false;
        s.precision_done = false;
        s.seen.clear();
        s.played.clear();
        s.restart_at_ms = None;

        let stale_landing = s.pending.take().is_some();
        let result = self.play_phase(&spec, stale_landing).await;
        match &result {
            Ok(()) => {
                s.grace_until_ms = self.clock.now_ms() + GRACE_MS;
                s.modes_check_at_ms = Some(self.clock.now_ms() + 2_500);
                self.queue_stale = true;
                self.soon(800);
                let _ = self.events.send(EngineEvent::PhaseChanged {
                    kind: spec.kind,
                    split_name: spec.split_name.clone(),
                    source_name: spec.source.name.clone(),
                    index: spec.index,
                });
            }
            Err(e) => {
                // Keep the session; retry shortly (or when the person resumes).
                self.problem(e.clone());
                self.toast("error", format!("Could not start the next block: {e}"));
                s.restart_at_ms = Some(now + 5_000);
            }
        }
        result
    }

    async fn play_phase(&mut self, spec: &PhaseSpec, stale_landing: bool) -> Result<(), SpotifyError> {
        if stale_landing {
            // A queued landing track never played. The queue cannot be edited,
            // so step onto it; the play command below replaces it at once.
            let _ = self.api.next().await;
        }
        let shuffle = spec.order == PlayOrder::Shuffle;
        let req = match spec.source.kind {
            SourceKind::Liked => {
                let tracks = self.liked_tracks().await?;
                let mut uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                if shuffle {
                    self.rng.shuffle(&mut uris);
                } else if let Some(c) = self.cursors.get(&spec.source.uri)
                    && let Some(i) = uris.iter().position(|u| u == c)
                {
                    uris.rotate_left(i);
                }
                uris.truncate(LIKED_BATCH);
                PlayRequest::tracks(uris)
            }
            SourceKind::Artist => PlayRequest::context(spec.source.uri.clone()),
            SourceKind::Playlist | SourceKind::Album => {
                let mut r = PlayRequest::context(spec.source.uri.clone());
                if shuffle {
                    if let Some(total) = spec.source.total.filter(|t| *t > 1) {
                        r.offset = Some(Offset::Position(self.rng.below(total as usize) as u32));
                    }
                } else if let Some(c) = self.cursors.get(&spec.source.uri) {
                    r.offset = Some(Offset::Uri(c.clone()));
                }
                r
            }
        };
        self.play_with_fallback(req).await?;
        // Shuffle and repeat are set after playback starts so they also work
        // on a device that was idle a moment ago.
        let known = self.playback.as_ref().map(|p| (p.shuffle, p.repeat));
        if known.map(|k| k.0) != Some(shuffle)
            && let Err(e) = self.api.set_shuffle(shuffle).await
        {
            tracing::debug!("set_shuffle failed: {e}");
        }
        if known.map(|k| k.1) != Some(RepeatMode::Context)
            && let Err(e) = self.api.set_repeat(RepeatMode::Context).await
        {
            tracing::debug!("set_repeat failed: {e}");
        }
        if let Some(p) = &mut self.playback {
            p.shuffle = shuffle;
            p.repeat = RepeatMode::Context;
        }
        Ok(())
    }

    /// Remember where an in-order source stopped so the next block resumes there.
    fn save_cursor(&mut self, s: &Session, clean: bool) {
        let spec = &s.phases[s.idx].spec;
        if spec.order != PlayOrder::InOrder {
            return;
        }
        // After a clean ending the next context track is where we resume; after
        // a cut, the interrupted song starts again.
        let resume = if clean { self.upcoming.first().map(|t| t.uri.clone()) } else { None };
        if let Some(uri) = resume.or_else(|| self.current_uri()) {
            self.cursors.insert(spec.source.uri.clone(), uri);
        }
    }

    /// End the current block and start the next one.
    async fn advance(&mut self, s: &mut Session) {
        let now = self.clock.now_ms();
        s.phases[s.idx].end_ms = Some(now);
        self.save_cursor(s, !s.cut);
        let restore = s.fade.take().map(|f| f.from);
        s.idx += 1;
        let started = self.begin_phase(s).await;
        if let Some(v) = restore {
            let _ = self.api.set_volume(v).await;
            self.mirror_volume(v);
        }
        if started.is_err() {
            s.status = SessionStatus::Paused;
            s.paused_since_ms = Some(now);
            s.paused_by_user = false;
        }
    }

    /// End the session. `natural` means the timeline ran out (bell and all).
    async fn finish(&mut self, s: &mut Session, natural: bool) {
        let now = self.clock.now_ms();
        if s.phases[s.idx].start_ms.is_some() {
            s.phases[s.idx].end_ms = Some(now);
        }
        let fade = s.fade.take();
        if natural {
            if self.settings.pause_at_end {
                let _ = self.api.pause().await;
                if let Some(p) = &mut self.playback {
                    p.is_playing = false;
                }
            }
            if self.settings.bell {
                let _ = self.events.send(EngineEvent::Bell);
            }
        }
        if let Some(f) = fade {
            // Volume comes back only after the music stopped.
            if natural && self.settings.pause_at_end {
                self.clock.sleep_ms(300).await;
            }
            let _ = self.api.set_volume(f.from).await;
            self.mirror_volume(f.from);
        }
        s.status = SessionStatus::Done;
        s.deadline_ms = None;
        s.switch_at_ms = None;
        s.paused_since_ms = None;
        s.plan = LandingPlan::Continue;
        let _ = self.events.send(EngineEvent::SessionDone);
        self.soon(600);
    }

    async fn set_source(
        &mut self,
        kind: PhaseKind,
        source: Source,
        order: Option<PlayOrder>,
    ) -> Result<(), EngineError> {
        let Some(mut s) = self.session.take() else {
            return Err(EngineError::Invalid("No session is running.".into()));
        };
        let res = self.set_source_in(&mut s, kind, source, order).await;
        self.session = Some(s);
        res
    }

    async fn set_source_in(
        &mut self,
        s: &mut Session,
        kind: PhaseKind,
        source: Source,
        order: Option<PlayOrder>,
    ) -> Result<(), EngineError> {
        if s.status == SessionStatus::Done {
            return Err(EngineError::Invalid("The session is over.".into()));
        }
        let cur_kind = s.phases[s.idx].spec.kind;
        // A running focus block keeps its music. Everything else is editable.
        let from = if cur_kind == kind && kind == PhaseKind::Focus { s.idx + 1 } else { s.idx };
        let Some(first) = (from..s.phases.len()).find(|i| s.phases[*i].spec.kind == kind) else {
            return Err(EngineError::Locked(match kind {
                PhaseKind::Focus => {
                    "Focus music is locked while a focus block runs, and no later focus block is left.".into()
                }
                PhaseKind::Rest => "No rest block is left in this stack.".into(),
            }));
        };
        let entry = s.phases[first].spec.entry;
        for i in first..s.phases.len() {
            let spec = &mut s.phases[i].spec;
            if spec.kind == kind && spec.entry == entry {
                spec.source = source.clone();
                if let Some(o) = order {
                    spec.order = o;
                }
            }
        }
        if first == s.idx && s.status != SessionStatus::Paused {
            // Changing the rest that is playing: switch the music now, keep the clock.
            let spec = s.phases[s.idx].spec.clone();
            let stale = s.pending.take().is_some();
            self.play_phase(&spec, stale).await?;
            s.modes_check_at_ms = Some(self.clock.now_ms() + 2_500);
            s.seen.clear();
            s.switch_at_ms = None;
            s.grace_until_ms = self.clock.now_ms() + GRACE_MS;
            self.queue_stale = true;
            self.soon(700);
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Driving a running session
    // ------------------------------------------------------------------

    async fn drive(&mut self, s: &mut Session) {
        let now = self.clock.now_ms();
        s.deadline_ms = None;
        if s.status == SessionStatus::Done {
            return;
        }

        // A block that failed to start retries on its own.
        if let Some(at) = s.restart_at_ms {
            if now >= at && !s.paused_by_user && self.begin_phase(s).await.is_ok() {
                s.status = SessionStatus::Running;
                s.paused_since_ms = None;
            }
            if s.restart_at_ms.is_some() {
                if s.anchor_ms.is_some_and(|a| now >= a) {
                    self.finish(s, true).await;
                }
                return;
            }
        }

        // Follow pauses made outside the app (headphones, the Spotify app).
        let fresh = now - self.last_ok_sync_ms < 15_000;
        let playing = self.playback.as_ref().map(|p| p.is_playing).unwrap_or(false);
        if s.status == SessionStatus::Running && fresh && !playing && now >= s.grace_until_ms {
            s.status = SessionStatus::Paused;
            s.paused_since_ms = Some(self.playback.as_ref().map(|p| p.fetched_at_ms).unwrap_or(now));
            s.paused_by_user = false;
            // Look again soon: a device that is only buffering reports this too.
            self.soon(1_500);
        } else if s.status == SessionStatus::Paused && fresh && playing && now >= s.grace_until_ms {
            Self::resume_clock(s, now);
        }
        if s.status == SessionStatus::Paused {
            // A fixed finish time does not wait for a pause.
            if s.anchor_ms.is_some_and(|a| now >= a) {
                self.finish(s, true).await;
            } else {
                s.deadline_ms = s.anchor_ms;
            }
            return;
        }

        // Shuffle and repeat are set right after playback starts, when a
        // freshly woken device sometimes ignores them. Check once, a moment later.
        if let Some(at) = s.modes_check_at_ms
            && now >= at
            && let Some(pb) = &self.playback
            && pb.fetched_at_ms >= at - 1_500
        {
            s.modes_check_at_ms = None;
            let want = s.phases[s.idx].spec.order == PlayOrder::Shuffle;
            let (shuffle, repeat) = (pb.shuffle, pb.repeat);
            if shuffle != want && self.api.set_shuffle(want).await.is_ok() {
                self.queue_stale = true;
            }
            if repeat == RepeatMode::Off {
                let _ = self.api.set_repeat(RepeatMode::Context).await;
            }
            if let Some(p) = &mut self.playback {
                p.shuffle = want;
                if p.repeat == RepeatMode::Off {
                    p.repeat = RepeatMode::Context;
                }
            }
        }

        // The end of the stack: wind down, then stop.
        let last = s.idx + 1 == s.phases.len();
        let end = match s.anchor_ms {
            Some(a) => Some(a),
            None if last => Some(s.target_ms),
            None => None,
        };
        if let Some(end) = end {
            if now >= end {
                self.finish(s, true).await;
                return;
            }
            let block_start = s.phases[s.idx].start_ms.unwrap_or(s.started_at_ms);
            let room = if last { ((end - block_start) as f64 * 0.4) as i64 } else { i64::MAX };
            let wind = (self.settings.wind_down_secs as i64 * 1000).min(room).max(0);
            s.deadline_ms = Some(if now < end - wind { end - wind } else { end });
            if wind > 0 && now >= end - wind {
                if s.status != SessionStatus::WindDown {
                    s.status = SessionStatus::WindDown;
                    s.wind_from_ms = Some(now);
                    s.switch_at_ms = None;
                    s.cut = false;
                    if let Some(v) = self.volume() {
                        let from = s.fade.take().map(|f| f.from).unwrap_or(v);
                        let step = ((end - now) / 40).max(2_000);
                        s.fade = Some(Fade {
                            kind: FadeKind::WindDown,
                            from,
                            to: (from / 12).max(2).min(from),
                            start_ms: now,
                            end_ms: end,
                            step_ms: step,
                            next_step_ms: now,
                            last_sent: None,
                        });
                    }
                }
                self.step_fade(s, now).await;
                return;
            }
        }
        if last {
            s.plan = LandingPlan::Continue;
            return;
        }

        // Where does this block land?
        let cur_uri = self.current_uri();
        let cur_end = self.playback.as_ref().and_then(|p| p.track_end_ms());
        let next = self.upcoming.first().map(cand);
        let pending = s.pending.clone();
        // Picking the last song is only allowed when the order is shuffled
        // anyway. "In order" is never reordered: those blocks end on a natural
        // boundary or with a fade.
        let may_pick = s.phases[s.idx].spec.order == PlayOrder::Shuffle;
        let mut pool: Vec<Cand> = Vec::new();
        for c in self.upcoming.iter().skip(1).map(cand).chain(s.seen.iter().cloned()) {
            let skip = !may_pick
                || c.duration_ms > MAX_LANDING_MS
                || Some(&c.uri) == cur_uri.as_ref()
                || next.as_ref().is_some_and(|n| n.uri == c.uri)
                || s.played.contains(&c.uri)
                || c.duration_ms < 30_000
                || pool.iter().any(|p| p.uri == c.uri);
            if !skip {
                pool.push(c);
            }
        }
        let plan = landing::decide(&LandingInput {
            now_ms: now,
            target_ms: s.target_ms,
            window: s.window,
            cur_end_ms: cur_end,
            next: next.as_ref(),
            pending: pending.as_ref(),
            pool: &pool,
        });

        match &plan {
            LandingPlan::Queue { cand, .. } => {
                s.switch_at_ms = None;
                s.cut = false;
                if cur_end.is_some_and(|e| e - now <= QUEUE_AHEAD_MS) {
                    match self.api.add_to_queue(&cand.uri).await {
                        Ok(()) => {
                            s.pending = Some(cand.clone());
                            self.queue_stale = true;
                            self.soon(500);
                        }
                        Err(e) => self.problem(e),
                    }
                }
            }
            LandingPlan::AtTrackEnd { at_ms } => {
                s.cut = false;
                s.switch_at_ms = Some(*at_ms - self.settings.lead_ms as i64);
                // Refresh the position shortly before the boundary: the switch
                // is timed to the last second of the song.
                let age = self.playback.as_ref().map(|p| now - p.fetched_at_ms).unwrap_or(0);
                if !s.precision_done && *at_ms - now <= 12_000 && *at_ms - now > 2_500 && age > 3_000 {
                    s.precision_done = true;
                    self.next_sync_ms = now;
                }
            }
            LandingPlan::Cut { at_ms } => {
                s.cut = true;
                s.switch_at_ms = Some(*at_ms);
            }
            LandingPlan::AfterNext { .. } | LandingPlan::Continue => {
                s.cut = false;
                s.switch_at_ms = None;
            }
        }
        s.plan = plan;

        // A cut gets a short fade so it does not sound like a glitch.
        if s.cut {
            let at = s.switch_at_ms.unwrap_or(now);
            let len = self.settings.cut_fade_secs as i64 * 1000;
            if len > 0
                && s.fade.is_none()
                && now >= at - len
                && now < at
                && let Some(v) = self.volume()
            {
                s.fade = Some(Fade {
                    kind: FadeKind::Cut,
                    from: v,
                    to: (v / 8).max(1).min(v),
                    start_ms: now,
                    end_ms: at,
                    step_ms: 1_000,
                    next_step_ms: now,
                    last_sent: None,
                });
            }
            self.step_fade(s, now).await;
        } else if s.fade.as_ref().is_some_and(|f| f.kind == FadeKind::Cut) {
            // The cut was called off (the person skipped the long song).
            if let Some(f) = s.fade.take() {
                let _ = self.api.set_volume(f.from).await;
                self.mirror_volume(f.from);
            }
        }

        if s.switch_at_ms.is_some_and(|at| now >= at) {
            self.advance(s).await;
        }
    }

    async fn step_fade(&mut self, s: &mut Session, now: i64) {
        let Some(f) = &mut s.fade else { return };
        if now < f.next_step_ms {
            return;
        }
        let span = (f.end_ms - f.start_ms).max(1) as f64;
        let p = ((now - f.start_ms) as f64 / span).clamp(0.0, 1.0);
        // Wind-down eases in and out; a cut is a straight ramp.
        let shaped = match f.kind {
            FadeKind::WindDown => (1.0 - (std::f64::consts::PI * p).cos()) / 2.0,
            FadeKind::Cut => p,
        };
        let v = (f.from as f64 + (f.to as f64 - f.from as f64) * shaped).round() as u8;
        f.next_step_ms = now + f.step_ms;
        if f.last_sent != Some(v) {
            f.last_sent = Some(v);
            if let Err(e) = self.api.set_volume(v).await {
                tracing::debug!("fade step failed: {e}");
            } else {
                self.mirror_volume(v);
            }
        }
    }

    // ------------------------------------------------------------------
    // Snapshots
    // ------------------------------------------------------------------

    fn session_view(&self, s: &Session) -> SessionView {
        let now = self.clock.now_ms();
        let last = s.idx + 1 == s.phases.len();
        let done = s.status == SessionStatus::Done;
        let cur_end = if done {
            s.phases[s.idx].end_ms.unwrap_or(now)
        } else if last {
            s.anchor_ms.unwrap_or(s.target_ms)
        } else {
            s.plan.at_ms().unwrap_or(s.target_ms).max(s.target_ms - s.window.early_ms)
        };
        let later: Vec<i64> = s.phases[(s.idx + 1).min(s.phases.len())..].iter().map(|p| p.spec.nominal_ms).collect();
        let projected = schedule::project_later(cur_end, &later, s.anchor_ms);
        let mut phases = Vec::with_capacity(s.phases.len());
        for (i, p) in s.phases.iter().enumerate() {
            let (start_ms, end_ms, state) = if i < s.idx || (done && i == s.idx) {
                let st = p.start_ms.unwrap_or(s.started_at_ms);
                (st, p.end_ms.unwrap_or(st), "done")
            } else if i == s.idx {
                (p.start_ms.unwrap_or(now), cur_end, "current")
            } else if done {
                (cur_end, cur_end, "upcoming")
            } else {
                let (a, b) = projected[i - s.idx - 1];
                (a, b, "upcoming")
            };
            phases.push(PhaseView {
                index: i,
                entry: p.spec.entry,
                round: p.spec.round,
                split_name: p.spec.split_name.clone(),
                kind: p.spec.kind,
                source: p.spec.source.clone(),
                order: p.spec.order,
                nominal_ms: p.spec.nominal_ms,
                start_ms,
                end_ms,
                state,
            });
        }
        let ends_at_ms = if done {
            cur_end
        } else {
            s.anchor_ms.unwrap_or_else(|| phases.last().map(|p| p.end_ms).unwrap_or(cur_end))
        };
        let landing = if done {
            LandingView { mode: LandingMode::Open, at_ms: None, track_uri: None }
        } else if last || s.status == SessionStatus::WindDown {
            LandingView { mode: LandingMode::Final, at_ms: Some(ends_at_ms), track_uri: None }
        } else {
            match &s.plan {
                LandingPlan::Continue => LandingView { mode: LandingMode::Open, at_ms: None, track_uri: None },
                LandingPlan::AtTrackEnd { at_ms } => {
                    LandingView { mode: LandingMode::TrackEnd, at_ms: Some(*at_ms), track_uri: self.current_uri() }
                }
                LandingPlan::AfterNext { at_ms } => LandingView {
                    mode: if s.pending.is_some() { LandingMode::Landing } else { LandingMode::AfterNext },
                    at_ms: Some(*at_ms),
                    track_uri: s
                        .pending
                        .as_ref()
                        .map(|c| c.uri.clone())
                        .or_else(|| self.upcoming.first().map(|t| t.uri.clone())),
                },
                LandingPlan::Queue { cand, at_ms } => {
                    LandingView { mode: LandingMode::Landing, at_ms: Some(*at_ms), track_uri: Some(cand.uri.clone()) }
                }
                LandingPlan::Cut { at_ms } => {
                    LandingView { mode: LandingMode::Cut, at_ms: Some(*at_ms), track_uri: self.current_uri() }
                }
            }
        };
        SessionView {
            id: s.id,
            status: s.status,
            current: s.idx,
            started_at_ms: s.started_at_ms,
            ends_at_ms,
            anchored: s.anchor_ms.is_some(),
            target_ms: s.target_ms,
            window: s.window,
            landing,
            locked: !done && s.phases[s.idx].spec.kind == PhaseKind::Focus,
            paused_since_ms: s.paused_since_ms,
            wind_down_from_ms: if s.status == SessionStatus::WindDown { s.wind_from_ms } else { None },
            phases,
        }
    }

    fn publish(&mut self) {
        let core = SnapshotCore {
            playback: self.playback.clone(),
            upcoming: self.upcoming.clone(),
            devices: self.devices.clone(),
            session: self.session.as_ref().map(|s| self.session_view(s)),
            notice: self.notice.clone(),
        };
        let now = self.clock.now_ms();
        if self.last_core.as_ref() == Some(&core)
            && ((now - self.last_publish_ms) as f64) < 10_000.0 * self.clock.rate()
        {
            return;
        }
        self.seq += 1;
        self.last_publish_ms = now;
        self.last_core = Some(core.clone());
        let _ = self.snap_tx.send(Arc::new(Snapshot { seq: self.seq, now_ms: now, rate: self.clock.rate(), core }));
    }
}
