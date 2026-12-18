//! End-to-end sessions against the simulated Spotify app, on a paused clock.
//!
//! These tests run whole sessions in virtual time: hours of "music" finish in
//! milliseconds, and every boundary is checked against the tolerance window.

use dialedin_core::clock::Clock;
use dialedin_core::engine::{
    self, BELL_GAP_MS, Command, EngineError, EngineEvent, EngineHandle, LandingMode, NoticeCode, SessionStatus,
    Snapshot,
};
use dialedin_core::landing::Tolerance;
use dialedin_core::model::*;
use dialedin_core::spotify::sim::Sim;
use dialedin_core::spotify::{PlayRequest, Player, SpotifyError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;

fn src(id: &str) -> Source {
    Source {
        uri: format!("spotify:playlist:{id}"),
        kind: SourceKind::Playlist,
        name: id.to_string(),
        image_url: None,
        subtitle: None,
    }
}

/// A pomo of `focus` and `recharge`: `(playlist, minutes)` each.
fn pomo(name: &str, focus: (&str, u32), recharge: (&str, u32), order: PlayOrder) -> Pomo {
    Pomo {
        id: name.into(),
        name: name.into(),
        description: String::new(),
        focus: Side { secs: focus.1 * 60, source: Some(src(focus.0)), order },
        recharge: Side { secs: recharge.1 * 60, source: Some(src(recharge.0)), order },
    }
}

struct Rig {
    sim: Arc<Sim>,
    h: EngineHandle,
    clock: Clock,
}

fn rig(lists: &[(&str, &[i64])]) -> Rig {
    rig_with(lists, Settings::default())
}

fn rig_with(lists: &[(&str, &[i64])], settings: Settings) -> Rig {
    let clock = Clock::virtual_at(T0, 1.0);
    let sim = Arc::new(Sim::with_playlists(clock.clone(), lists));
    let h = engine::spawn(sim.clone(), clock.clone(), settings);
    Rig { sim, h, clock }
}

impl Rig {
    async fn secs(&self, s: u64) {
        tokio::time::sleep(Duration::from_secs(s)).await;
    }

    fn snap(&self) -> Arc<Snapshot> {
        self.h.snapshot()
    }

    /// Advance in one-second steps until `f` holds (or panic after `max_secs`).
    async fn until(&self, max_secs: u64, mut f: impl FnMut(&Snapshot) -> bool) -> Arc<Snapshot> {
        for _ in 0..max_secs {
            let s = self.snap();
            if f(&s) {
                return s;
            }
            self.secs(1).await;
        }
        panic!("condition not reached within {max_secs}s; last snapshot: {:#?}", self.snap().core);
    }

    /// Like `until`, and also tells which songs played on the way.
    async fn heard_until(&self, max_secs: u64, f: impl Fn(&Snapshot) -> bool) -> (Vec<String>, Arc<Snapshot>) {
        let mut heard: Vec<String> = Vec::new();
        let s = self
            .until(max_secs, |s| {
                let done = f(s);
                let now = playing(self);
                if !done && heard.last() != Some(&now) {
                    heard.push(now);
                }
                done
            })
            .await;
        (heard, s)
    }

    fn elapsed(&self) -> i64 {
        self.clock.now_ms() - T0
    }

    /// How many times Spotify was told to play something.
    fn plays(&self) -> usize {
        self.sim.log().iter().filter(|l| l.starts_with("play ")).count()
    }

    fn notice(&self) -> Option<NoticeCode> {
        self.snap().core.notice.as_ref().map(|n| n.code)
    }
}

fn playing(r: &Rig) -> String {
    r.sim.current_uri().unwrap_or_default().replace("spotify:track:", "")
}

fn phase_len(s: &Snapshot, i: usize) -> i64 {
    let p = &s.core.session.as_ref().unwrap().phases[i];
    p.end_ms - p.start_ms
}

fn in_window(len_ms: i64, nominal_ms: i64) -> bool {
    let w = Tolerance::default().window(nominal_ms);
    // One second of slack for the switch lead and tick granularity.
    len_ms >= nominal_ms - w.early_ms - 1_000 && len_ms <= nominal_ms + w.late_ms + 1_000
}

fn at_block(i: usize) -> impl Fn(&Snapshot) -> bool {
    move |s| s.core.session.as_ref().is_some_and(|x| x.current == i)
}

fn done(s: &Snapshot) -> bool {
    s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)
}

/// The volumes Spotify was set to, in order.
fn volumes(log: &[String]) -> Vec<u8> {
    log.iter().filter_map(|l| l.strip_prefix("volume ")).filter_map(|v| v.parse().ok()).collect()
}

/// When the bell rang, and whether music was playing at that moment.
fn bells(r: &Rig) -> Arc<Mutex<Vec<(i64, bool)>>> {
    let rang = Arc::new(Mutex::new(Vec::new()));
    let (mut events, clock, sim, out) = (r.h.subscribe(), r.clock.clone(), r.sim.clone(), rang.clone());
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(EngineEvent::Bell) => out.lock().unwrap().push((clock.now_ms(), sim.is_playing())),
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => break,
            }
        }
    });
    rang
}

fn one_pomo(focus_min: u32, recharge_min: u32, repeat: usize, finish_at_ms: Option<i64>) -> SessionPlan {
    let pomo = pomo("s", ("focus", focus_min), ("recharge", recharge_min), PlayOrder::InOrder);
    SessionPlan { pomos: vec![pomo; repeat], finish_at_ms }
}

fn two_lists() -> Rig {
    let a: Vec<i64> = vec![210; 30];
    rig(&[("focus", &a), ("recharge", &a), ("other", &a)])
}

fn set_source(index: usize, name: &str) -> Command {
    Command::SetSource { index, source: src(name), order: None }
}

// ------------------------------------------------------------------
// Where a block ends
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_pomo_lands_on_song_boundaries_and_rings_the_bell() {
    let focus: Vec<i64> = vec![210; 20];
    let recharge: Vec<i64> = vec![180; 10];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    let mut events = r.h.subscribe();
    let plan =
        SessionPlan { pomos: vec![pomo("s", ("focus", 25), ("recharge", 5), PlayOrder::InOrder)], finish_at_ms: None };
    r.h.send(Command::Start(plan)).await.unwrap();
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));

    // Until the song that ends the block is playing, nothing is settled.
    r.secs(60).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Open);
    // Focus: 7 songs of 3:30 end at 24:30, which is inside the window; an
    // eighth would end at 28:00, which is not.
    r.until(30 * 60, |_| playing(&r) == "t7").await;
    r.secs(5).await;
    let landing = r.snap().core.session.as_ref().unwrap().landing.clone();
    assert_eq!((landing.mode, landing.track_uri.as_deref()), (LandingMode::Song, Some("spotify:track:t7")));
    assert!((landing.at_ms.unwrap() - (T0 + 24 * MIN + 30_000)).abs() <= 1_000);

    let s = r.until(30 * 60, at_block(1)).await;
    let len = phase_len(&s, 0);
    assert!((len - (24 * MIN + 30_000 - 700)).abs() <= 1_000, "focus ran {len} ms");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    assert_eq!(s.core.session.as_ref().unwrap().landing.mode, LandingMode::Final);
    assert!(volumes(&r.sim.log()).is_empty(), "it ended with a song, not with a fade");

    // Recharge is the last block: it ends exactly on time with a fade and the bell.
    let recharge_start = s.core.session.as_ref().unwrap().phases[1].start_ms;
    let s = r.until(10 * 60, done).await;
    assert!((phase_len(&s, 1) - 5 * MIN).abs() <= 50, "recharge ran {} ms", phase_len(&s, 1));
    assert!((r.clock.now_ms() - (recharge_start + 5 * MIN)).abs() <= 1_500);
    assert!(!r.sim.is_playing(), "music pauses at the end");
    assert_eq!(r.sim.volume(), 70, "volume is restored after the fade");

    let mut got = Vec::new();
    while let Ok(e) = events.try_recv() {
        got.push(e);
    }
    assert_eq!(got.iter().filter(|e| matches!(e, EngineEvent::Bell)).count(), 1);
    assert!(got.iter().any(|e| matches!(e, EngineEvent::SessionDone)));
    // The fade is three steps of x 0.8, then the pause, then the old volume.
    let log = r.sim.log();
    assert_eq!(volumes(&log), [56, 45, 36, 70]);
    let pause_at = log.iter().rposition(|l| l == "pause").unwrap();
    let restore_at = log.iter().rposition(|l| l == "volume 70").unwrap();
    assert!(pause_at < restore_at, "volume returns only after the pause");
}

#[tokio::test(start_paused = true)]
async fn the_bell_rings_a_moment_after_the_last_block_ends() {
    let r = two_lists();
    let rang = bells(&r);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    let s = r.until(40 * 60, done).await;
    let ended = s.core.session.as_ref().unwrap().phases[1].end_ms;
    // The music stops, there are 200 ms of nothing, and then the bell.
    assert_eq!(BELL_GAP_MS, 200);
    assert_eq!(*rang.lock().unwrap(), [(ended + 200, false)]);
    assert_eq!(r.sim.volume(), 70);

    // The same when the music is left playing at the end.
    let a: Vec<i64> = vec![210; 30];
    let r = rig_with(&[("focus", &a), ("recharge", &a)], Settings { pause_at_end: false, ..Default::default() });
    let rang = bells(&r);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    let s = r.until(40 * 60, done).await;
    let ended = s.core.session.as_ref().unwrap().phases[1].end_ms;
    assert_eq!(*rang.lock().unwrap(), [(ended + 200, true)]);
    r.secs(1).await;
    assert_eq!(r.sim.volume(), 70);

    // A session that is stopped by hand does not ring.
    let r = two_lists();
    let rang = bells(&r);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(60).await;
    r.h.send(Command::SkipPhase).await.unwrap();
    r.h.send(Command::SkipPhase).await.unwrap();
    r.secs(2).await;
    assert!(done(&r.snap()));
    assert!(rang.lock().unwrap().is_empty());
}

/// 25-minute focus. Songs: 4 x 5:00, then 3:20 (ends at 23:20, too early),
/// then an 8:20 song that runs past the whole window.
const TRICKY: [i64; 11] = [300, 300, 300, 300, 200, 500, 150, 100, 130, 90, 480];

#[tokio::test(start_paused = true)]
async fn a_song_that_runs_past_the_window_is_faded_out_at_the_target() {
    let recharge: Vec<i64> = vec![180; 6];
    for order in [PlayOrder::InOrder, PlayOrder::Shuffle] {
        let r = rig(&[("focus", &TRICKY), ("recharge", &recharge)]);
        // Shuffle that plays in list order keeps this predictable.
        r.sim.lock_shuffle();
        let plan = SessionPlan { pomos: vec![pomo("s", ("focus", 25), ("recharge", 5), order)], finish_at_ms: None };
        r.h.send(Command::Start(plan)).await.unwrap();
        // The song that ends at 23:20 ends a little too early to end the block.
        r.until(24 * 60, |_| playing(&r) == "t5").await;
        r.secs(5).await;
        assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Open);
        // The one after it is known to be too long as soon as it starts.
        r.until(5 * 60, |_| playing(&r) == "t6").await;
        r.secs(2).await;
        let landing = r.snap().core.session.as_ref().unwrap().landing.clone();
        assert_eq!((landing.mode, landing.at_ms), (LandingMode::Cut, Some(T0 + 25 * MIN)));
        r.sim.clear_log();
        let s = r.until(5 * 60, at_block(1)).await;
        assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50, "{order:?}: focus ran {} ms", phase_len(&s, 0));
        let log = r.sim.log();
        let play = log.iter().position(|l| l == "play spotify:playlist:recharge").expect("switched to recharge");
        assert_eq!(volumes(&log[..play]), [56, 45, 36], "fade before the cut");
        assert_eq!(volumes(&log[play..]), [70], "volume restored after the cut");
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_piece_is_faded_out_at_the_target() {
    // 10-minute ambient pieces cannot land inside a 25-minute window.
    let focus: Vec<i64> = vec![600; 6];
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.until(24 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.landing.mode == LandingMode::Cut)).await;
    assert!(r.elapsed() < 21 * MIN, "known when the third piece starts");
    let s = r.until(6 * 60, at_block(1)).await;
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50, "cut exactly at the target");
    assert_eq!(r.sim.volume(), 70);
}

#[tokio::test(start_paused = true)]
async fn skipping_songs_never_breaks_the_window() {
    // Mixed song lengths, shuffled, with the person skipping at 10 min and
    // twice at 20 min (from outside the app, as media keys would).
    let focus: Vec<i64> = (0..40).map(|i| 150 + (i * 37) % 210).collect();
    let recharge: Vec<i64> = (0..20).map(|i| 170 + (i * 53) % 160).collect();
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 45), ("recharge", 15), PlayOrder::Shuffle); 2],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    assert!(r.sim.shuffle(), "shuffle is on before the first song");
    r.secs(10 * 60).await;
    r.sim.next().await.unwrap();
    r.secs(10 * 60).await;
    r.sim.next().await.unwrap();
    r.secs(2).await;
    r.sim.next().await.unwrap();

    let s = r.until(4 * 3600, done).await;
    let sess = s.core.session.as_ref().unwrap();
    assert_eq!(sess.phases.len(), 4);
    for (i, nominal) in [(0, 45 * MIN), (1, 15 * MIN), (2, 45 * MIN)] {
        let len = phase_len(&s, i);
        assert!(in_window(len, nominal), "block {i} ran {:.1} min", len as f64 / 60_000.0);
    }
    // The last block ends on its target.
    assert!((phase_len(&s, 3) - 15 * MIN).abs() <= 50);
    assert_eq!(r.sim.volume(), 70);
}

#[tokio::test(start_paused = true)]
async fn a_skip_near_the_end_of_a_block_is_seen_in_time() {
    let focus: Vec<i64> = vec![210; 20];
    let recharge: Vec<i64> = vec![180; 10];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    // The block is set to end with t7 at 24:30. Ten seconds before that the
    // person skips to t8, which would run until 27:50: past the window.
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 20_000).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Song);
    r.sim.next().await.unwrap();
    let s = r.until(5 * 60, at_block(1)).await;
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50, "focus ran {} ms", phase_len(&s, 0));
    assert_eq!(volumes(&r.sim.log()), [56, 45, 36, 70], "t8 was faded out at the target");
}

#[tokio::test(start_paused = true)]
async fn a_playlist_shorter_than_its_block_starts_over() {
    let focus: [i64; 3] = [200, 220, 240];
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(5).await;
    assert!(r.snap().core.playback.as_ref().unwrap().repeat);
    let (heard, s) = r.heard_until(30 * 60, at_block(1)).await;
    assert_eq!(heard, ["t1", "t2", "t3", "t1", "t2", "t3", "t1"]);
    // 11:00 a round; the seventh song ends at 25:20.
    assert!((phase_len(&s, 0) - (25 * MIN + 20_000 - 700)).abs() <= 1_000);
}

// ------------------------------------------------------------------
// In order
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn in_order_music_goes_on_where_its_last_block_stopped() {
    let focus: Vec<i64> = vec![210; 20];
    let recharge: Vec<i64> = vec![180; 10];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    r.h.send(Command::Start(one_pomo(25, 5, 3, None))).await.unwrap();
    let (heard, _) = r.heard_until(30 * 60, at_block(1)).await;
    assert_eq!(heard, ["t1", "t2", "t3", "t4", "t5", "t6", "t7"]);
    // Recharge: one song ends at 3:00, the next would end at 6:00. It is cut at 5:00.
    let (heard, _) = r.heard_until(10 * 60, at_block(2)).await;
    assert_eq!(heard, ["t21", "t22"]);

    // The second focus block starts with the song after the one that ended the first.
    assert_eq!(playing(&r), "t8");
    assert_eq!(r.sim.position_ms() / 1000, 0, "from its start");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    let (heard, _) = r.heard_until(30 * 60, at_block(3)).await;
    assert_eq!(heard, ["t8", "t9", "t10", "t11", "t12", "t13", "t14"]);

    // The song that was cut starts over.
    assert_eq!(playing(&r), "t22");
    assert_eq!(r.sim.position_ms() / 1000, 0);
    let (heard, _) = r.heard_until(10 * 60, at_block(4)).await;
    assert_eq!(heard, ["t22", "t23"]);
    assert_eq!(playing(&r), "t15");

    let plays: Vec<String> = r.sim.log().into_iter().filter(|l| l.starts_with("play ")).collect();
    assert_eq!(
        plays,
        [
            "play spotify:playlist:focus",
            "play spotify:playlist:recharge",
            "play spotify:track:t7 in spotify:playlist:focus, then next",
            "play spotify:track:t22 in spotify:playlist:recharge",
            "play spotify:track:t14 in spotify:playlist:focus, then next",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn shuffled_music_starts_anywhere_every_time() {
    let focus: Vec<i64> = vec![210; 20];
    let recharge: Vec<i64> = vec![180; 10];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 25), ("recharge", 5), PlayOrder::Shuffle); 3],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.until(3 * 3600, at_block(4)).await;
    let plays: Vec<String> = r.sim.log().into_iter().filter(|l| l.starts_with("play ")).collect();
    assert_eq!(plays.len(), 5);
    assert!(plays.iter().all(|p| !p.contains(" in ")), "the playlist itself, each time: {plays:?}");
    assert!(r.sim.shuffle());
}

// ------------------------------------------------------------------
// A finish time
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_finish_time_is_met_exactly_and_drift_is_absorbed() {
    let focus: Vec<i64> = vec![210; 30];
    let recharge: Vec<i64> = vec![180; 30];
    let r = rig(&[("focus", &focus), ("recharge", &recharge)]);
    let rang = bells(&r);
    let anchor = T0 + 60 * MIN;
    r.h.send(Command::Start(one_pomo(25, 5, 2, Some(anchor)))).await.unwrap();
    let s = r.snap();
    let sess = s.core.session.as_ref().unwrap();
    assert!(sess.anchored);
    assert_eq!(sess.ends_at_ms, anchor);

    let s = r.until(2 * 3600, done).await;
    let sess = s.core.session.as_ref().unwrap();
    assert_eq!(sess.phases.len(), 4);
    assert!(
        (sess.phases[3].end_ms - anchor).abs() <= 50,
        "ended {} ms from the anchor",
        sess.phases[3].end_ms - anchor
    );
    assert!((r.clock.now_ms() - anchor).abs() <= 1_500);
    // Blocks are contiguous and none strays far from its nominal share.
    for w in sess.phases.windows(2) {
        assert!((w[1].start_ms - w[0].end_ms).abs() <= 50);
    }
    assert!(phase_len(&s, 0) > 23 * MIN && phase_len(&s, 0) < 28 * MIN);
    assert!(phase_len(&s, 2) > 23 * MIN && phase_len(&s, 2) < 28 * MIN);
    assert_eq!(rang.lock().unwrap().len(), 1);
    assert!(!r.sim.is_playing());
    assert_eq!(r.sim.volume(), 70);
}

#[tokio::test(start_paused = true)]
async fn skipping_a_block_during_a_finish_time_fade_fades_again() {
    let a: Vec<i64> = vec![210; 30];
    // 30 min of blocks squeezed into 16: the fade starts before the last block.
    let r = rig_with(&[("focus", &a), ("recharge", &a)], Settings { wind_down_secs: 300, ..Default::default() });
    r.h.send(Command::Start(one_pomo(25, 5, 1, Some(T0 + 16 * MIN)))).await.unwrap();
    r.until(16 * 60, |_| r.sim.volume() < 70).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 0, "still in focus");
    r.h.send(Command::SkipPhase).await.unwrap();
    r.secs(1).await;
    assert_eq!(r.sim.volume(), 70);
    // Five minutes are left, and a fade takes at most 40% of the last block.
    r.until(4 * 60, |_| r.sim.volume() < 70).await;
}

// ------------------------------------------------------------------
// Silence
// ------------------------------------------------------------------

fn silent_recharge(repeat: usize) -> SessionPlan {
    let mut pomo = pomo("s", ("focus", 25), ("recharge", 5), PlayOrder::InOrder);
    pomo.recharge.source = Some(Source::silence());
    SessionPlan { pomos: vec![pomo; repeat], finish_at_ms: None }
}

#[tokio::test(start_paused = true)]
async fn a_silent_recharge_block_pauses_the_music_until_the_next_focus_block() {
    let focus: Vec<i64> = vec![210; 20];
    let r = rig(&[("focus", &focus)]);
    let mut events = r.h.subscribe();
    let rang = bells(&r);
    r.h.send(Command::Start(silent_recharge(2))).await.unwrap();
    let s = r.until(30 * 60, at_block(1)).await;
    assert_eq!(r.sim.log().last().map(String::as_str), Some("pause"));
    assert!(!r.sim.is_playing());
    let view = s.core.session.as_ref().unwrap();
    assert_eq!((view.phases[1].source.name.as_str(), view.phases[1].kind), ("Silence", PhaseKind::Recharge));
    assert!(!view.locked);

    // Nothing plays, nothing fades, and the block ends on its time.
    r.sim.clear_log();
    for _ in 0..4 {
        r.secs(60).await;
        assert!(!r.sim.is_playing());
        assert_eq!(r.notice(), None);
    }
    let s = r.until(2 * 60, at_block(2)).await;
    assert!((phase_len(&s, 1) - 5 * MIN).abs() <= 50, "silence ran {} ms", phase_len(&s, 1));
    assert_eq!(r.sim.log(), ["play spotify:track:t7 in spotify:playlist:focus, then next"]);
    assert!(r.sim.is_playing(), "the focus music is back");
    assert_eq!(playing(&r), "t8");

    // A session that ends in silence ends on time, with the bell.
    let s = r.until(60 * 60, done).await;
    assert!((phase_len(&s, 3) - 5 * MIN).abs() <= 50);
    assert!(volumes(&r.sim.log()).is_empty(), "there was nothing to fade");
    assert_eq!(r.sim.volume(), 70);
    let ended = s.core.session.as_ref().unwrap().phases[3].end_ms;
    assert_eq!(*rang.lock().unwrap(), [(ended + 200, false)]);
    let mut blocks = Vec::new();
    while let Ok(e) = events.try_recv() {
        if let EngineEvent::PhaseChanged { source_name, .. } = e {
            blocks.push(source_name);
        }
    }
    assert_eq!(blocks, ["focus", "Silence", "focus", "Silence"]);
}

#[tokio::test(start_paused = true)]
async fn silence_after_a_song_that_had_to_be_cut_comes_with_a_fade() {
    let focus: Vec<i64> = vec![600; 6];
    let r = rig(&[("focus", &focus)]);
    r.h.send(Command::Start(silent_recharge(2))).await.unwrap();
    let s = r.until(30 * 60, at_block(1)).await;
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50);
    let log = r.sim.log();
    let pause = log.iter().position(|l| l == "pause").unwrap();
    assert_eq!(volumes(&log[..pause]), [56, 45, 36]);
    assert_eq!(volumes(&log[pause..]), [70], "the volume is back for the next block");
}

#[tokio::test(start_paused = true)]
async fn silence_is_for_recharge_blocks_only() {
    let r = two_lists();
    let mut plan = one_pomo(25, 5, 2, None);
    plan.pomos[0].focus.source = Some(Source::silence());
    let err = r.h.send(Command::Start(plan)).await.unwrap_err();
    assert_eq!(err, EngineError::Invalid("Pick focus music for \"s\".".into()));

    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.until(30 * 60, at_block(1)).await;
    r.secs(20).await;
    assert!(r.sim.is_playing());
    let silence = |index| Command::SetSource { index, source: Source::silence(), order: None };
    // A Focus Block that has not started cannot be made silent.
    assert_eq!(r.h.send(silence(2)).await, Err(EngineError::Invalid("A Focus Block needs music.".into())));
    // The Recharge Block that is running goes quiet on the spot, and a later one will.
    r.h.send(silence(1)).await.unwrap();
    assert!(!r.sim.is_playing());
    r.h.send(silence(3)).await.unwrap();
    let names: Vec<String> =
        r.snap().core.session.as_ref().unwrap().phases.iter().map(|p| p.source.name.clone()).collect();
    assert_eq!(names, ["focus", "Silence", "focus", "Silence"]);
    // Music can be chosen for it again.
    r.h.send(set_source(1, "other")).await.unwrap();
    assert!(r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
}

#[tokio::test(start_paused = true)]
async fn music_started_by_hand_during_silence_is_ended_like_any_other() {
    let focus: Vec<i64> = vec![210; 20];
    let r = rig(&[("focus", &focus)]);
    r.h.send(Command::Start(silent_recharge(2))).await.unwrap();
    r.until(30 * 60, at_block(1)).await;
    r.secs(30).await;
    // Play is pressed in Spotify: what was paused goes on.
    r.sim.resume().await.unwrap();
    r.secs(10).await;
    assert!(r.sim.is_playing(), "dialedin leaves it playing");
    let s = r.until(10 * 60, at_block(2)).await;
    assert!(in_window(phase_len(&s, 1), 5 * MIN), "the block ran {} ms", phase_len(&s, 1));
}

// ------------------------------------------------------------------
// Changing the music
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn nothing_that_plays_can_change_during_a_focus_block() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.secs(60).await;
    assert!(r.snap().core.session.as_ref().unwrap().locked);

    // Not the running block, not a later one, and no music from elsewhere.
    let play = Command::PlaySource { source: src("other"), order: None };
    for cmd in [play, set_source(0, "other"), set_source(1, "other"), set_source(2, "other")] {
        let what = format!("{cmd:?}");
        let res = r.h.send(cmd).await;
        assert!(matches!(res, Err(EngineError::Locked(_))), "{what} gave {res:?}");
    }
    let names: Vec<String> =
        r.snap().core.session.as_ref().unwrap().phases.iter().map(|p| p.source.name.clone()).collect();
    assert_eq!(names, ["focus", "recharge", "focus", "recharge"]);

    // The player buttons still work.
    let before = r.sim.current_uri();
    r.h.send(Command::Next).await.unwrap();
    assert_ne!(r.sim.current_uri(), before);
    r.h.send(Command::Previous).await.unwrap();
    r.h.send(Command::Seek(90_000)).await.unwrap();
    assert_eq!(r.sim.position_ms(), 90_000);
    r.h.send(Command::Pause).await.unwrap();
    assert!(!r.sim.is_playing());
    r.h.send(Command::Resume).await.unwrap();
    assert!(r.sim.is_playing());
    r.h.send(Command::Volume(40)).await.unwrap();
    assert_eq!(r.sim.volume(), 40);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    r.secs(5).await;
    let pb = r.snap().core.playback.clone().unwrap();
    assert_eq!((pb.volume_percent, pb.is_playing), (40, true));
}

#[tokio::test(start_paused = true)]
async fn any_block_can_change_during_a_recharge_block() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.until(40 * 60, at_block(1)).await;
    let target = r.snap().core.session.as_ref().unwrap().target_ms;

    // The running one changes on the spot, and the clock keeps running.
    r.h.send(set_source(1, "other")).await.unwrap();
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
    assert_eq!(r.snap().core.session.as_ref().unwrap().target_ms, target);
    r.h.send(set_source(2, "other")).await.unwrap();
    r.h.send(set_source(3, "focus")).await.unwrap();
    for gone in [0, 9] {
        assert!(matches!(r.h.send(set_source(gone, "other")).await, Err(EngineError::Invalid(_))));
    }
    let names: Vec<String> =
        r.snap().core.session.as_ref().unwrap().phases.iter().map(|p| p.source.name.clone()).collect();
    assert_eq!(names, ["focus", "other", "other", "focus"]);

    // Playing something from the Music page is the same as choosing it for this block.
    r.h.send(Command::PlaySource { source: src("recharge"), order: Some(PlayOrder::Shuffle) }).await.unwrap();
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    let view = r.snap().core.session.clone().unwrap();
    assert_eq!((view.phases[1].source.name.as_str(), view.phases[1].order), ("recharge", PlayOrder::Shuffle));
    assert!(r.sim.shuffle());

    r.until(40 * 60, at_block(2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
    assert!(matches!(r.h.send(set_source(3, "recharge")).await, Err(EngineError::Locked(_))));
}

#[tokio::test(start_paused = true)]
async fn music_chosen_for_the_running_block_plays_right_then_even_when_paused() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 2, None))).await.unwrap();
    r.until(40 * 60, at_block(1)).await;
    r.secs(30).await;
    r.h.send(Command::Pause).await.unwrap();
    assert!(!r.sim.is_playing());
    r.h.send(set_source(1, "other")).await.unwrap();
    assert!(r.sim.is_playing(), "choosing music for the block that is running plays it");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));

    // Music for a later block is only noted: a pause stays a pause.
    r.h.send(Command::Pause).await.unwrap();
    r.h.send(set_source(3, "focus")).await.unwrap();
    r.secs(30).await;
    assert!(!r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
}

#[tokio::test(start_paused = true)]
async fn music_plays_outside_a_session_too() {
    let r = two_lists();
    r.h.send(Command::PlaySource { source: src("other"), order: Some(PlayOrder::Shuffle) }).await.unwrap();
    assert!(r.sim.is_playing() && r.sim.shuffle());
    r.secs(2).await;
    let pb = r.snap().core.playback.clone().unwrap();
    assert!(pb.is_playing && pb.shuffle && pb.item.is_some());
    // Without an order, shuffle stays as the person has it.
    r.h.send(Command::PlaySource { source: src("focus"), order: None }).await.unwrap();
    assert!(r.sim.shuffle());
    r.h.send(Command::Shuffle(false)).await.unwrap();
    r.h.send(Command::Repeat(true)).await.unwrap();
    r.secs(2).await;
    let pb = r.snap().core.playback.clone().unwrap();
    assert!(!pb.shuffle && pb.repeat);
    // "Silence" is a pause.
    r.h.send(Command::PlaySource { source: Source::silence(), order: None }).await.unwrap();
    assert!(!r.sim.is_playing());
    assert!(r.snap().core.session.is_none());
}

// ------------------------------------------------------------------
// The timer
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn five_more_minutes_during_the_final_fade_brings_the_volume_back() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    r.until(40 * 60, at_block(1)).await;
    r.until(10 * 60, |_| r.sim.volume() < 60).await;
    r.h.send(Command::Extend(5 * MIN)).await.unwrap();
    r.secs(3).await;
    assert_eq!(r.sim.volume(), 70);
    // It fades again at the new end.
    r.until(10 * 60, |_| r.sim.volume() < 60).await;
    r.until(10 * 60, done).await;
    assert_eq!(r.sim.volume(), 70);
}

#[tokio::test(start_paused = true)]
async fn the_timer_keeps_running_while_the_music_is_paused() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    r.secs(600).await;
    r.h.send(Command::Pause).await.unwrap();
    // The block ends on time and the next one starts its music.
    r.until(16 * 60, at_block(1)).await;
    assert!((phase_len(&r.snap(), 0) - 25 * MIN).abs() <= 1_000);
    r.secs(2).await;
    assert!(r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    let s = r.snap();
    let ends = s.core.session.as_ref().unwrap().ends_at_ms;
    assert_eq!(s.secs_left(Duration::from_secs(60)), Some((ends - s.now_ms + 999) / 1000 - 60));
    // Pausing during the final fade brings the volume back, and the session
    // still ends on its time.
    r.until(10 * 60, |_| r.sim.volume() < 60).await;
    r.h.send(Command::Pause).await.unwrap();
    r.secs(2).await;
    assert_eq!(r.sim.volume(), 70);
    r.until(10 * 60, done).await;
    assert!((r.clock.now_ms() - ends).abs() <= 1_500);
    assert_eq!(r.sim.volume(), 70);
}

#[tokio::test(start_paused = true)]
async fn skip_block_and_stop() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.secs(30).await;
    // Skip the focus block by hand, then the recharge block.
    r.h.send(Command::SkipPhase).await.unwrap();
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 1);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    r.h.send(Command::SkipPhase).await.unwrap();
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 2);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    // Stop leaves the music alone and clears the session.
    r.h.send(Command::Stop).await.unwrap();
    assert!(r.snap().core.session.is_none());
    assert!(r.sim.is_playing());
    assert!(matches!(r.h.send(Command::SkipPhase).await, Err(EngineError::Invalid(_))));
}

// ------------------------------------------------------------------
// Pomos of a running session
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn pomos_can_be_added_to_a_running_session() {
    let r = two_lists();
    let one = |name: &str, focus: &str| pomo(name, (focus, 25), ("recharge", 5), PlayOrder::InOrder);
    r.h.send(Command::Start(SessionPlan { pomos: vec![one("a", "focus")], finish_at_ms: None })).await.unwrap();
    // During the last block of the original session, add another pomo.
    r.until(40 * 60, at_block(1)).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Final);
    r.h.send(Command::Append(vec![one("b", "other")])).await.unwrap();
    r.secs(2).await;
    let sess = r.snap().core.session.clone().unwrap();
    assert_eq!(sess.phases.len(), 4);
    assert_ne!(sess.landing.mode, LandingMode::Final, "the recharge block is no longer the end");
    assert_eq!(sess.phases[2].entry, 1);

    r.until(30 * 60, at_block(2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
    assert!(r.sim.is_playing(), "no bell or pause in the middle");
    let s = r.until(2 * 3600, done).await;
    assert!(in_window(phase_len(&s, 1), 5 * MIN));
    assert!(in_window(phase_len(&s, 2), 25 * MIN));
    // Once the session is over, it is too late to add more.
    let err = r.h.send(Command::Append(vec![one("c", "focus")])).await.unwrap_err();
    assert!(matches!(err, EngineError::Invalid(_)));
}

/// The pomos of the running session, in order, with their stable numbers.
fn pomos_of(s: &Snapshot) -> Vec<(String, usize)> {
    let phases = &s.core.session.as_ref().unwrap().phases;
    for pair in phases.chunks(2) {
        assert_eq!((pair[0].kind, pair[1].kind), (PhaseKind::Focus, PhaseKind::Recharge));
        assert_eq!(pair[0].entry, pair[1].entry, "a pomo stays in one piece");
    }
    assert!(phases.iter().enumerate().all(|(i, p)| p.index == i));
    phases.chunks(2).map(|p| (p[0].pomo_name.clone(), p[0].entry)).collect()
}

#[tokio::test(start_paused = true)]
async fn pomos_that_have_not_started_can_be_moved_and_removed() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("recharge", &a), ("a", &a), ("b", &a), ("c", &a), ("d", &a)]);
    let one = |name: &str| pomo(name, (name, 25), ("recharge", 5), PlayOrder::InOrder);
    let plan = SessionPlan { pomos: ["a", "b", "c", "d"].map(one).to_vec(), finish_at_ms: None };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(60).await;
    let names = || pomos_of(&r.snap()).into_iter().map(|p| p.0).collect::<String>();
    let entry = |name: &str| pomos_of(&r.snap()).into_iter().find(|p| p.0 == name).unwrap().1;
    let (a, b, c, d) = (entry("a"), entry("b"), entry("c"), entry("d"));
    let ends = r.snap().core.session.as_ref().unwrap().ends_at_ms;

    for (pomo, to, expect) in [(d, 0, "adbc"), (d, 9, "abcd"), (b, 1, "acbd"), (b, 1, "acbd")] {
        r.h.send(Command::MovePomo { entry: pomo, to }).await.unwrap();
        r.secs(1).await;
        assert_eq!(names(), expect);
    }
    assert_eq!(r.snap().core.session.as_ref().unwrap().ends_at_ms, ends, "moving does not change the end");
    r.h.send(Command::RemovePomo(c)).await.unwrap();
    r.secs(1).await;
    assert_eq!(names(), "abd");
    assert_eq!(r.snap().core.session.as_ref().unwrap().ends_at_ms, ends - 30 * MIN);

    // The running pomo stays where it is, and so does one that is gone.
    for pomo in [a, c, 99] {
        assert!(matches!(r.h.send(Command::RemovePomo(pomo)).await, Err(EngineError::Invalid(_))));
        assert!(matches!(r.h.send(Command::MovePomo { entry: pomo, to: 0 }).await, Err(EngineError::Invalid(_))));
    }
    assert_eq!(names(), "abd");

    // They play in the new order, and a pomo added later gets a number of its own.
    r.until(40 * 60, at_block(2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:b"));
    r.h.send(Command::Append(vec![one("c")])).await.unwrap();
    r.secs(1).await;
    assert_eq!(names(), "abdc");
    let mut numbers: Vec<usize> = pomos_of(&r.snap()).iter().map(|p| p.1).collect();
    numbers.sort();
    numbers.dedup();
    assert_eq!(numbers.len(), 4);
    for gone in [a, b] {
        assert!(matches!(r.h.send(Command::RemovePomo(gone)).await, Err(EngineError::Invalid(_))));
    }

    // With nothing left after it, the running pomo is the end of the session.
    r.until(40 * 60, at_block(3)).await;
    r.h.send(Command::RemovePomo(d)).await.unwrap();
    r.h.send(Command::RemovePomo(entry("c"))).await.unwrap();
    r.secs(1).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Final);
    let s = r.until(10 * 60, done).await;
    assert!((phase_len(&s, 3) - 5 * MIN).abs() <= 50);
    assert!(!r.sim.is_playing());
    assert!(matches!(r.h.send(Command::MovePomo { entry: b, to: 0 }).await, Err(EngineError::Invalid(_))));
}

#[tokio::test(start_paused = true)]
async fn removing_a_pomo_from_a_session_with_a_set_end_leaves_the_others_as_long_as_they_were() {
    let r = two_lists();
    // Two hours of pomos, squeezed into an hour and a half.
    r.h.send(Command::Start(one_pomo(25, 5, 4, Some(T0 + 90 * MIN)))).await.unwrap();
    r.secs(60).await;
    let lengths = |s: &Snapshot| -> Vec<i64> {
        s.core.session.as_ref().unwrap().phases.iter().map(|p| (p.end_ms - p.start_ms + MIN / 2) / MIN).collect()
    };
    let before = r.snap();
    let last = before.core.session.as_ref().unwrap().phases[7].entry;
    r.h.send(Command::RemovePomo(last)).await.unwrap();
    r.secs(1).await;
    let after = r.snap();
    assert_eq!(lengths(&after)[1..], lengths(&before)[1..6]);
    let ends = |s: &Snapshot| s.core.session.as_ref().unwrap().ends_at_ms;
    let length = before.core.session.as_ref().unwrap().phases[6..].iter().map(|p| p.end_ms - p.start_ms).sum::<i64>();
    assert_eq!(ends(&after), ends(&before) - length);

    // The session then ends on the new time.
    let s = r.until(100 * 60, done).await;
    assert!((ends(&s) - ends(&after)).abs() <= 50);
}

// ------------------------------------------------------------------
// Liked Songs and artists
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn liked_songs_and_artists_work_as_music_too() {
    // The built-in demo catalog has Liked Songs and artists.
    let clock = Clock::virtual_at(T0, 1.0);
    let sim = Arc::new(Sim::new(clock.clone(), 7));
    let h = engine::spawn(sim.clone(), clock.clone(), Settings::default());
    let r = Rig { sim, h, clock };
    let artist = r.sim.describe("spotify:artist:simar0").unwrap();
    let both = Pomo {
        id: "x".into(),
        name: "x".into(),
        description: String::new(),
        focus: Side { secs: 25 * 60, source: Some(Source::liked()), order: PlayOrder::Shuffle },
        recharge: Side { secs: 5 * 60, source: Some(artist), order: PlayOrder::InOrder },
    };
    r.h.send(Command::Start(SessionPlan { pomos: vec![both; 2], finish_at_ms: None })).await.unwrap();
    assert_eq!(r.sim.log(), ["play spotify:collection:tracks"]);
    assert!(r.sim.is_playing());
    let s = r.until(40 * 60, at_block(1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN), "focus ran {} ms", phase_len(&s, 0));
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:artist:simar0"));
    r.until(3 * 3600, done).await;
    // An artist is not a list to go on in: it is played from the top each time.
    let plays: Vec<String> = r.sim.log().into_iter().filter(|l| l.starts_with("play ")).collect();
    assert_eq!(
        plays,
        [
            "play spotify:collection:tracks",
            "play spotify:artist:simar0",
            "play spotify:collection:tracks",
            "play spotify:artist:simar0",
        ]
    );
}

// ------------------------------------------------------------------
// When Spotify does not do as it is told
// ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn outages_at_a_boundary_are_retried() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", &a), ("recharge", &a)]);
    r.h.send(Command::Start(one_pomo(25, 15, 2, None))).await.unwrap();
    // Spotify stops answering right before the first switch (24:30).
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 27_000).await;
    r.sim.fail_next(6);
    let s = r.until(120, |_| r.sim.context_uri().as_deref() == Some("spotify:playlist:recharge")).await;
    assert_eq!(s.core.session.as_ref().unwrap().current, 1);
    assert!(s.core.session.as_ref().unwrap().phases[1].start_ms - T0 < 26 * MIN);
    r.secs(10).await;
    assert_eq!(r.notice(), None, "the notice goes away once Spotify answers");
    // And the session still completes.
    r.until(4 * 3600, done).await;
}

#[tokio::test(start_paused = true)]
async fn one_lost_answer_is_not_worth_a_notice() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(60).await;
    r.sim.fail_next(1);
    for _ in 0..8 {
        r.secs(1).await;
        assert_eq!(r.notice(), None);
        assert!(r.snap().core.playback.is_some());
    }
    // A Spotify that stays quiet is.
    r.sim.fail_next(4);
    r.until(15, |_| r.notice() == Some(NoticeCode::NoAnswer)).await;
    r.until(30, |_| r.notice().is_none()).await;
}

#[tokio::test(start_paused = true)]
async fn starting_while_spotify_is_closed_or_off_limits_is_a_clear_error() {
    let r = two_lists();
    r.sim.quit();
    r.secs(6).await;
    assert!(r.snap().core.playback.is_none());
    assert_eq!(r.notice(), None, "a closed Spotify is nothing to report while nothing should play");
    let err = r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap_err();
    assert_eq!(err, EngineError::Spotify(SpotifyError::NotRunning));
    assert!(r.snap().core.session.is_none());

    r.sim.open_in(0);
    r.sim.allow(false);
    let err = r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap_err();
    assert_eq!(err, EngineError::Spotify(SpotifyError::NotAllowed));
    r.secs(5).await;
    assert_eq!(r.notice(), Some(NoticeCode::NotAllowed));
    r.sim.allow(true);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(5).await;
    assert_eq!(r.notice(), None);
    assert!(r.sim.is_playing());
}

#[tokio::test(start_paused = true)]
async fn music_that_spotify_did_not_start_is_asked_for_a_second_time() {
    let r = two_lists();
    // A Spotify that has only just started takes the request and does nothing.
    r.sim.ignore_plays(1);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(2).await;
    assert!(!r.sim.is_playing());
    r.until(10, |_| r.sim.is_playing()).await;
    assert_eq!(r.plays(), 2);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    r.secs(30).await;
    assert_eq!((r.plays(), r.notice()), (2, None));

    // A link that leads nowhere is asked for twice, and then the person is told.
    let r = two_lists();
    r.sim.ignore_plays(9);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.until(20, |_| r.notice() == Some(NoticeCode::NotStarted)).await;
    let notice = r.snap().core.notice.clone().unwrap();
    assert_eq!(notice.message, "Spotify did not start \"focus\". Check that it still opens in Spotify.");
    r.secs(60).await;
    assert_eq!(r.plays(), 2, "and Spotify is left alone");
    // The timer runs all the same, and the notice goes when music plays.
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 0);
    r.sim.ignore_plays(0);
    r.sim.play(PlayRequest::of("spotify:playlist:other")).await.unwrap();
    r.until(10, |_| r.notice().is_none()).await;
}

#[tokio::test(start_paused = true)]
async fn a_request_spotify_ignores_while_other_music_plays_is_noticed() {
    let r = two_lists();
    r.sim.play(PlayRequest::of("spotify:playlist:other")).await.unwrap();
    r.secs(40).await;
    let song = playing(&r);
    r.sim.ignore_plays(1);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(2).await;
    assert_eq!((playing(&r), r.sim.context_uri().as_deref()), (song, Some("spotify:playlist:other")));
    // The song that was playing went on as if nothing was asked. Asked again.
    r.until(10, |_| r.sim.context_uri().as_deref() == Some("spotify:playlist:focus")).await;
    assert_eq!((r.plays(), r.notice()), (3, None));
}

#[tokio::test(start_paused = true)]
async fn shuffle_that_did_not_take_is_set_once_more() {
    let r = two_lists();
    r.sim.lock_shuffle();
    let plan =
        SessionPlan { pomos: vec![pomo("s", ("focus", 25), ("recharge", 5), PlayOrder::Shuffle)], finish_at_ms: None };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(60).await;
    assert_eq!(r.sim.log(), ["play spotify:playlist:focus", "shuffle true"]);
}

#[tokio::test(start_paused = true)]
async fn a_spotify_that_is_quit_in_a_block_gets_the_music_again_when_it_is_back() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.secs(600).await;
    let target = r.snap().core.session.as_ref().unwrap().target_ms;
    r.sim.quit();
    r.until(10, |_| r.notice() == Some(NoticeCode::NotRunning)).await;
    assert!(r.snap().core.playback.is_none());
    r.secs(30).await;
    r.sim.clear_log();
    r.sim.open_in(0);
    r.until(10, |_| r.sim.is_playing()).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    r.secs(5).await;
    assert_eq!((r.plays(), r.notice()), (1, None));
    let view = r.snap().core.session.clone().unwrap();
    assert_eq!((view.current, view.target_ms), (0, target), "the timer never stopped");

    // A Spotify that stays closed does not stop the timer either.
    r.sim.quit();
    let s = r.until(20 * 60, at_block(1)).await;
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 1_000, "focus ran {} ms", phase_len(&s, 0));
    let s = r.until(10 * 60, done).await;
    assert!((phase_len(&s, 1) - 5 * MIN).abs() <= 1_000);
}

#[tokio::test(start_paused = true)]
async fn music_that_could_not_start_starts_when_spotify_plays_again() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    // Spotify is closed when the recharge block begins, and the person presses
    // pause while dialedin is still trying.
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 20_000).await;
    r.sim.quit();
    r.until(60, at_block(1)).await;
    r.secs(3).await;
    let _ = r.h.send(Command::Pause).await;
    r.sim.open_in(0);
    r.sim.clear_log();
    r.secs(30).await;
    assert_eq!(r.plays(), 0, "no more tries after the pause: {:?}", r.sim.log());
    // Spotify plays what it had. The block's own music takes over.
    r.sim.resume().await.unwrap();
    r.until(30, |_| r.sim.context_uri().as_deref() == Some("spotify:playlist:recharge")).await;
    assert!(r.sim.is_playing());
}
