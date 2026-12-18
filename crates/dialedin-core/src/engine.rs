//! The session engine.
//!
//! One async task owns all playback state. It mirrors what the Spotify app is
//! doing (by asking it every few seconds, and by predicting when the current
//! song ends), runs the active session, and publishes snapshots for the UI.
//!
//! Design in one line: **Spotify plays, dialedin lands.** A block plays its
//! playlist in the Spotify app like any other music, so shuffle, repeat and
//! skipping behave exactly as people expect, from the app or a media key. The
//! engine decides where each block ends (see `landing`) and starts the next
//! block's music there. Spotify does not say which songs come next, so a
//! block ends with the song that is playing when that song ends near the
//! block's time, and with a short fade otherwise.

use crate::clock::Clock;
use crate::landing::{self, Ending, Tolerance, Window};
use crate::model::*;
use crate::spotify::*;
use crate::timeline::{self, PhaseSpec};
use serde::Serialize;
use std::collections::HashMap;
use std::result::Result;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// How often the Spotify app is asked what it is doing, in clock millis: while
/// a session runs, with the window open, and with it closed.
const POLL_SESSION_MS: i64 = 3_000;
const POLL_IDLE_MS: i64 = 4_000;
const POLL_HIDDEN_MS: i64 = 20_000;
/// Music that failed to start is tried again this often.
const RETRY_MS: i64 = 5_000;
/// Every fade is three steps, each this much quieter: 100, 80, 64, 51.
const FADE_STEPS: i64 = 3;
const FADE_FACTOR: f64 = 0.8;
/// A block that ends with a song ends in that song's last second. From this
/// long before, the position in the song is read again whenever the last
/// reading is older than `PRECISE_AGE_MS`.
const PRECISE_AHEAD_MS: i64 = 12_000;
const PRECISE_AGE_MS: i64 = 1_500;
/// A block's music has to be heard this long after Spotify was told to play
/// it. Spotify takes a link to nothing without a word and plays on.
const HEAR_AFTER_MS: i64 = 4_000;
/// The bell rings into silence: this long after the session's last block
/// ended and its music was stopped.
pub const BELL_GAP_MS: i64 = 200;
/// The volume a fade took down comes back this long after the music stopped.
const RESTORE_AFTER_MS: i64 = 300;

#[derive(Debug, Clone)]
pub enum Command {
    Refresh,
    SetVisible(bool),
    UpdateSettings(Settings),
    PlaySource {
        source: Source,
        order: Option<PlayOrder>,
    },
    Pause,
    Resume,
    Next,
    Previous,
    Seek(i64),
    Volume(u8),
    Shuffle(bool),
    Repeat(bool),
    Start(SessionPlan),
    /// Add more pomos to the end of the running session.
    Append(Vec<Pomo>),
    /// Move a pomo that has not started to position `to` among those that have not.
    MovePomo {
        entry: usize,
        to: usize,
    },
    /// Drop a pomo that has not started. The session ends that much sooner.
    RemovePomo(usize),
    Stop,
    SkipPhase,
    Extend(i64),
    /// Change the music of one block that has not finished.
    SetSource {
        index: usize,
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
    /// The session is over: ring the bell.
    Bell,
    PhaseChanged {
        kind: PhaseKind,
        pomo_name: String,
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
    Done,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LandingMode {
    /// Too early to say where the block ends.
    Open,
    /// Ends when the song that is playing does.
    Song,
    /// Ends in the middle of a song with a short fade.
    Cut,
    /// Last block: fades out to the bell.
    Final,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct LandingView {
    pub mode: LandingMode,
    pub at_ms: Option<i64>,
    /// The last song of the block.
    pub track_uri: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PhaseState {
    Done,
    Current,
    Upcoming,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PhaseView {
    pub index: usize,
    pub entry: usize,
    pub pomo_id: String,
    pub pomo_name: String,
    pub kind: PhaseKind,
    pub source: Source,
    pub order: PlayOrder,
    pub nominal_ms: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub state: PhaseState,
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
    /// What every countdown in the app counts down to.
    pub timer_ends_ms: i64,
    pub window: Window,
    pub landing: LandingView,
    /// True while a focus block runs: its music cannot be swapped.
    pub locked: bool,
}

/// What kind of trouble a notice is about. The app offers a way out for some.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoticeCode {
    /// The Spotify app is closed.
    NotRunning,
    /// macOS does not let dialedin control the Spotify app.
    NotAllowed,
    NotInstalled,
    /// This computer is not a Mac, so there is no Spotify app to control.
    Unsupported,
    /// The Spotify app took too long to answer.
    NoAnswer,
    /// A block's music was asked for and is not playing.
    NotStarted,
    Error,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Notice {
    pub code: NoticeCode,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct SnapshotCore {
    /// What the Spotify app is doing. `None` while it is not open.
    pub playback: Option<Playback>,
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

impl Snapshot {
    /// Seconds left in the running block, `since` (real time) after this
    /// snapshot was taken. Negative while a last song runs over.
    pub fn secs_left(&self, since: Duration) -> Option<i64> {
        let s = self.core.session.as_ref().filter(|s| s.status != SessionStatus::Done)?;
        let now = self.now_ms as f64 + since.as_millis() as f64 * self.rate;
        Some(((s.timer_ends_ms as f64 - now) / 1000.0).ceil() as i64)
    }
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

/// A fade to the moment the music stops, for every case: the end of the
/// session and a song that has to be cut.
#[derive(Clone, Debug)]
struct Fade {
    /// Volume before the fade, restored afterwards.
    from: u8,
    start_ms: i64,
    end_ms: i64,
    /// Steps sent so far.
    steps: i64,
}

impl Fade {
    fn next_step_ms(&self) -> Option<i64> {
        (self.steps < FADE_STEPS).then(|| self.start_ms + (self.end_ms - self.start_ms) * self.steps / FADE_STEPS)
    }
}

/// Whether the running block's own music has been started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Music {
    /// It plays, or the person paused it, or the block is a silent one.
    Started,
    /// It never started and the person pressed pause: the next play starts it.
    OnPlay,
    /// Spotify could not start it (closed, not answering): try again then.
    Retry { at_ms: i64 },
}

/// A block's music was asked for a moment ago and has not been heard yet.
#[derive(Clone, Debug)]
struct Unheard {
    /// When to listen.
    at_ms: i64,
    /// When Spotify was told to play it.
    asked_ms: i64,
    /// The song that was playing then, and how far along it was.
    before: Option<(String, i64)>,
    /// Spotify has been told a second time.
    again: bool,
}

/// Where an in-order playlist or album goes on when a later block plays it.
#[derive(Clone, Debug, PartialEq)]
struct Cursor {
    /// The last song of it that played.
    track: String,
    /// That song was not cut short, so the one after it is next. A song that
    /// was cut starts over.
    finished: bool,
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
    anchor_ms: Option<i64>,
    started_at_ms: i64,
    target_ms: i64,
    window: Window,
    /// How the running block ends, as far as it can be told now.
    ending: Ending,
    fade: Option<Fade>,
    music: Music,
    unheard: Option<Unheard>,
}

impl Session {
    fn spec(&self) -> &PhaseSpec {
        &self.phases[self.idx].spec
    }

    fn is_last_block(&self) -> bool {
        self.idx + 1 == self.phases.len()
    }

    fn shuffled(&self) -> bool {
        self.spec().order == PlayOrder::Shuffle
    }
}

/// The session the engine is running, if any.
#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Running(Session),
    /// Over, and still on screen until it is dismissed.
    Done(Session),
}

pub struct Engine {
    api: Arc<dyn Player>,
    clock: Clock,
    rx: mpsc::Receiver<Msg>,
    snap_tx: watch::Sender<Arc<Snapshot>>,
    events: broadcast::Sender<EngineEvent>,
    settings: Settings,
    tol: Tolerance,
    playback: Option<Playback>,
    /// The Spotify app was asked and is not open.
    closed: bool,
    /// How many times in a row Spotify could not be asked what it is doing.
    misses: u32,
    notice: Option<Notice>,
    visible: bool,
    next_sync_ms: i64,
    seq: u64,
    last_core: Option<SnapshotCore>,
    last_publish_ms: i64,
    stage: Stage,
    cursors: HashMap<String, Cursor>,
    next_session_id: u64,
}

/// Start the engine task and return a handle to it.
pub fn spawn(api: Arc<dyn Player>, clock: Clock, settings: Settings) -> EngineHandle {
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
        playback: None,
        closed: false,
        misses: 0,
        notice: None,
        visible: true,
        next_sync_ms: 0,
        seq: 0,
        last_core: None,
        last_publish_ms: 0,
        stage: Stage::Idle,
        cursors: HashMap::new(),
        next_session_id: 1,
    };
    tokio::spawn(engine.run());
    EngineHandle { tx, snapshot, events }
}

fn no_session() -> EngineError {
    EngineError::Invalid("No session is running.".into())
}

/// A pause people hear, whatever speed the clock runs at.
async fn real_pause(ms: i64) {
    tokio::time::sleep(Duration::from_millis(ms.max(0) as u64)).await;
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
        let mut at = self.next_sync_ms;
        if let Stage::Running(s) = &self.stage {
            let moments = [
                self.switch_at(s),
                s.fade.as_ref().and_then(Fade::next_step_ms),
                match s.music {
                    Music::Retry { at_ms } => Some(at_ms),
                    _ => None,
                },
                s.unheard.as_ref().map(|u| u.at_ms),
                // A block with nothing playing ends on its time.
                Some(s.target_ms).filter(|t| *t > now),
                self.session_end(s).map(|(fade, end)| if now < fade { fade } else { end }),
            ];
            at = moments.into_iter().flatten().fold(at, i64::min);
        }
        (at - now).clamp(10, 1_000)
    }

    async fn tick(&mut self) {
        if self.clock.now_ms() >= self.next_sync_ms {
            self.sync().await;
        }
        if let Some(mut s) = self.take_running() {
            let over = self.drive(&mut s).await;
            self.stage = if over { Stage::Done(s) } else { Stage::Running(s) };
        }
    }

    fn running(&self) -> Option<&Session> {
        match &self.stage {
            Stage::Running(s) => Some(s),
            _ => None,
        }
    }

    fn running_mut(&mut self) -> Option<&mut Session> {
        match &mut self.stage {
            Stage::Running(s) => Some(s),
            _ => None,
        }
    }

    /// Take the running session out to work on it. Whoever takes it puts it back.
    fn take_running(&mut self) -> Option<Session> {
        match std::mem::take(&mut self.stage) {
            Stage::Running(s) => Some(s),
            other => {
                self.stage = other;
                None
            }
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

    /// Ask the Spotify app what it is doing.
    async fn sync(&mut self) {
        match self.api.state().await {
            Ok(pb) => {
                let now = self.clock.now_ms();
                self.misses = 0;
                self.closed = pb.is_none();
                self.playback = pb.map(|mut p| {
                    p.fetched_at_ms = now;
                    p
                });
                let over = match self.notice.as_ref().map(|n| n.code) {
                    Some(NoticeCode::NotRunning) => !self.closed,
                    Some(NoticeCode::NotStarted) => self.is_playing(),
                    Some(_) => true,
                    None => false,
                };
                if over {
                    self.notice = None;
                }
            }
            Err(e) => {
                self.misses += 1;
                // One answer that got lost is not worth a word. What Spotify
                // was doing is still the best guess of what it does.
                let passing = matches!(e, SpotifyError::Timeout | SpotifyError::Failed(_));
                if !passing || self.misses >= 2 {
                    self.problem(e);
                }
                if self.misses >= 3 {
                    self.playback = None;
                }
            }
        }
        self.schedule_sync();
    }

    fn schedule_sync(&mut self) {
        let now = self.clock.now_ms();
        let base = if matches!(self.stage, Stage::Running(_)) {
            POLL_SESSION_MS
        } else if self.visible {
            POLL_IDLE_MS
        } else {
            POLL_HIDDEN_MS
        };
        let mut next = now + base;
        // A look right after the song that is playing ends: which one follows?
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

    fn is_playing(&self) -> bool {
        self.playback.as_ref().is_some_and(|p| p.is_playing)
    }

    fn problem(&mut self, e: SpotifyError) {
        let code = match &e {
            SpotifyError::NotRunning => NoticeCode::NotRunning,
            SpotifyError::NotAllowed => NoticeCode::NotAllowed,
            SpotifyError::NotInstalled => NoticeCode::NotInstalled,
            SpotifyError::Timeout => NoticeCode::NoAnswer,
            SpotifyError::Unsupported => NoticeCode::Unsupported,
            SpotifyError::Failed(_) => NoticeCode::Error,
        };
        match e {
            SpotifyError::NotRunning => {
                self.closed = true;
                self.playback = None;
            }
            // Nothing is known about an app that cannot be asked.
            SpotifyError::NotAllowed | SpotifyError::NotInstalled | SpotifyError::Unsupported => self.playback = None,
            SpotifyError::Timeout | SpotifyError::Failed(_) => {}
        }
        let n = Notice { code, message: e.to_string() };
        if self.notice.as_ref() != Some(&n) {
            tracing::warn!("spotify: {e}");
            self.notice = Some(n);
        }
    }

    fn toast(&self, level: &str, message: impl Into<String>) {
        let _ = self.events.send(EngineEvent::Toast { level: level.into(), message: message.into() });
    }

    fn volume(&self) -> Option<u8> {
        self.playback.as_ref().map(|p| p.volume_percent)
    }

    fn mirror_volume(&mut self, v: u8) {
        if let Some(p) = &mut self.playback {
            p.volume_percent = v;
        }
    }

    /// The music was just paused or started again: what is known of it holds
    /// from this moment.
    fn mirror_playing(&mut self, playing: bool) {
        let now = self.clock.now_ms();
        if let Some(p) = &mut self.playback {
            p.progress_ms = p.progress_at(now);
            p.fetched_at_ms = now;
            p.is_playing = playing && p.item.is_some();
        }
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    async fn handle(&mut self, cmd: Command) -> Result<(), EngineError> {
        match cmd {
            Command::Refresh => self.sync().await,
            Command::SetVisible(v) => {
                self.visible = v;
                if v {
                    self.soon(0);
                }
            }
            Command::UpdateSettings(s) => self.settings = s,
            Command::PlaySource { source, order } => self.play_source(source, order).await?,
            // Pausing is about the music only: the timer keeps running.
            Command::Pause => {
                if let Some(s) = self.running_mut() {
                    if matches!(s.music, Music::Retry { .. }) {
                        s.music = Music::OnPlay;
                    }
                    // A pause is not Spotify failing to start the music.
                    s.unheard = None;
                }
                self.api.pause().await?;
                self.mirror_playing(false);
                self.soon(700);
            }
            Command::Resume => self.resume().await?,
            Command::Next => {
                self.api.next().await?;
                self.soon(350);
            }
            Command::Previous => {
                self.api.previous().await?;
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
                if let Some(f) = self.running_mut().and_then(|s| s.fade.as_mut()) {
                    f.from = v;
                }
            }
            Command::Shuffle(on) => {
                self.api.set_shuffle(on).await?;
                if let Some(p) = &mut self.playback {
                    p.shuffle = on;
                }
                if let Some(s) = self.running_mut() {
                    s.phases[s.idx].spec.order = if on { PlayOrder::Shuffle } else { PlayOrder::InOrder };
                }
                self.soon(500);
            }
            Command::Repeat(on) => {
                self.api.set_repeat(on).await?;
                if let Some(p) = &mut self.playback {
                    p.repeat = on;
                }
                self.soon(500);
            }
            Command::Start(plan) => self.start(plan).await?,
            Command::Append(pomos) => {
                let now = self.clock.now_ms();
                let ending = "This session is already ending. Start a new one instead.";
                match &self.stage {
                    Stage::Idle => return Err(no_session()),
                    Stage::Done(_) => return Err(EngineError::Invalid(ending.into())),
                    // With a fixed finish time, nothing fits once the final fade is on.
                    Stage::Running(s) => {
                        if s.anchor_ms.is_some() && self.session_end(s).is_some_and(|(fade, _)| now >= fade) {
                            return Err(EngineError::Invalid(ending.into()));
                        }
                    }
                }
                validate(&pomos).map_err(EngineError::Invalid)?;
                let Some(s) = self.running_mut() else { return Err(EngineError::Gone) };
                let first_entry = s.phases.iter().map(|p| p.spec.entry).max().unwrap_or(0) + 1;
                for mut spec in timeline::expand(&pomos) {
                    spec.entry += first_entry;
                    s.phases.push(PhaseRt { spec, start_ms: None, end_ms: None });
                }
            }
            Command::MovePomo { entry, to } => self.rearrange(entry, Some(to))?,
            Command::RemovePomo(entry) => self.rearrange(entry, None)?,
            Command::Stop => {
                if let Stage::Running(mut s) | Stage::Done(mut s) = std::mem::take(&mut self.stage) {
                    self.end_fade(&mut s).await;
                }
            }
            Command::SkipPhase => {
                let Some(mut s) = self.take_running() else {
                    return if matches!(self.stage, Stage::Idle) { Err(no_session()) } else { Ok(()) };
                };
                self.stage = if s.is_last_block() {
                    self.finish(&mut s, false).await;
                    Stage::Done(s)
                } else {
                    self.advance(&mut s).await;
                    Stage::Running(s)
                };
            }
            Command::Extend(ms) => {
                let Some(s) = self.running_mut() else { return Err(no_session()) };
                if s.anchor_ms.is_some() {
                    return Err(EngineError::Invalid("This session has a set ending time.".into()));
                }
                s.target_ms += ms;
                s.ending = Ending::Open;
            }
            Command::SetSource { index, source, order } => self.set_source(index, source, order).await?,
            Command::Dismiss => {
                if matches!(self.stage, Stage::Done(_)) {
                    self.stage = Stage::Idle;
                }
            }
        }
        Ok(())
    }

    /// During a Focus Block nothing about the music can change, for any block.
    fn music_unlocked(&self) -> Result<(), EngineError> {
        match self.running() {
            Some(s) if s.spec().kind == PhaseKind::Focus => {
                Err(EngineError::Locked("Music is locked in until this Focus Block ends.".into()))
            }
            _ => Ok(()),
        }
    }

    /// Move (`to`) or drop (`None`) a pomo that has not started.
    fn rearrange(&mut self, entry: usize, to: Option<usize>) -> Result<(), EngineError> {
        let length = |p: &PhaseView| if p.entry == entry { p.end_ms - p.start_ms } else { 0 };
        let freed: i64 = self.running().map_or(0, |s| self.session_view(s, false).phases.iter().map(length).sum());
        let Some(s) = self.running_mut() else { return Err(no_session()) };
        let running = s.phases[s.idx].spec.entry;
        let is_later = |p: &PhaseRt| p.start_ms.is_none() && p.spec.entry != running;
        let first = s.phases.iter().position(is_later).unwrap_or(s.phases.len());
        let (pomo, mut later): (Vec<_>, Vec<_>) =
            s.phases.split_off(first).into_iter().partition(|p| p.spec.entry == entry);
        let found = !pomo.is_empty();
        if let Some(to) = to {
            let is_start = |i: &usize| *i == 0 || later[*i].spec.entry != later[*i - 1].spec.entry;
            let at = (0..later.len()).filter(is_start).nth(to).unwrap_or(later.len());
            later.splice(at..at, pomo);
        } else if let Some(anchor) = &mut s.anchor_ms {
            // Otherwise the pomos that are left would stretch to fill the gap.
            *anchor -= if found { freed } else { 0 };
        }
        s.phases.extend(later);
        if found { Ok(()) } else { Err(EngineError::Invalid("That pomo has already started.".into())) }
    }

    /// Play something now. During a Recharge Block that changes what the
    /// block sounds like.
    async fn play_source(&mut self, source: Source, order: Option<PlayOrder>) -> Result<(), EngineError> {
        if let Some(index) = self.running().map(|s| s.idx) {
            return self.set_source(index, source, order).await;
        }
        match source.plays() {
            Some(uri) => {
                let shuffle = order.map(|o| o == PlayOrder::Shuffle);
                self.api.play(PlayRequest { shuffle, ..PlayRequest::of(uri) }).await?;
                self.closed = false;
            }
            None => {
                self.api.pause().await?;
                self.mirror_playing(false);
            }
        }
        self.soon(600);
        Ok(())
    }

    async fn resume(&mut self) -> Result<(), EngineError> {
        if let Some(mut s) = self.take_running() {
            let start = s.music != Music::Started;
            let res = if start { self.start_music(&mut s, false).await } else { Ok(()) };
            self.stage = Stage::Running(s);
            if start {
                return Ok(res?);
            }
        }
        self.api.resume().await?;
        self.mirror_playing(true);
        self.soon(700);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Session lifecycle
    // ------------------------------------------------------------------

    async fn start(&mut self, plan: SessionPlan) -> Result<(), EngineError> {
        validate(&plan.pomos).map_err(EngineError::Invalid)?;
        let now = self.clock.now_ms();
        if let Some(a) = plan.finish_at_ms
            && a < now + 120_000
        {
            return Err(EngineError::Invalid("Pick a finish time at least 2 minutes from now.".into()));
        }
        let phases: Vec<PhaseRt> = timeline::expand(&plan.pomos)
            .into_iter()
            .map(|spec| PhaseRt { spec, start_ms: None, end_ms: None })
            .collect();
        if phases.is_empty() {
            return Err(EngineError::Invalid("This session has nothing to play.".into()));
        }
        // Restore the volume if an earlier session was fading.
        if let Stage::Running(mut old) | Stage::Done(mut old) = std::mem::take(&mut self.stage) {
            self.end_fade(&mut old).await;
        }
        let mut s = Session {
            id: self.next_session_id,
            phases,
            idx: 0,
            anchor_ms: plan.finish_at_ms,
            started_at_ms: now,
            target_ms: now,
            window: Window { early_ms: 0, late_ms: 0 },
            ending: Ending::Open,
            fade: None,
            music: Music::Started,
            unheard: None,
        };
        self.next_session_id += 1;
        self.begin_phase(&mut s).await?;
        self.stage = Stage::Running(s);
        Ok(())
    }

    /// Start the block at `s.idx`: its clock first, then its music. If the music
    /// fails to start, the clock keeps running and `drive` tries again.
    async fn begin_phase(&mut self, s: &mut Session) -> Result<(), SpotifyError> {
        let now = self.clock.now_ms();
        let nominal = s.spec().nominal_ms;
        let later: i64 = s.phases[s.idx + 1..].iter().map(|p| p.spec.nominal_ms).sum();
        s.target_ms = timeline::target_end(now, nominal, later, s.anchor_ms);
        s.window = self.tol.window(s.target_ms - now);
        s.phases[s.idx].start_ms = Some(now);
        s.ending = Ending::Open;
        self.start_music(s, false).await?;
        let spec = s.spec();
        let _ = self.events.send(EngineEvent::PhaseChanged {
            kind: spec.kind,
            pomo_name: spec.pomo_name.clone(),
            source_name: spec.source.name.clone(),
            index: s.idx,
        });
        Ok(())
    }

    /// Start the running block's music. If it cannot start, it is tried again
    /// every few seconds. `again` says Spotify was told once already and the
    /// music was not heard.
    async fn start_music(&mut self, s: &mut Session, again: bool) -> Result<(), SpotifyError> {
        let spec = s.spec().clone();
        let asked_ms = self.clock.now_ms();
        let before = self.playback.as_ref().filter(|p| p.is_playing).and_then(|p| {
            let song = p.item.as_ref()?;
            Some((song.uri.clone(), p.progress_at(asked_ms)))
        });
        let result = self.play_phase(&spec).await;
        let now = self.clock.now_ms();
        match &result {
            Ok(()) => {
                s.music = Music::Started;
                s.unheard = (!spec.source.is_silence()).then_some(Unheard {
                    at_ms: now + HEAR_AFTER_MS,
                    asked_ms: now,
                    before,
                    again,
                });
                self.soon(700);
            }
            Err(e) => {
                s.music = Music::Retry { at_ms: now + RETRY_MS };
                s.unheard = None;
                self.problem(e.clone());
            }
        }
        result
    }

    async fn play_phase(&mut self, spec: &PhaseSpec) -> Result<(), SpotifyError> {
        let Some(uri) = spec.source.plays() else {
            // A silent block: whatever plays is paused. A Spotify that is
            // not open is silent already.
            return match self.api.pause().await {
                Ok(()) | Err(SpotifyError::NotRunning) => {
                    self.mirror_playing(false);
                    Ok(())
                }
                Err(e) => Err(e),
            };
        };
        let shuffle = spec.order == PlayOrder::Shuffle;
        let mut req = PlayRequest { shuffle: Some(shuffle), repeat: Some(true), ..PlayRequest::of(uri) };
        // An in-order playlist or album goes on where its last block stopped.
        let goes_on = !shuffle && matches!(spec.source.kind, SourceKind::Playlist | SourceKind::Album);
        if let Some(at) = self.cursors.get(&spec.source.uri).filter(|_| goes_on) {
            req = PlayRequest { uri: at.track.clone(), context: Some(uri.to_string()), after: at.finished, ..req };
        }
        self.api.play(req).await?;
        self.closed = false;
        if let Some(p) = &mut self.playback {
            p.shuffle = shuffle;
            p.repeat = true;
        }
        Ok(())
    }

    /// Remember where an in-order source stopped so the next block resumes there.
    fn save_cursor(&mut self, s: &Session, finished: bool) {
        let spec = s.spec();
        if spec.order != PlayOrder::InOrder || s.music != Music::Started || spec.source.is_silence() {
            return;
        }
        if let Some(track) = self.current_uri() {
            self.cursors.insert(spec.source.uri.clone(), Cursor { track, finished });
        }
    }

    /// End the current block and start the next one.
    async fn advance(&mut self, s: &mut Session) {
        let now = self.clock.now_ms();
        s.phases[s.idx].end_ms = Some(now);
        self.save_cursor(s, !matches!(s.ending, Ending::Cut { .. }));
        let restore = s.fade.take().map(|f| f.from);
        s.idx += 1;
        if let Err(e) = self.begin_phase(s).await {
            self.toast("error", format!("Could not start the music for this block: {e}"));
        }
        // The new block starts at full volume, after the old music is gone.
        if let Some(v) = restore {
            let _ = self.api.set_volume(v).await;
            self.mirror_volume(v);
        }
    }

    /// End the session. `natural` means the timeline ran out (bell and all).
    async fn finish(&mut self, s: &mut Session, natural: bool) {
        let now = self.clock.now_ms();
        if s.phases[s.idx].start_ms.is_some() {
            s.phases[s.idx].end_ms = Some(now);
        }
        let fade = s.fade.take();
        let stopped = natural && self.settings.pause_at_end;
        if stopped {
            let _ = self.api.pause().await;
            self.mirror_playing(false);
        }
        let rings = natural && self.settings.bell;
        if rings {
            // The bell rings into silence, not onto the last note.
            real_pause(BELL_GAP_MS).await;
            let _ = self.events.send(EngineEvent::Bell);
        }
        if let Some(f) = fade {
            // Volume comes back only after the music stopped.
            if stopped {
                real_pause(RESTORE_AFTER_MS - if rings { BELL_GAP_MS } else { 0 }).await;
            }
            let _ = self.api.set_volume(f.from).await;
            self.mirror_volume(f.from);
        }
        s.ending = Ending::Open;
        s.unheard = None;
        let _ = self.events.send(EngineEvent::SessionDone);
        self.soon(600);
    }

    async fn set_source(&mut self, index: usize, source: Source, order: Option<PlayOrder>) -> Result<(), EngineError> {
        self.music_unlocked()?;
        let over = || EngineError::Invalid("That block is already over.".into());
        let Some(mut s) = self.take_running() else {
            return Err(if matches!(self.stage, Stage::Idle) { no_session() } else { over() });
        };
        let res = if index < s.idx || index >= s.phases.len() {
            Err(over())
        } else if source.is_silence() && s.phases[index].spec.kind == PhaseKind::Focus {
            Err(EngineError::Invalid("A Focus Block needs music.".into()))
        } else {
            let spec = &mut s.phases[index].spec;
            spec.source = source;
            if let Some(o) = order {
                spec.order = o;
            }
            // The block that is running changes its music right then, paused
            // or not: choosing music is asking to hear it.
            if index == s.idx { self.start_music(&mut s, false).await.map_err(EngineError::from) } else { Ok(()) }
        };
        self.stage = Stage::Running(s);
        res
    }

    // ------------------------------------------------------------------
    // Driving a running session
    // ------------------------------------------------------------------

    /// One step of the running session. True when the session is over.
    async fn drive(&mut self, s: &mut Session) -> bool {
        let now = self.clock.now_ms();
        self.tend_music(s, now).await;

        // The end of the session: a fade, then the bell.
        let session_end = self.session_end(s);
        if session_end.is_some_and(|(_, end)| now >= end) {
            self.finish(s, true).await;
            return true;
        }
        let winding_down = session_end.is_some_and(|(fade, _)| now >= fade);
        let playing = s.music == Music::Started && self.is_playing();

        // Where this block lands. The last block of the session does not land: it
        // ends on its target, with the fade above.
        s.ending = if winding_down || s.is_last_block() { Ending::Open } else { self.land(s, now, playing) };

        // There is one fade at most: the session's last minutes, or the seconds
        // before a song is cut. Whatever else was fading comes back up.
        let cut_fade = self.settings.cut_fade_secs as i64 * 1000;
        let fade_to = match (session_end, s.ending) {
            (Some((fade, end)), _) if now >= fade => Some(end),
            (_, Ending::Cut { at_ms }) if cut_fade > 0 && now >= at_ms - cut_fade => Some(at_ms),
            _ => None,
        };
        match fade_to {
            // The moment itself: whoever stops the music brings the volume back.
            Some(end) if now >= end => {}
            Some(end) if playing => self.fade_toward(s, end, now).await,
            // Nothing fades while nothing plays.
            _ => self.end_fade(s).await,
        }
        if winding_down {
            return false;
        }

        if self.switch_at(s).is_some_and(|at| now >= at) {
            self.advance(s).await;
        } else if let Ending::Boundary { at_ms } = s.ending {
            // The block ends in the last second of this song, so where the
            // song is has to be known to the moment.
            let stale = self.playback.as_ref().is_some_and(|p| now - p.fetched_at_ms > PRECISE_AGE_MS);
            let left = at_ms - now;
            if stale && left > 2_500 && left <= PRECISE_AHEAD_MS {
                self.next_sync_ms = now;
            }
        }
        false
    }

    /// Keep the block's own music going.
    async fn tend_music(&mut self, s: &mut Session, now: i64) {
        let silent = s.spec().source.is_silence();
        match s.music {
            Music::Retry { at_ms } if now >= at_ms => {
                let _ = self.start_music(s, false).await;
            }
            // Something plays again, started from Spotify itself.
            Music::OnPlay if self.is_playing() => {
                let _ = self.start_music(s, false).await;
            }
            // Spotify was quit in the middle of the block.
            Music::Started if self.closed && !silent => {
                let _ = self.start_music(s, false).await;
            }
            Music::Started => self.hear(s, now).await,
            _ => {}
        }
    }

    /// A moment after a block's music was asked for: is it playing? Spotify
    /// takes a link that leads nowhere, or one it gets while it is still
    /// starting up, without a word. It is told a second time, and after that
    /// the person is.
    async fn hear(&mut self, s: &mut Session, now: i64) {
        let Some(u) = s.unheard.clone().filter(|u| now >= u.at_ms) else { return };
        let Some(pb) = &self.playback else {
            // Spotify cannot be asked. A notice says why.
            s.unheard = None;
            return;
        };
        // What Spotify did before it was asked says nothing.
        if pb.fetched_at_ms < u.asked_ms + 1_000 {
            self.next_sync_ms = now;
            if let Some(u) = &mut s.unheard {
                u.at_ms = now + 1_000;
            }
            return;
        }
        // The song that was playing went on as if nothing had been asked.
        let went_on = match (&u.before, &pb.item) {
            (Some((uri, at)), Some(song)) => {
                *at >= 3_000 && song.uri == *uri && pb.progress_ms >= at + (pb.fetched_at_ms - u.asked_ms) - 1_500
            }
            _ => false,
        };
        let heard = pb.is_playing && !went_on;
        let (shuffle, repeat) = (pb.shuffle, pb.repeat);
        s.unheard = None;
        if heard {
            // Shuffle and repeat were set as the music started. Either one
            // that did not take is set once more.
            let want = s.shuffled();
            if shuffle != want {
                let _ = self.api.set_shuffle(want).await;
            }
            if !repeat {
                let _ = self.api.set_repeat(true).await;
            }
            if let Some(p) = &mut self.playback {
                p.shuffle = want;
                p.repeat = true;
            }
        } else if !u.again {
            let _ = self.start_music(s, true).await;
        } else {
            let message =
                format!("Spotify did not start \"{}\". Check that it still opens in Spotify.", s.spec().source.name);
            tracing::warn!("{message}");
            self.notice = Some(Notice { code: NoticeCode::NotStarted, message });
        }
    }

    /// Where the running block ends, as far as the song that is playing tells.
    fn land(&self, s: &Session, now: i64, playing: bool) -> Ending {
        if !playing {
            return match s.ending {
                // Pausing does not move an end that was already settled for
                // the song that was playing.
                Ending::Boundary { at_ms } | Ending::Cut { at_ms } => Ending::Cut { at_ms: at_ms.max(now) },
                // Otherwise a block without music ends on time.
                Ending::Open if now >= s.target_ms => Ending::Cut { at_ms: now },
                Ending::Open => Ending::Open,
            };
        }
        let song_end = self.playback.as_ref().and_then(|p| p.track_end_ms());
        // The song the block ends with was last seen about to end, and has
        // ended since: the block is over.
        if matches!(s.ending, Ending::Boundary { .. }) && song_end.is_some_and(|end| end < now) {
            return s.ending;
        }
        landing::decide(now, s.target_ms, s.window, song_end)
    }

    /// When the running block ends and the next one starts, once that is settled.
    fn switch_at(&self, s: &Session) -> Option<i64> {
        match s.ending {
            Ending::Boundary { at_ms } => Some(at_ms - self.settings.lead_ms as i64),
            Ending::Cut { at_ms } => Some(at_ms),
            Ending::Open => None,
        }
    }

    /// When the whole session stops, if the running block decides that:
    /// `(start of the fade, end)`.
    fn session_end(&self, s: &Session) -> Option<(i64, i64)> {
        let last = s.is_last_block();
        let end = s.anchor_ms.or(last.then_some(s.target_ms))?;
        let start = s.phases[s.idx].start_ms.unwrap_or(s.started_at_ms);
        let room = if last { (end - start) * 2 / 5 } else { i64::MAX };
        let fade = (self.settings.wind_down_secs as i64 * 1000).min(room).max(0);
        Some((end - fade, end))
    }

    /// Take the fade that ends at `end_ms` one step further, if one is due.
    async fn fade_toward(&mut self, s: &mut Session, end_ms: i64, now: i64) {
        let mut fade = match s.fade.take() {
            Some(f) if f.end_ms == end_ms => f,
            other => {
                let Some(from) = other.map(|f| f.from).or_else(|| self.volume()) else { return };
                Fade { from, start_ms: now, end_ms, steps: 0 }
            }
        };
        let span = (end_ms - fade.start_ms).max(1);
        let due = ((now - fade.start_ms) * FADE_STEPS / span + 1).min(FADE_STEPS);
        if due > fade.steps {
            fade.steps = due;
            let v = (fade.from as f64 * FADE_FACTOR.powi(due as i32)).round() as u8;
            match self.api.set_volume(v).await {
                Ok(()) => self.mirror_volume(v),
                Err(e) => tracing::debug!("fade step failed: {e}"),
            }
        }
        s.fade = Some(fade);
    }

    /// Drop the fade, if one is on, and bring the volume back.
    async fn end_fade(&mut self, s: &mut Session) {
        if let Some(f) = s.fade.take() {
            let _ = self.api.set_volume(f.from).await;
            self.mirror_volume(f.from);
        }
    }

    // ------------------------------------------------------------------
    // Snapshots
    // ------------------------------------------------------------------

    fn session_view(&self, s: &Session, done: bool) -> SessionView {
        let now = self.clock.now_ms();
        let last = s.is_last_block();
        let cur_end = if done {
            s.phases[s.idx].end_ms.unwrap_or(now)
        } else if last {
            s.anchor_ms.unwrap_or(s.target_ms)
        } else {
            s.ending.at_ms().unwrap_or(s.target_ms).max(s.target_ms - s.window.early_ms)
        };
        let later: Vec<i64> = s.phases[(s.idx + 1).min(s.phases.len())..].iter().map(|p| p.spec.nominal_ms).collect();
        let projected = timeline::project_later(cur_end, &later, s.anchor_ms);
        let mut phases = Vec::with_capacity(s.phases.len());
        for (i, p) in s.phases.iter().enumerate() {
            let (start_ms, end_ms, state) = if i < s.idx || (done && i == s.idx) {
                let st = p.start_ms.unwrap_or(s.started_at_ms);
                (st, p.end_ms.unwrap_or(st), PhaseState::Done)
            } else if i == s.idx {
                (p.start_ms.unwrap_or(now), cur_end, PhaseState::Current)
            } else if done {
                (cur_end, cur_end, PhaseState::Upcoming)
            } else {
                let (a, b) = projected[i - s.idx - 1];
                (a, b, PhaseState::Upcoming)
            };
            phases.push(PhaseView {
                index: i,
                entry: p.spec.entry,
                pomo_id: p.spec.pomo_id.clone(),
                pomo_name: p.spec.pomo_name.clone(),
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
        } else if last {
            LandingView { mode: LandingMode::Final, at_ms: Some(ends_at_ms), track_uri: None }
        } else {
            let (mode, at_ms) = match s.ending {
                Ending::Open => (LandingMode::Open, None),
                Ending::Boundary { at_ms } => (LandingMode::Song, Some(at_ms)),
                Ending::Cut { at_ms } => (LandingMode::Cut, Some(at_ms)),
            };
            LandingView { mode, at_ms, track_uri: at_ms.and_then(|_| self.current_uri()) }
        };
        SessionView {
            id: s.id,
            status: if done { SessionStatus::Done } else { SessionStatus::Running },
            current: s.idx,
            started_at_ms: s.started_at_ms,
            ends_at_ms,
            anchored: s.anchor_ms.is_some(),
            target_ms: s.target_ms,
            timer_ends_ms: if last { ends_at_ms } else { s.target_ms },
            window: s.window,
            landing,
            locked: !done && s.spec().kind == PhaseKind::Focus,
            phases,
        }
    }

    fn publish(&mut self) {
        let session = match &self.stage {
            Stage::Idle => None,
            Stage::Running(s) => Some(self.session_view(s, false)),
            Stage::Done(s) => Some(self.session_view(s, true)),
        };
        let core = SnapshotCore { playback: self.playback.clone(), session, notice: self.notice.clone() };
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
