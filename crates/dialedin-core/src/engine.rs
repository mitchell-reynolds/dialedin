//! The session engine.
//!
//! One async task owns all playback state. It mirrors what Spotify is doing
//! (by polling, and by predicting when the current song ends), runs the active
//! session, and publishes snapshots for the UI.
//!
//! Design in one line: **Spotify drives, dialedin lands.** A block plays its
//! playlist as a normal Spotify context, so shuffle, repeat and skipping behave
//! exactly as people expect, from any device or media key. The engine decides
//! where each block ends (see `landing`) and switches context there. To make a
//! song end near that moment it may put the songs after the next one in
//! another order, and it hands Spotify that order at the next change of song
//! (see `lineup`).

use crate::clock::Clock;
use crate::landing::{self, Cand, Ending, FitInput, VIEW, Window};
use crate::lineup::{self, Change};
use crate::model::*;
use crate::spotify::*;
use crate::timeline::{self, PhaseSpec};
use crate::util::Rng;
use serde::Serialize;
use std::collections::HashMap;
use std::result::Result;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// Poll cadence in clock millis.
const POLL_SESSION_MS: i64 = 5_000;
const POLL_IDLE_MS: i64 = 8_000;
const POLL_HIDDEN_MS: i64 = 30_000;
/// Music that failed to start is tried again this often.
const RETRY_MS: i64 = 5_000;
/// Every fade is three steps, each this much quieter: 100, 80, 64, 51.
const FADE_STEPS: i64 = 3;
const FADE_FACTOR: f64 = 0.8;
/// Liked Songs are played as an explicit list; this is how many we send.
const LIKED_BATCH: usize = 200;
/// What the engine does at the end of a song is timed to its last second. From
/// this long before, the position in the song is read again whenever the last
/// reading is older than `PRECISE_AGE_MS`.
const PRECISE_AHEAD_MS: i64 = 12_000;
const PRECISE_AGE_MS: i64 = 3_000;
/// Spotify can answer with what it had before for a moment after a command.
/// A new playlist's upcoming songs are read a second time this long after.
const LOOK_AGAIN_MS: i64 = 3_000;
/// A list handed to Spotify has to be playing this long after it was sent,
/// and its order has to show in Spotify's queue within `SETTLE_MS`.
const HEAR_AFTER_MS: i64 = 1_500;
const SETTLE_MS: i64 = 5_000;
/// Music that was sent to another device has to show up there within this
/// long. If it does not, Spotify is asked once more, and it gets as long again.
const MOVE_WAIT_MS: i64 = 5_000;
/// After a request Spotify turned down for a reason that passes (a device that
/// just woke up is "not found" for a moment), the second one comes this soon.
const MOVE_AGAIN_MS: i64 = 1_500;

/// How long after the music stops the bell rings.
pub const BELL_GAP_MS: i64 = 200;
/// How long after the music stops its volume comes back from the fade.
const RESTORE_AFTER_MS: i64 = 300;
/// The pause and the volume at the end each get this many tries, a second apart.
const END_TRIES: u32 = 3;

/// Wait in real time, however fast the session's clock runs.
async fn real_pause(ms: i64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms.max(0) as u64)).await;
}

/// Send a command up to `END_TRIES` times, a second apart, until Spotify takes it.
async fn tries<F: std::future::Future<Output = Result<(), SpotifyError>>>(send: impl Fn() -> F) -> bool {
    for n in 0..END_TRIES {
        if n > 0 {
            real_pause(1_000).await;
        }
        match send().await {
            Ok(()) => return true,
            Err(e) => tracing::debug!("try {} failed: {e}", n + 1),
        }
    }
    false
}

#[derive(Debug, Clone)]
pub enum Command {
    Refresh,
    /// Read the list of devices again: the device menu is open.
    Devices,
    /// What this computer is called. Its own Spotify app is listed under one
    /// of these names.
    Here(Vec<String>),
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
    /// Ends when a song does: the one that is playing or one of the next five.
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
    Unauthorized,
    Premium,
    NoDevice,
    RateLimited,
    Network,
    Error,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Notice {
    pub code: NoticeCode,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct SnapshotCore {
    pub playback: Option<Playback>,
    /// The next songs, at most `landing::VIEW` of them, in the order they will play.
    pub upcoming: Vec<Track>,
    pub devices: Vec<Device>,
    /// Which of `devices` is the Spotify app on this computer, by id.
    pub here_device: Option<String>,
    /// The device picked in dialedin, by id: what plays next plays there.
    pub chosen_device: Option<String>,
    /// The device the music is on its way to, by id.
    pub moving_to: Option<String>,
    pub session: Option<SessionView>,
    pub notice: Option<Notice>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Snapshot {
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
    /// It plays, or the person paused it. A moment after it starts, shuffle
    /// and repeat are checked once: `check_modes_at` says when.
    Started { check_modes_at: Option<i64> },
    /// It never started and the person pressed pause: the next play starts it.
    OnPlay,
    /// Spotify could not start it (network, no device): try again then.
    Retry { at_ms: i64 },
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
    /// Set while Spotify plays a list of songs the engine gave it in place of
    /// the playlist's own order: how many of them have not started yet.
    list_left: Option<usize>,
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

/// A list of songs that was just handed to Spotify, until Spotify shows it
/// took it.
struct Sent {
    at_ms: i64,
    /// Its first song.
    first: String,
    /// Spotify was seen playing after it got the list.
    heard: bool,
    /// Spotify's queue was seen in the order of the list.
    seen: bool,
}

/// What the engine does when a song ends and Spotify's order is not the one
/// wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handover {
    /// Give Spotify the lineup.
    List,
    /// Go back to the block's own playlist, at the song that is next.
    Playlist,
}

/// Spotify was asked to move the music to another device and has not shown
/// it there yet.
#[derive(Clone, Debug)]
struct Moving {
    to: Device,
    /// Music was playing: it has to be heard on the other device.
    playing: bool,
    /// When Spotify is asked again, or the move is given up.
    until_ms: i64,
    /// It has been asked a second time.
    again: bool,
}

pub struct Engine {
    api: Arc<dyn SpotifyApi>,
    clock: Clock,
    rx: mpsc::Receiver<Msg>,
    snap_tx: watch::Sender<Arc<Snapshot>>,
    events: broadcast::Sender<EngineEvent>,
    settings: Settings,
    rng: Rng,
    playback: Option<Playback>,
    /// What Spotify will play next, in its own order.
    spotify_next: Vec<Track>,
    /// The same songs in the order dialedin wants them. This is what the app
    /// shows. Its first song is always Spotify's next song.
    lineup: Vec<Track>,
    /// How many songs at the front of both lists were queued by hand.
    queued_ahead: usize,
    sent: Option<Sent>,
    /// False once Spotify stopped playing when it was handed a list of songs.
    /// Nothing is rearranged for the rest of the session then.
    lists_work: bool,
    /// The song during which a handover was last tried: one try per song.
    handover_tried: Option<String>,
    queue_again_at_ms: Option<i64>,
    devices: Vec<Device>,
    /// The names this computer goes by, as `plain_name` gives them.
    here: Vec<String>,
    /// The device picked in dialedin, by id. Music that is not on it goes
    /// there when it is next started. Forgotten once the music is moved
    /// somewhere else from Spotify itself.
    chosen: Option<String>,
    moving: Option<Moving>,
    notice: Option<Notice>,
    visible: bool,
    next_sync_ms: i64,
    devices_at_ms: i64,
    queue_stale: bool,
    backoff_until_ms: i64,
    last_core: Option<SnapshotCore>,
    last_publish_ms: i64,
    stage: Stage,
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
        rng: Rng::from_os(),
        playback: None,
        spotify_next: Vec::new(),
        lineup: Vec::new(),
        queued_ahead: 0,
        sent: None,
        lists_work: true,
        handover_tried: None,
        queue_again_at_ms: None,
        devices: Vec::new(),
        here: Vec::new(),
        chosen: None,
        moving: None,
        notice: None,
        visible: true,
        next_sync_ms: 0,
        devices_at_ms: i64::MIN / 2,
        queue_stale: true,
        backoff_until_ms: 0,
        last_core: None,
        last_publish_ms: 0,
        stage: Stage::Idle,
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

fn uri_at(list: &[Track], i: usize) -> Option<&str> {
    list.get(i).map(|t| t.uri.as_str())
}

fn no_session() -> EngineError {
    EngineError::Invalid("No session is running.".into())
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
        if let Stage::Running(s) = &self.stage {
            let moments = [
                self.switch_at(s),
                self.handover(s).map(|(at, _)| at),
                s.fade.as_ref().and_then(Fade::next_step_ms),
                match s.music {
                    Music::Retry { at_ms } => Some(at_ms),
                    _ => None,
                },
                self.session_end(s).map(|(fade, end)| if now < fade { fade } else { end }),
            ];
            at = moments.into_iter().flatten().fold(at, i64::min);
        }
        (at - now).clamp(10, 1_000)
    }

    async fn tick(&mut self) {
        let now = self.clock.now_ms();
        if now >= self.next_sync_ms && now >= self.backoff_until_ms {
            self.sync().await;
        }
        match self.take_running() {
            Some(mut s) => {
                let over = self.drive(&mut s).await;
                self.stage = if over { Stage::Done(s) } else { Stage::Running(s) };
            }
            // With no block to land, the app shows Spotify's own order.
            None => self.lineup.clone_from(&self.spotify_next),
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

    async fn sync(&mut self) {
        let now = self.clock.now_ms();
        if self.queue_again_at_ms.is_some_and(|at| now >= at) {
            self.queue_again_at_ms = None;
            self.queue_stale = true;
        }
        let prev_uri = self.current_uri();
        let prev_progress = self.playback.as_ref().map(|p| p.progress_ms);
        let prev_device = self.device_id();
        match self.api.playback().await {
            Ok(pb) => {
                let now = self.clock.now_ms();
                self.playback = pb.map(|mut p| {
                    p.fetched_at_ms = now;
                    p
                });
                if self.device_id() != prev_device {
                    self.device_changed();
                }
                let uri = self.current_uri();
                let restarted = uri.is_some()
                    && uri == prev_uri
                    && matches!((prev_progress, self.playback.as_ref()), (Some(a), Some(p)) if p.progress_ms + 5_000 < a);
                if uri != prev_uri {
                    self.song_started(uri.as_deref());
                }
                if uri != prev_uri || restarted {
                    self.queue_stale = true;
                }
                self.hear_list(now);
                let over = match self.notice.as_ref().map(|n| n.code) {
                    Some(NoticeCode::NoDevice) => self.playback.is_some(),
                    Some(NoticeCode::Network | NoticeCode::RateLimited | NoticeCode::Error) => true,
                    Some(NoticeCode::Unauthorized | NoticeCode::Premium) | None => false,
                };
                if over {
                    self.notice = None;
                }
            }
            Err(e) => self.problem(e),
        }
        if self.playback.is_none() {
            self.spotify_next.clear();
            self.lineup.clear();
            self.queued_ahead = 0;
        } else if self.queue_stale {
            match self.api.queue().await {
                Ok(q) => self.absorb_queue(q.upcoming),
                Err(e) => self.problem(e),
            }
        }
        let now = self.clock.now_ms();
        if self.sent.as_ref().is_some_and(|s| s.heard && (s.seen || now >= s.at_ms + SETTLE_MS)) {
            self.sent = None;
        }
        let age = now - self.devices_at_ms;
        if self.moving.is_some() || age > 60_000 || (self.playback.is_none() && age > 15_000) {
            self.read_devices().await;
        }
        self.tend_move().await;
        self.schedule_sync();
    }

    async fn read_devices(&mut self) {
        self.devices_at_ms = self.clock.now_ms();
        match self.api.devices().await {
            Ok(d) => self.devices = d,
            Err(e) => self.problem(e),
        }
    }

    fn device_id(&self) -> Option<String> {
        self.playback.as_ref().map(|p| p.device.id.clone())
    }

    /// The music is on another device than at the last look.
    fn device_changed(&mut self) {
        // The list says which device is active, so it is out of date too.
        self.devices_at_ms = i64::MIN / 2;
        // Moved from Spotify itself: the device picked here is not the one
        // the person wants any more.
        let on = self.device_id();
        if self.moving.is_none() && on.is_some() && on != self.chosen {
            self.chosen = None;
        }
    }

    /// A move is over when Spotify shows the music on the other device. A
    /// device that woke up a moment ago can miss the request, so Spotify is
    /// asked a second time before the move is given up.
    async fn tend_move(&mut self) {
        let Some(m) = self.moving.clone() else { return };
        let now = self.clock.now_ms();
        if let Some(on) = self.playback.as_ref().map(|p| &p.device).filter(|on| on.is(&m.to)) {
            self.chosen = Some(on.id.clone());
            self.moving = None;
            return;
        }
        if now < m.until_ms {
            return;
        }
        self.moving = None;
        // With nothing playing there was nothing to move. The device is still
        // the one picked: what plays next is started there.
        if !m.playing {
            return;
        }
        // The list of devices was read a moment ago, in `sync`.
        let to = self.devices.iter().find(|d| d.is(&m.to)).cloned();
        if let Some(to) = to.filter(|_| !m.again) {
            match self.api.transfer(&to.id, true).await {
                Ok(()) => {
                    self.chosen = Some(to.id.clone());
                    self.moving = Some(Moving { to, playing: true, until_ms: now + MOVE_WAIT_MS, again: true });
                    return;
                }
                Err(e) => tracing::warn!("moving the music to {} failed again: {e}", to.name),
            }
        }
        self.chosen = None;
        let still = match &self.playback {
            Some(p) if p.is_playing => format!(" It is still playing on {}.", p.device.name),
            _ => String::new(),
        };
        self.toast("error", format!("Spotify did not move the music to {}.{still}", m.to.name));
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
        if let Some(end) = self.playback.as_ref().and_then(|p| p.track_end_ms()) {
            let boundary = end + 400;
            if boundary > now && boundary < next {
                next = boundary;
            }
        }
        if self.sent.is_some() || self.moving.is_some() {
            next = next.min(now + 1_000);
        }
        if let Some(at) = self.queue_again_at_ms {
            next = next.min(at.max(now));
        }
        self.next_sync_ms = next;
    }

    fn current_uri(&self) -> Option<String> {
        self.playback.as_ref().and_then(|p| p.item.as_ref()).map(|t| t.uri.clone())
    }

    fn is_playing(&self) -> bool {
        self.playback.as_ref().is_some_and(|p| p.is_playing)
    }

    /// How many songs at the front of the lineup stay where Spotify has them:
    /// the songs queued by hand, and the next song after those. Whoever
    /// presses Next, in the app or on a media key, hears the song shown as next.
    fn pinned(&self) -> usize {
        self.queued_ahead + 1
    }

    /// Another song plays. If it is one of the songs that were about to come,
    /// it leaves both lists, and so do the songs skipped to get to it (Next
    /// pressed a few times between two looks at Spotify).
    fn song_started(&mut self, uri: Option<&str>) {
        self.handover_tried = None;
        let Some(at) = uri.and_then(|u| self.spotify_next.iter().take(VIEW).position(|t| t.uri == u)) else { return };
        let gone = at + 1;
        for t in self.spotify_next.drain(..gone) {
            if let Some(i) = self.lineup.iter().position(|l| l.uri == t.uri) {
                self.lineup.remove(i);
            }
        }
        self.queued_ahead = self.queued_ahead.saturating_sub(gone);
        self.lineup = lineup::rebase(&self.lineup, &self.spotify_next, self.pinned());
        if let Some(left) = self.running_mut().and_then(|s| s.list_left.as_mut()) {
            *left = left.saturating_sub(gone);
        }
    }

    /// A list was handed to Spotify a moment ago: is it playing? Spotify has
    /// been seen to accept a list and go quiet instead.
    fn hear_list(&mut self, now: i64) {
        let Some(sent) = self.sent.as_mut().filter(|s| !s.heard && now >= s.at_ms + HEAR_AFTER_MS) else { return };
        let quiet = match &self.playback {
            None => true,
            Some(Playback { item: None, .. }) => true,
            Some(Playback { item: Some(t), is_playing, progress_ms, .. }) => {
                !is_playing && (t.uri != sent.first || *progress_ms < HEAR_AFTER_MS)
            }
        };
        if quiet {
            tracing::warn!("Spotify stopped when it was given a list of songs; playing the playlist as it is");
            self.lists_work = false;
        } else {
            sent.heard = true;
        }
    }

    /// Take in Spotify's fresh list of upcoming songs.
    fn absorb_queue(&mut self, fresh: Vec<Track>) {
        let now = self.clock.now_ms();
        let queued = self.queued_ahead;
        match lineup::relate(&self.spotify_next, &fresh, queued) {
            Change::Same => {
                if let Some(sent) = &mut self.sent {
                    sent.seen = true;
                }
            }
            Change::Queued(n) => self.queued_ahead += n,
            Change::Different => {
                if self.sent.as_ref().is_some_and(|s| !s.seen && now < s.at_ms + SETTLE_MS) {
                    // Spotify has not caught up with the list it was just given.
                    self.soon(1_000);
                    return;
                }
                let still_queued = queued <= fresh.len()
                    && queued <= self.spotify_next.len()
                    && lineup::agree(&self.spotify_next[..queued], &fresh[..queued]);
                if !still_queued {
                    self.queued_ahead = 0;
                }
                // A new order altogether: nothing of the old one is kept.
                self.lineup.clear();
            }
        }
        self.lineup = lineup::rebase(&self.lineup, &fresh, self.pinned());
        self.spotify_next = fresh;
        self.queue_stale = false;
    }

    fn problem(&mut self, e: SpotifyError) {
        let now = self.clock.now_ms();
        let code = match &e {
            SpotifyError::Unauthorized => NoticeCode::Unauthorized,
            SpotifyError::PremiumRequired => NoticeCode::Premium,
            SpotifyError::NoDevice => NoticeCode::NoDevice,
            SpotifyError::RateLimited(secs) => {
                self.backoff_until_ms = now + (*secs as i64).clamp(1, 120) * 1000;
                NoticeCode::RateLimited
            }
            SpotifyError::Network(_) => NoticeCode::Network,
            _ => NoticeCode::Error,
        };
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
        // The volume of a device the music is on its way to is not known yet.
        if self.moving.is_some() {
            return None;
        }
        let d = &self.playback.as_ref()?.device;
        if d.supports_volume { d.volume_percent } else { None }
    }

    /// The music was just paused: what is known of it says so right away.
    fn mirror_paused(&mut self) {
        let now = self.clock.now_ms();
        if let Some(p) = &mut self.playback {
            p.progress_ms = p.progress_at(now);
            p.fetched_at_ms = now;
            p.is_playing = false;
        }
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
            Command::Devices => self.read_devices().await,
            Command::Here(names) => {
                self.here = names.iter().map(|n| plain_name(n)).filter(|n| !n.is_empty()).collect();
            }
            Command::SetVisible(v) => {
                self.visible = v;
                if v {
                    self.soon(0);
                }
            }
            Command::UpdateSettings(s) => self.settings = s,
            Command::PlaySource { source, order, track_uri } => self.play_source(source, order, track_uri).await?,
            // Pausing is about the music only: the timer keeps running.
            Command::Pause => {
                if let Some(s) = self.running_mut()
                    && matches!(s.music, Music::Retry { .. })
                {
                    s.music = Music::OnPlay;
                }
                // A pause is not Spotify going quiet over a list.
                if let Some(sent) = &mut self.sent {
                    sent.heard = true;
                }
                // Nor does music on its way to another device have to arrive playing.
                if let Some(m) = &mut self.moving {
                    m.playing = false;
                }
                self.api.pause().await?;
                self.mirror_paused();
                self.soon(700);
            }
            Command::Resume => self.resume().await?,
            Command::Next => {
                if let Some(list) = self.list_after_skip()
                    && let Some(mut s) = self.take_running()
                {
                    let res = self.play_list(&mut s, list).await;
                    self.stage = Stage::Running(s);
                    res?;
                } else {
                    self.api.next().await?;
                }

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
                if let Some(f) = self.running_mut().and_then(|s| s.fade.as_mut()) {
                    f.from = v;
                }
            }
            Command::Shuffle(on) => {
                // A rearranged list plays in the order it was given, with
                // Spotify's own shuffle off. Shuffle on is what it already is;
                // shuffle off brings the playlist back when this song ends.
                if self.running().is_none_or(|s| s.list_left.is_none()) {
                    self.api.set_shuffle(on).await?;
                    if let Some(p) = &mut self.playback {
                        p.shuffle = on;
                    }
                }
                if let Some(s) = self.running_mut() {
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
            Command::Transfer(id) => self.transfer(id).await?,
            Command::QueueAdd(uri) => {
                self.unlocked("Music is")?;
                self.api.add_to_queue(&uri).await?;
                self.queue_stale = true;
                self.soon(400);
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
                self.sent = None;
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
                let now = self.clock.now_ms();
                let Some(s) = self.running_mut() else { return Err(no_session()) };
                let wanted = s.target_ms + ms;
                if wanted <= now {
                    return Err(EngineError::Invalid("This block has less time left than that.".into()));
                }
                let target = s.anchor_ms.map_or(wanted, |a| wanted.min(a.max(now)));
                if target == s.target_ms {
                    return Err(EngineError::Invalid("This session has a set ending time.".into()));
                }
                s.target_ms = target;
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

    /// During a Focus Block nothing about the music can change, for any
    /// block, and the pomos that follow stay as they are. More can be added.
    fn unlocked(&self, what: &str) -> Result<(), EngineError> {
        match self.running() {
            Some(s) if s.spec().kind == PhaseKind::Focus => {
                Err(EngineError::Locked(format!("{what} locked in until this Focus Block ends.")))
            }
            _ => Ok(()),
        }
    }

    /// Move (`to`) or drop (`None`) a pomo that has not started.
    fn rearrange(&mut self, entry: usize, to: Option<usize>) -> Result<(), EngineError> {
        self.unlocked("Pomos are")?;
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
        }
        s.phases.extend(later);
        if found { Ok(()) } else { Err(EngineError::Invalid("That pomo has already started.".into())) }
    }

    async fn play_source(
        &mut self,
        source: Source,
        order: Option<PlayOrder>,
        track_uri: Option<String>,
    ) -> Result<(), EngineError> {
        self.unlocked("Music is")?;
        if source.is_silence() {
            return Err(EngineError::Invalid("Silence is for a Recharge Block.".into()));
        }
        let shuffle = match order {
            Some(o) => o == PlayOrder::Shuffle,
            None => self.playback.as_ref().map(|p| p.shuffle).unwrap_or(false),
        };
        let req = match source.kind {
            SourceKind::Liked => {
                let mut uris: Vec<String> = self.liked_tracks().await?.iter().map(|t| t.uri.clone()).collect();
                if let Some(u) = &track_uri {
                    match uris.iter().position(|x| x == u) {
                        Some(i) => uris.rotate_left(i),
                        // Liked since the list was read: it plays first all the same.
                        None => uris.insert(0, u.clone()),
                    }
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
        self.play_with_fallback(req).await?;
        if order.is_some() {
            let _ = self.api.set_shuffle(shuffle).await;
        }
        // During a Recharge Block, playing something else just changes what this
        // block sounds like.
        if let Some(s) = self.running_mut() {
            let spec = &mut s.phases[s.idx].spec;
            spec.source = source;
            if let Some(o) = order {
                spec.order = o;
            }
            s.music = Music::Started { check_modes_at: None };
            s.list_left = None;
        }
        self.new_music_plays(600);
        Ok(())
    }

    async fn resume(&mut self) -> Result<(), EngineError> {
        if let Some(mut s) = self.take_running() {
            let start = !matches!(s.music, Music::Started { .. });
            let res = if start { self.start_music(&mut s, None).await } else { Ok(()) };
            self.stage = Stage::Running(s);
            if start {
                return Ok(res?);
            }
        }
        self.play_with_fallback(PlayRequest::resume()).await?;
        let now = self.clock.now_ms();
        if let Some(p) = &mut self.playback {
            p.fetched_at_ms = now;
            p.is_playing = true;
        }
        self.soon(700);
        Ok(())
    }

    /// Move the music to the device `id`. With nothing playing there is
    /// nothing to move, and the device is the one that plays next.
    async fn transfer(&mut self, id: String) -> Result<(), EngineError> {
        let listed = self.devices.iter().find(|d| d.id == id).cloned();
        if let Some(d) = listed.as_ref().filter(|d| d.is_restricted) {
            return Err(EngineError::Invalid(format!("Spotify does not let other apps play on {}.", d.name)));
        }
        // The music is there already. (While it is on its way somewhere
        // else, picking the device it is still on calls it back.)
        if self.moving.is_none() && self.device_id().as_deref() == Some(id.as_str()) {
            self.chosen = Some(id);
            return Ok(());
        }
        // A fade belongs to the device it began on, and so does the volume
        // that comes back after it.
        if let Some(mut s) = self.take_running() {
            self.end_fade(&mut s).await;
            self.stage = Stage::Running(s);
        }
        let to = listed.unwrap_or_else(|| Device {
            id: id.clone(),
            name: "that device".into(),
            kind: String::new(),
            is_active: false,
            volume_percent: None,
            supports_volume: false,
            is_restricted: false,
        });
        let playing = self.is_playing();
        let now = self.clock.now_ms();
        let until_ms = match self.api.transfer(&id, playing).await {
            Ok(()) => Some(now + MOVE_WAIT_MS),
            // Music that plays has to arrive: Spotify is asked again shortly.
            Err(SpotifyError::NoDevice | SpotifyError::NotFound | SpotifyError::Api { status: 500.., .. })
                if playing =>
            {
                Some(now + MOVE_AGAIN_MS)
            }
            // Spotify has nothing to move and says so in several ways.
            Err(
                SpotifyError::NoDevice | SpotifyError::NotFound | SpotifyError::Forbidden(_) | SpotifyError::Api { .. },
            ) if !playing => None,
            Err(e) => return Err(e.into()),
        };
        self.moving = until_ms.map(|until_ms| Moving { to, playing, until_ms, again: false });
        self.chosen = Some(id);
        self.devices_at_ms = i64::MIN / 2;
        // Music that could not start for want of a device starts there now.
        if let Some(s) = self.running_mut()
            && matches!(s.music, Music::Retry { .. })
        {
            s.music = Music::Retry { at_ms: now };
        }
        self.soon(700);
        Ok(())
    }

    async fn play_with_fallback(&mut self, mut req: PlayRequest) -> Result<(), SpotifyError> {
        // The device picked here is named for as long as the music is not on it.
        let mut picked = false;
        if req.device_id.is_none() {
            req.device_id = match (&self.playback, &self.chosen) {
                (Some(p), Some(chosen)) if p.device.id != *chosen => {
                    picked = true;
                    Some(chosen.clone())
                }
                (Some(_), _) => None,
                (None, _) => self.pick_device().await?,
            };
        }
        let res = self.play_or_pick_again(req).await;
        // It gets one try. If it will not play, the next try goes to the
        // device Spotify is on, as if nothing had been picked.
        let passing = matches!(res, Err(SpotifyError::Network(_) | SpotifyError::RateLimited(_)));
        if picked && res.is_err() && !passing {
            self.chosen = None;
            self.moving = None;
        }
        res
    }

    async fn play_or_pick_again(&mut self, mut req: PlayRequest) -> Result<(), SpotifyError> {
        match self.api.play(req.clone()).await {
            Ok(()) => Ok(()),
            Err(SpotifyError::NoDevice) => {
                self.playback = None;
                // The device that was picked is gone: another one will do.
                if req.device_id.is_some() && req.device_id == self.chosen {
                    self.chosen = None;
                    self.moving = None;
                }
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

    /// The device to start music on when none is playing: the one picked
    /// here, the active one, this computer, any computer, any device at all.
    async fn pick_device(&mut self) -> Result<Option<String>, SpotifyError> {
        let devices = self.api.devices().await?;
        self.devices_at_ms = self.clock.now_ms();
        self.devices = devices;
        let free = || self.devices.iter().filter(|d| !d.is_restricted);
        let pick = free()
            .find(|d| Some(&d.id) == self.chosen.as_ref())
            .or_else(|| self.devices.iter().find(|d| d.is_active))
            .or_else(|| device_here(&self.devices, &self.here).filter(|d| !d.is_restricted))
            .or_else(|| free().find(|d| d.is_computer()))
            .or_else(|| free().next());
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
            let page = self.api.liked_tracks(offset).await?;
            all.extend(page.items.into_iter().filter(|t| t.playable));
            // The page says where the next one starts: entries it left out still count.
            match page.next.and_then(|n| n.parse().ok()) {
                Some(next) if next > offset && all.len() < 600 => offset = next,
                _ => break,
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
        // Songs liked since the last session count in this one.
        self.liked = None;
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
            music: Music::Started { check_modes_at: None },
            list_left: None,
        };
        self.next_session_id += 1;
        // A session this one replaces stays until the new music plays.
        self.begin_phase(&mut s).await?;
        self.lists_work = true;
        if let Stage::Running(mut old) | Stage::Done(mut old) = std::mem::replace(&mut self.stage, Stage::Running(s)) {
            // Its fade would leave the new session quiet.
            self.end_fade(&mut old).await;
        }
        Ok(())
    }

    /// Start the block at `s.idx`: its clock first, then its music. If the music
    /// fails to start, the clock keeps running and `drive` tries again.
    async fn begin_phase(&mut self, s: &mut Session) -> Result<(), SpotifyError> {
        let now = self.clock.now_ms();
        let nominal = s.spec().nominal_ms;
        let later: i64 = s.phases[s.idx + 1..].iter().map(|p| p.spec.nominal_ms).sum();
        s.target_ms = timeline::target_end(now, nominal, later, s.anchor_ms);
        s.window = landing::window(s.target_ms - now);
        s.phases[s.idx].start_ms = Some(now);
        s.ending = Ending::Open;
        self.start_music(s, None).await?;
        let spec = s.spec();
        let _ = self.events.send(EngineEvent::PhaseChanged {
            kind: spec.kind,
            pomo_name: spec.pomo_name.clone(),
            source_name: spec.source.name.clone(),
            index: s.idx,
        });
        Ok(())
    }

    /// Start the running block's music: from the top, or at the song `first`
    /// when the song that was due next should still come next. If it cannot
    /// start, it is tried again every few seconds.
    async fn start_music(&mut self, s: &mut Session, first: Option<&str>) -> Result<(), SpotifyError> {
        let spec = s.spec().clone();
        let result = self.play_phase(&spec, first).await;
        let now = self.clock.now_ms();
        match &result {
            // Silence has no shuffle or repeat to check.
            Ok(()) => self.playlist_plays(s, (!spec.source.is_silence()).then_some(now + 2_500)),
            Err(e) => {
                s.music = Music::Retry { at_ms: now + RETRY_MS };
                self.problem(e.clone());
            }
        }
        result
    }

    /// The block's own music was just started.
    fn playlist_plays(&mut self, s: &mut Session, check_modes_at: Option<i64>) {
        s.music = Music::Started { check_modes_at };
        s.list_left = None;
        self.new_music_plays(700);
    }

    /// Something else was just started: what Spotify had lined up is gone.
    fn new_music_plays(&mut self, look_in_ms: i64) {
        self.sent = None;
        // Of the songs that were coming, only those queued by hand still are.
        self.spotify_next.truncate(self.queued_ahead);
        self.lineup.truncate(self.queued_ahead);
        self.queue_stale = true;
        self.queue_again_at_ms = Some(self.clock.now_ms() + LOOK_AGAIN_MS);
        self.soon(look_in_ms);
    }

    async fn play_phase(&mut self, spec: &PhaseSpec, first: Option<&str>) -> Result<(), SpotifyError> {
        let shuffle = spec.order == PlayOrder::Shuffle;
        // Where to start: at `first` when it is given; otherwise an in-order
        // source goes on where its last block stopped.
        let cursor = self.cursors.get(&spec.source.uri).filter(|_| !shuffle).cloned();
        let start = first.map(str::to_string).or(cursor);
        let req = match spec.source.kind {
            SourceKind::Liked => {
                let tracks = self.liked_tracks().await?;
                let mut uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                if shuffle {
                    self.rng.shuffle(&mut uris);
                }
                if let Some(i) = start.as_ref().and_then(|start| uris.iter().position(|u| u == start)) {
                    uris.rotate_left(i);
                }
                uris.truncate(LIKED_BATCH);
                PlayRequest::tracks(uris)
            }
            // Nothing to pause is as quiet as it gets.
            SourceKind::Silence => {
                return match self.api.pause().await {
                    Ok(()) | Err(SpotifyError::NoDevice | SpotifyError::NotFound) => {
                        self.mirror_paused();
                        Ok(())
                    }
                    Err(e) => Err(e),
                };
            }
            SourceKind::Artist => PlayRequest::context(spec.source.uri.clone()),
            SourceKind::Playlist | SourceKind::Album => {
                let mut r = PlayRequest::context(spec.source.uri.clone());
                r.offset = match (start, spec.source.total) {
                    (Some(start), _) => Some(Offset::Uri(start)),
                    (None, Some(total)) if shuffle && total > 1 => {
                        Some(Offset::Position(self.rng.below(total as usize) as u32))
                    }
                    _ => None,
                };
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

    /// Hand Spotify `list` to play from its first song on, in place of what it
    /// had lined up.
    async fn play_list(&mut self, s: &mut Session, list: Vec<Track>) -> Result<(), SpotifyError> {
        let Some(first) = list.first().map(|t| t.uri.clone()) else { return Ok(()) };
        let mut req = PlayRequest::tracks(list.iter().map(|t| t.uri.clone()).collect());
        // With shuffle still on, Spotify could start at any song of the list.
        req.offset = Some(Offset::Position(0));
        self.api.play(req).await?;
        // Shuffle goes off only now: turned off before, it would have changed
        // which song is next.
        if self.playback.as_ref().is_none_or(|p| p.shuffle)
            && let Err(e) = self.api.set_shuffle(false).await
        {
            tracing::debug!("set_shuffle failed: {e}");
        }
        if let Some(p) = &mut self.playback {
            p.shuffle = false;
        }
        let now = self.clock.now_ms();
        s.music = Music::Started { check_modes_at: Some(now + 2_500) };
        s.list_left = Some(list.len());
        self.sent = Some(Sent { at_ms: now, first, heard: false, seen: false });
        // The first song leaves both lists when it is seen playing.
        self.spotify_next.clone_from(&list);
        self.lineup = list;
        self.queue_stale = true;
        self.soon(700);
        Ok(())
    }

    /// Remember where an in-order source stopped so the next block resumes there.
    fn save_cursor(&mut self, s: &Session, clean: bool) {
        let spec = s.spec();
        if spec.order != PlayOrder::InOrder || !matches!(s.music, Music::Started { .. }) {
            return;
        }
        // After a clean ending the next context track is where we resume; after
        // a cut, the interrupted song starts again.
        let resume = if clean { self.spotify_next.first().map(|t| t.uri.clone()) } else { None };
        if let Some(uri) = resume.or_else(|| self.current_uri()) {
            self.cursors.insert(spec.source.uri.clone(), uri);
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
        self.end_music(false, false, restore).await;
    }

    /// End the session. `natural` means the timeline ran out (bell and all).
    async fn finish(&mut self, s: &mut Session, natural: bool) {
        let now = self.clock.now_ms();
        s.phases[s.idx].end_ms = Some(now);
        let restore = s.fade.take().map(|f| f.from);
        self.end_music(natural && self.settings.pause_at_end, natural && self.settings.bell, restore).await;
        self.sent = None;
        let _ = self.events.send(EngineEvent::SessionDone);
        self.soon(600);
    }

    async fn set_source(&mut self, index: usize, source: Source, order: Option<PlayOrder>) -> Result<(), EngineError> {
        self.unlocked("Music is")?;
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
            if index == s.idx { self.start_music(&mut s, None).await.map_err(EngineError::from) } else { Ok(()) }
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
        let playing = matches!(s.music, Music::Started { .. }) && self.is_playing();

        // Where this block lands. The last block of the session does not land: it
        // ends on its target, with the fade above.
        let ending = if winding_down || s.is_last_block() {
            self.lineup.clone_from(&self.spotify_next);
            Ending::Open
        } else {
            self.land(s, now, playing)
        };
        s.ending = ending;

        // There is one fade at most: the session's last minutes, or the seconds
        // before a song is cut. Whatever else was fading comes back up.
        let cut_fade = self.settings.cut_fade_secs as i64 * 1000;
        let fade_to = match (session_end, s.ending) {
            (Some((fade, end)), _) if now >= fade => Some(end),
            (_, Ending::Cut { at_ms }) if playing && cut_fade > 0 && now >= at_ms - cut_fade => Some(at_ms),
            _ => None,
        };
        match fade_to {
            Some(end) if now < end => self.fade_toward(s, end, now).await,
            // The moment itself: whoever stops the music brings the volume back.
            Some(_) => {}
            None => self.end_fade(s).await,
        }
        if winding_down {
            return false;
        }

        let handover = self.handover(s);
        if self.switch_at(s).is_some_and(|at| now >= at) {
            self.advance(s).await;
        } else if let Some((_, what)) = handover.filter(|(at, _)| now >= *at) {
            self.hand_over(s, what).await;
        } else {
            // Both happen in the last second of the song that is playing.
            let lead = self.settings.lead_ms as i64;
            let song_end = match s.ending {
                Ending::Boundary { after: 0, at_ms } => Some(at_ms),
                _ => handover.map(|(at, _)| at + lead),
            };
            let stale = self.playback.as_ref().is_some_and(|p| now - p.fetched_at_ms > PRECISE_AGE_MS);
            if stale && song_end.is_some_and(|end| end - now > 2_500 && end - now <= PRECISE_AHEAD_MS) {
                self.next_sync_ms = now;
                // Before a handover, Spotify's own order is read once more too.
                self.queue_stale |= handover.is_some();
            }
        }
        false
    }

    /// Keep the block's own music going.
    async fn tend_music(&mut self, s: &mut Session, now: i64) {
        // Spotify went quiet over a list: back to the playlist itself, at the
        // song that was due.
        if !self.lists_work
            && let Some(sent) = self.sent.take()
        {
            let _ = self.start_music(s, Some(&sent.first)).await;
        }
        match s.music {
            Music::Retry { at_ms } if now >= at_ms => {
                let _ = self.start_music(s, None).await;
            }
            // Something plays again, started from Spotify itself.
            Music::OnPlay if self.is_playing() => {
                let _ = self.start_music(s, None).await;
            }
            Music::Started { check_modes_at: Some(at) } if now >= at => self.check_modes(s, at).await,
            _ => {}
        }
        // A list the engine gave plays from no playlist at all. Once Spotify
        // names one again, the person started it there and the list is gone.
        let from_a_playlist = self.playback.as_ref().is_some_and(|p| p.context_uri.is_some());
        if s.list_left.is_some() && self.sent.is_none() && from_a_playlist {
            s.list_left = None;
        }
    }

    /// Shuffle and repeat are set right after playback starts, when a freshly
    /// woken device sometimes ignores them. Check once, a moment later.
    async fn check_modes(&mut self, s: &mut Session, at: i64) {
        let Some(pb) = self.playback.as_ref().filter(|p| p.fetched_at_ms >= at - 1_500) else { return };
        let (shuffle, repeat) = (pb.shuffle, pb.repeat);
        s.music = Music::Started { check_modes_at: None };
        // A list the engine gave plays in the order it has.
        let want = s.shuffled() && s.list_left.is_none();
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

    /// Whether the songs after the next one may be put in another order.
    /// "In order" is never reordered: those blocks end on a natural boundary
    /// or with a fade.
    fn rearranging(&self, s: &Session) -> bool {
        self.lists_work && s.shuffled()
    }

    /// Where the running block ends, with the upcoming songs put in the order
    /// that takes.
    fn land(&mut self, s: &Session, now: i64, playing: bool) -> Ending {
        let rearranging = self.rearranging(s);
        if !rearranging {
            self.lineup.clone_from(&self.spotify_next);
        }
        // Pausing does not move an end that was already settled for the song
        // that was playing. Otherwise a block without music ends on time: `fit`.
        if !playing && let Ending::Boundary { after: 0, at_ms } | Ending::Cut { at_ms } = s.ending {
            return Ending::Cut { at_ms: at_ms.max(now) };
        }
        let next: Vec<Cand> = self.lineup.iter().map(cand).collect();
        let fit = landing::fit(&FitInput {
            now_ms: now,
            target_ms: s.target_ms,
            window: s.window,
            cur_end_ms: self.playback.as_ref().and_then(|p| p.track_end_ms()).filter(|_| playing),

            next: &next,
            pinned: if rearranging { self.pinned() } else { next.len() },
        });
        if !fit.order.iter().copied().eq(0..next.len()) {
            self.lineup = fit.order.iter().map(|&i| self.lineup[i].clone()).collect();
        }
        fit.ending
    }

    /// When the running block ends and the next one starts, once that is settled.
    fn switch_at(&self, s: &Session) -> Option<i64> {
        match s.ending {
            Ending::Boundary { after: 0, at_ms } => Some(at_ms - self.settings.lead_ms as i64),
            Ending::Cut { at_ms } => Some(at_ms),
            _ => None,
        }
    }

    /// What has to happen when the song that is playing ends, and when (a
    /// moment before, like a block switch). Nothing, as long as Spotify's own
    /// order is the one wanted.
    fn handover(&self, s: &Session) -> Option<(i64, Handover)> {
        let pb = self.playback.as_ref()?;
        let end = pb.track_end_ms()?;
        let waiting = !matches!(s.music, Music::Started { .. })
            || self.sent.is_some()
            // Songs queued by hand play first, and no list can go around them.
            || self.queued_ahead > 0
            || self.handover_tried.as_deref() == pb.item.as_ref().map(|t| t.uri.as_str())
            // The block ends before this song does.
            || matches!(s.ending, Ending::Boundary { after: 0, .. } | Ending::Cut { .. });
        if waiting {
            return None;
        }
        let what = match s.list_left {
            // A list that has run out would start over, and a list is not
            // "in order".
            Some(left) if left == 0 || !s.shuffled() => Handover::Playlist,
            _ if uri_at(&self.lineup, 1) != uri_at(&self.spotify_next, 1) => Handover::List,
            _ => return None,
        };
        Some((end - self.settings.lead_ms as i64, what))
    }

    async fn hand_over(&mut self, s: &mut Session, what: Handover) {
        self.handover_tried = self.current_uri();
        let res = match what {
            Handover::List => self.play_list(s, self.lineup.clone()).await,
            Handover::Playlist => {
                let spec = s.spec().clone();
                let first = uri_at(&self.lineup, 0).map(str::to_string);
                let res = self.play_phase(&spec, first.as_deref()).await;
                if res.is_ok() {
                    self.playlist_plays(s, Some(self.clock.now_ms() + 2_500));
                }
                res
            }
        };
        // The music plays on in Spotify's own order; the next song gets
        // another try.
        if let Err(e) = res {
            self.problem(e);
        }
    }

    /// The Next button always plays the song shown as next. Pressing it leaves
    /// the songs behind that one more time or less, so they are fitted again
    /// first. This is the list to hand Spotify when its own order no longer
    /// does; `None` when a plain "next" is enough.
    fn list_after_skip(&self) -> Option<Vec<Track>> {
        let s = self.running()?;
        let now = self.clock.now_ms();
        let fitting = self.rearranging(s)
            && !s.is_last_block()
            && !self.session_end(s).is_some_and(|(fade, _)| now >= fade)
            && matches!(s.music, Music::Started { .. })
            && self.is_playing()
            && self.queued_ahead == 0
            && self.sent.is_none();
        if !fitting {
            return None;
        }
        let (first, rest) = self.lineup.split_first()?;
        let next: Vec<Cand> = rest.iter().map(cand).collect();
        let fit = landing::fit(&FitInput {
            now_ms: now,
            target_ms: s.target_ms,
            window: s.window,
            cur_end_ms: Some(now + first.duration_ms),
            next: &next,
            pinned: 0,
        });
        let list: Vec<Track> = std::iter::once(first).chain(fit.order.iter().map(|&i| &rest[i])).cloned().collect();
        (uri_at(&list, 1) != uri_at(&self.spotify_next, 1)).then_some(list)
    }

    /// When the whole session stops, if the running block decides that:
    /// `(start of the fade, end)`.
    fn session_end(&self, s: &Session) -> Option<(i64, i64)> {
        let last = s.is_last_block();
        // The last block ends the session when it is over, at the ending time
        // or before it. Any other block does only once that time has come.
        let end = if last { s.target_ms } else { s.anchor_ms? };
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
        let restore = s.fade.take().map(|f| f.from);
        self.end_music(false, false, restore).await;
    }

    /// Stop the music when `pause`, ring the bell when `bell`, and bring the
    /// volume back to `restore`. Spotify gets `END_TRIES` at each; if it still
    /// says no, the person is told.
    async fn end_music(&mut self, pause: bool, bell: bool, restore: Option<u8>) {
        let api = self.api.clone();
        let paused = !pause || tries(|| api.pause()).await;
        if pause && paused {
            self.mirror_paused();
        }
        if bell {
            // The bell rings into silence, not onto the last note.
            real_pause(BELL_GAP_MS).await;
            let _ = self.events.send(EngineEvent::Bell);
        }
        let mut restored = true;
        if let Some(v) = restore {
            // Volume comes back only after the music stopped.
            if pause {
                real_pause(RESTORE_AFTER_MS - if bell { BELL_GAP_MS } else { 0 }).await;
            }
            restored = tries(|| api.set_volume(v)).await;
            if restored {
                self.mirror_volume(v);
            }
        }
        if !paused {
            self.toast("error", "Spotify did not pause the music.");
        } else if !restored {
            self.toast("error", "Spotify did not set the volume back.");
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
            s.target_ms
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
        let ends_at_ms = if done { cur_end } else { phases.last().map_or(cur_end, |p| p.end_ms) };
        let landing = if done {
            LandingView { mode: LandingMode::Open, at_ms: None, track_uri: None }
        } else if last {
            LandingView { mode: LandingMode::Final, at_ms: Some(ends_at_ms), track_uri: None }
        } else {
            match s.ending {
                Ending::Open => LandingView { mode: LandingMode::Open, at_ms: None, track_uri: None },
                Ending::Boundary { after, at_ms } => LandingView {
                    mode: LandingMode::Song,
                    at_ms: Some(at_ms),
                    track_uri: match after.checked_sub(1) {
                        Some(i) => uri_at(&self.lineup, i).map(str::to_string),
                        None => self.current_uri(),
                    },
                },
                Ending::Cut { at_ms } => {
                    LandingView { mode: LandingMode::Cut, at_ms: Some(at_ms), track_uri: self.current_uri() }
                }
            }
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
        let mut playback = self.playback.clone();
        let session = match &self.stage {
            Stage::Idle => None,
            Stage::Running(s) => {
                // A list the engine gave Spotify is still this block's music:
                // the same playlist, shuffled, whatever Spotify calls it.
                if let Some(p) = playback.as_mut().filter(|_| s.list_left.is_some() && s.shuffled()) {
                    p.shuffle = true;
                    if s.spec().source.kind != SourceKind::Liked {
                        p.context_uri = Some(s.spec().source.uri.clone());
                    }
                }
                Some(self.session_view(s, false))
            }
            Stage::Done(s) => Some(self.session_view(s, true)),
        };
        let core = SnapshotCore {
            playback,
            upcoming: self.lineup.iter().take(VIEW).cloned().collect(),
            devices: self.devices.clone(),
            here_device: device_here(&self.devices, &self.here).map(|d| d.id.clone()),
            chosen_device: self.chosen.clone().filter(|id| self.devices.iter().any(|d| d.id == *id)),
            moving_to: self.moving.as_ref().map(|m| m.to.id.clone()),
            session,
            notice: self.notice.clone(),
        };
        let now = self.clock.now_ms();
        if self.last_core.as_ref() == Some(&core)
            && ((now - self.last_publish_ms) as f64) < 10_000.0 * self.clock.rate()
        {
            return;
        }
        self.last_publish_ms = now;
        self.last_core = Some(core.clone());
        let _ = self.snap_tx.send(Arc::new(Snapshot { now_ms: now, rate: self.clock.rate(), core }));
    }
}
