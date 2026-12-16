//! End-to-end sessions against the simulated Spotify, on a paused clock.
//!
//! These tests run whole schedules in virtual time: hours of "music" finish in
//! milliseconds, and every boundary is checked against the tolerance window.

use dialedin_core::clock::Clock;
use dialedin_core::engine::{
    self, Command, EngineError, EngineEvent, EngineHandle, LandingMode, SessionStatus, Snapshot,
};
use dialedin_core::landing::Tolerance;
use dialedin_core::model::*;
use dialedin_core::spotify::sim::Sim;
use dialedin_core::spotify::{RepeatMode, SpotifyApi};
use std::sync::Arc;
use std::time::Duration;

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;

fn src(id: &str, total: usize) -> Source {
    Source {
        uri: format!("spotify:playlist:{id}"),
        kind: SourceKind::Playlist,
        name: id.to_string(),
        image_url: None,
        subtitle: None,
        total: Some(total as u32),
    }
}

fn pomo(name: &str, focus: (&str, usize, u32), rest: (&str, usize, u32), order: PlayOrder) -> Pomo {
    Pomo {
        id: name.into(),
        name: name.into(),
        description: String::new(),
        focus: Side { secs: focus.2 * 60, source: Some(src(focus.0, focus.1)), order },
        rest: Side { secs: rest.2 * 60, source: Some(src(rest.0, rest.1)), order },
    }
}

struct Rig {
    sim: Arc<Sim>,
    h: EngineHandle,
    clock: Clock,
}

fn rig(lists: &[(&str, bool, &[i64])]) -> Rig {
    let clock = Clock::virtual_at(T0, 1.0);
    let sim = Arc::new(Sim::with_playlists(clock.clone(), lists));
    let h = engine::spawn(sim.clone(), clock.clone(), Settings::default());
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
    async fn until(&self, max_secs: u64, f: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
        for _ in 0..max_secs {
            let s = self.snap();
            if f(&s) {
                return s;
            }
            self.secs(1).await;
        }
        panic!("condition not reached within {max_secs}s; last snapshot: {:#?}", self.snap().core.session);
    }

    fn elapsed(&self) -> i64 {
        self.clock.now_ms() - T0
    }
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

#[tokio::test(start_paused = true)]
async fn a_pomo_lands_on_song_boundaries_and_rings_the_bell() {
    let focus: Vec<i64> = vec![210; 20];
    let rest: Vec<i64> = vec![180; 10];
    let r = rig(&[("focus", true, &focus), ("rest", true, &rest)]);
    let mut events = r.h.subscribe();
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 20, 25), ("rest", 10, 5), PlayOrder::InOrder),
            repeat: 1,
        }],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));

    // Focus: 7 songs of 3:30 end at 24:30, which is inside the window; an
    // eighth would end at 28:00, which is not.
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    let len = phase_len(&s, 0);
    assert!((len - (24 * MIN + 30_000 - 700)).abs() <= 1_000, "focus ran {len} ms");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:rest"));
    assert_eq!(s.core.session.as_ref().unwrap().landing.mode, LandingMode::Final);

    // Rest is the last block: it ends exactly on time with a fade and the bell.
    let rest_start = s.core.session.as_ref().unwrap().phases[1].start_ms;
    let s = r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert!((phase_len(&s, 1) - 5 * MIN).abs() <= 50, "rest ran {} ms", phase_len(&s, 1));
    assert!((r.clock.now_ms() - (rest_start + 5 * MIN)).abs() <= 1_500);
    assert!(!r.sim.is_playing(), "music pauses at the end");
    assert_eq!(r.sim.volume(), Some(70), "volume is restored after the fade");

    let mut got = Vec::new();
    while let Ok(e) = events.try_recv() {
        got.push(e);
    }
    assert_eq!(got.iter().filter(|e| matches!(e, EngineEvent::Bell)).count(), 1);
    assert!(got.iter().any(|e| matches!(e, EngineEvent::SessionDone)));
    // The fade is three steps of x 0.8, then the pause, then the old volume.
    let log = r.sim.log();
    let vols: Vec<u8> = log.iter().filter_map(|l| l.strip_prefix("volume ")).filter_map(|v| v.parse().ok()).collect();
    assert_eq!(vols, vec![56, 45, 36, 70]);
    let pause_at = log.iter().rposition(|l| l == "pause").unwrap();
    let restore_at = log.iter().rposition(|l| l == "volume 70").unwrap();
    assert!(pause_at < restore_at, "volume returns only after the pause");
}

/// 25-minute focus. Songs: 4 x 5:00, then 3:20 (ends at 23:20, too early),
/// then an 8:20 song that would overshoot. Later songs include a 1:40 one,
/// which lands the block exactly on 25:00.
const TRICKY: [i64; 11] = [300, 300, 300, 300, 200, 500, 150, 100, 130, 90, 480];

fn tricky_plan(order: PlayOrder) -> SchedulePlan {
    let mut sp = pomo("s", ("focus", 11, 25), ("rest", 6, 5), order);
    // No track count: the engine then starts at the top of the list, which
    // keeps this scenario predictable.
    sp.focus.source.as_mut().unwrap().total = None;
    SchedulePlan { entries: vec![ScheduleEntry { pomo: sp, repeat: 1 }], finish_at_ms: None }
}

#[tokio::test(start_paused = true)]
async fn a_landing_track_is_queued_when_the_next_song_would_overshoot() {
    let rest: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("rest", true, &rest)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();

    // While the 3:20 song plays, the UI can already show the planned landing.
    r.until(21 * 60, |_| r.elapsed() >= 20 * MIN + 30_000).await;
    let s = r.snap();
    let landing = &s.core.session.as_ref().unwrap().landing;
    assert_eq!(landing.mode, LandingMode::Landing);
    assert_eq!(landing.track_uri.as_deref(), Some("spotify:track:t8"));
    assert!((landing.at_ms.unwrap() - (T0 + 25 * MIN)).abs() <= 1_000);
    assert!(!r.sim.log().iter().any(|l| l.starts_with("queue ")), "queued only near the end of the song");

    let s = r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(
        r.sim.log().iter().filter(|l| l.starts_with("queue ")).collect::<Vec<_>>(),
        vec!["queue spotify:track:t8"]
    );
    let len = phase_len(&s, 0);
    assert!((len - (25 * MIN - 700)).abs() <= 1_000, "focus ran {len} ms");
}

#[tokio::test(start_paused = true)]
async fn skipping_the_landing_track_picks_another_one() {
    let rest: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("rest", true, &rest)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    // The landing track (t8, 1:40) starts at 23:20. Skip it 20 s in.
    r.until(25 * 60, |_| r.elapsed() >= 23 * MIN + 40_000).await;
    assert_eq!(r.sim.current_uri().as_deref(), Some("spotify:track:t8"));
    r.sim.next().await.unwrap();
    let s = r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN), "focus ran {} ms", phase_len(&s, 0));
}

#[tokio::test(start_paused = true)]
async fn in_order_playback_is_never_reordered() {
    let rest: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("rest", true, &rest)]);
    r.h.send(Command::Start(tricky_plan(PlayOrder::InOrder))).await.unwrap();
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(!r.sim.log().iter().any(|l| l.starts_with("queue ")), "no landing track in order mode");
    // The 8:20 song is faded out at the 25:00 target instead.
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50);
}

#[tokio::test(start_paused = true)]
async fn skipping_songs_never_breaks_the_window() {
    // Mixed song lengths, shuffled, with the person skipping at 10 min and
    // twice at 20 min (from outside the app, as media keys would).
    let focus: Vec<i64> = (0..40).map(|i| 150 + (i * 37) % 210).collect();
    let rest: Vec<i64> = (0..20).map(|i| 170 + (i * 53) % 160).collect();
    let r = rig(&[("focus", false, &focus), ("rest", false, &rest)]);
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 40, 45), ("rest", 20, 15), PlayOrder::Shuffle),
            repeat: 2,
        }],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(10 * 60).await;
    r.sim.next().await.unwrap();
    r.secs(10 * 60).await;
    r.sim.next().await.unwrap();
    r.secs(2).await;
    r.sim.next().await.unwrap();

    let s = r.until(4 * 3600, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    let sess = s.core.session.as_ref().unwrap();
    assert_eq!(sess.phases.len(), 4);
    for (i, nominal) in [(0, 45 * MIN), (1, 15 * MIN), (2, 45 * MIN)] {
        let len = phase_len(&s, i);
        assert!(in_window(len, nominal), "block {i} ran {:.1} min", len as f64 / 60_000.0);
    }
    // The last block ends on its target.
    assert!((phase_len(&s, 3) - 15 * MIN).abs() <= 50);
    assert_eq!(r.sim.volume(), Some(70));
}

#[tokio::test(start_paused = true)]
async fn a_long_piece_is_faded_out_at_the_target() {
    // 10-minute ambient pieces cannot land inside a 25-minute window.
    let focus: Vec<i64> = vec![600; 6];
    let rest: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &focus), ("rest", true, &rest)]);
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 6, 25), ("rest", 6, 5), PlayOrder::InOrder),
            repeat: 1,
        }],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.until(24 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.landing.mode == LandingMode::Cut)).await;
    r.sim.clear_log();
    let s = r.until(6 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50, "cut exactly at the target");
    let log = r.sim.log();
    let play = log.iter().position(|l| l == "play spotify:playlist:rest").expect("switched to rest");
    let before: Vec<u8> =
        log[..play].iter().filter_map(|l| l.strip_prefix("volume ")).filter_map(|v| v.parse().ok()).collect();
    assert_eq!(before, vec![56, 45, 36], "fade before the cut");
    assert!(log[play..].iter().any(|l| l == "volume 70"), "volume restored after the cut");
    assert_eq!(r.sim.volume(), Some(70));
}

#[tokio::test(start_paused = true)]
async fn a_finish_time_is_met_exactly_and_drift_is_absorbed() {
    let focus: Vec<i64> = vec![210; 30];
    let rest: Vec<i64> = vec![180; 30];
    let r = rig(&[("focus", true, &focus), ("rest", true, &rest)]);
    let mut events = r.h.subscribe();
    let anchor = T0 + 60 * MIN;
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 30, 25), ("rest", 30, 5), PlayOrder::InOrder),
            repeat: 2,
        }],
        finish_at_ms: Some(anchor),
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    let s = r.snap();
    let sess = s.core.session.as_ref().unwrap();
    assert!(sess.anchored);
    assert_eq!(sess.ends_at_ms, anchor);

    let s = r.until(2 * 3600, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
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
    let bells = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| matches!(e, EngineEvent::Bell)).count();
    assert_eq!(bells, 1);
    assert!(!r.sim.is_playing());
    assert_eq!(r.sim.volume(), Some(70));
}

#[tokio::test(start_paused = true)]
async fn focus_music_is_locked_but_rest_and_upcoming_blocks_are_not() {
    let a: Vec<i64> = vec![200; 30];
    let r = rig(&[("focus", true, &a), ("rest", true, &a), ("other", true, &a), ("calm", false, &a)]);
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 30, 25), ("rest", 30, 5), PlayOrder::InOrder),
            repeat: 2,
        }],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(60).await;
    assert!(r.snap().core.session.as_ref().unwrap().locked);

    // Playing something else during focus is refused.
    let err =
        r.h.send(Command::PlaySource { source: src("other", 30), order: None, track_uri: None }).await.unwrap_err();
    assert!(matches!(err, EngineError::Locked(_)), "{err:?}");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));

    // Skipping and queueing are fine.
    let before = r.sim.current_uri();
    r.h.send(Command::Next).await.unwrap();
    assert_ne!(r.sim.current_uri(), before);
    r.h.send(Command::QueueAdd("spotify:track:t5".into())).await.unwrap();

    // So is the running block itself, but any later block can change.
    let set = |index, name| Command::SetSource { index, source: src(name, 30), order: None };
    assert!(matches!(r.h.send(set(0, "other")).await, Err(EngineError::Locked(_))));
    assert!(matches!(r.h.send(set(9, "other")).await, Err(EngineError::Invalid(_))));
    r.h.send(set(1, "calm")).await.unwrap();
    r.h.send(set(2, "other")).await.unwrap();
    let sess = r.snap().core.session.clone().unwrap();
    let names: Vec<&str> = sess.phases.iter().map(|p| p.source.name.as_str()).collect();
    assert_eq!(names, vec!["focus", "calm", "other", "rest"]);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));

    // During rest, the rest music can be swapped on the spot.
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:calm"));
    assert!(!r.snap().core.session.as_ref().unwrap().locked);
    let target = r.snap().core.session.as_ref().unwrap().target_ms;
    r.h.send(set(1, "rest")).await.unwrap();
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:rest"));
    assert_eq!(r.snap().core.session.as_ref().unwrap().target_ms, target, "the clock keeps running");

    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
}

#[tokio::test(start_paused = true)]
async fn outages_at_a_boundary_are_retried() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("rest", true, &a)]);
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 30, 25), ("rest", 30, 15), PlayOrder::InOrder),
            repeat: 2,
        }],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    // Knock Spotify out right before the first switch (24:30).
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 27_000).await;
    r.sim.fail_next(6);
    let s = r.until(120, |_| r.sim.context_uri().as_deref() == Some("spotify:playlist:rest")).await;
    assert_eq!(s.core.session.as_ref().unwrap().current, 1);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:rest"));
    assert!(s.core.session.as_ref().unwrap().phases[1].start_ms - T0 < 26 * MIN);
    // And the session still completes.
    r.until(4 * 3600, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
}

#[tokio::test(start_paused = true)]
async fn starting_without_a_device_is_a_clear_error() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("rest", true, &a)]);
    r.sim.drop_devices();
    r.secs(6).await;
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 30, 25), ("rest", 30, 5), PlayOrder::InOrder),
            repeat: 1,
        }],
        finish_at_ms: None,
    };
    let err = r.h.send(Command::Start(plan)).await.unwrap_err();
    assert_eq!(err, EngineError::Spotify(dialedin_core::spotify::SpotifyError::NoDevice));
    assert!(r.snap().core.session.is_none());
}

#[tokio::test(start_paused = true)]
async fn repeat_one_and_skip_phase_and_stop() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("rest", true, &a)]);
    let plan = SchedulePlan {
        entries: vec![ScheduleEntry {
            pomo: pomo("s", ("focus", 30, 25), ("rest", 30, 5), PlayOrder::InOrder),
            repeat: 2,
        }],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(30).await;
    // Looping one song for a whole block still ends inside the window.
    r.h.send(Command::Repeat(RepeatMode::Track)).await.unwrap();
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN));
    // Skip the rest block by hand.
    r.h.send(Command::SkipPhase).await.unwrap();
    let s = r.snap();
    assert_eq!(s.core.session.as_ref().unwrap().current, 2);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    // Stop leaves the music alone and clears the session.
    r.h.send(Command::Stop).await.unwrap();
    assert!(r.snap().core.session.is_none());
    assert!(r.sim.is_playing());
}

#[tokio::test(start_paused = true)]
async fn pomos_can_be_added_to_a_running_schedule() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("rest", true, &a), ("other", true, &a)]);
    let one = |name: &str, focus: &str| ScheduleEntry {
        pomo: pomo(name, (focus, 30, 25), ("rest", 30, 5), PlayOrder::InOrder),
        repeat: 1,
    };
    r.h.send(Command::Start(SchedulePlan { entries: vec![one("a", "focus")], finish_at_ms: None })).await.unwrap();
    // During the last block of the original schedule, add another pomo.
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Final);
    r.h.send(Command::Append(vec![one("b", "other")])).await.unwrap();
    r.secs(2).await;
    let sess = r.snap().core.session.clone().unwrap();
    assert_eq!(sess.phases.len(), 4);
    assert_ne!(sess.landing.mode, LandingMode::Final, "the rest block is no longer the end");
    assert_eq!(sess.phases[2].entry, 1);

    r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
    assert!(r.sim.is_playing(), "no bell or pause in the middle");
    let s = r.until(2 * 3600, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert!(in_window(phase_len(&s, 1), 5 * MIN));
    assert!(in_window(phase_len(&s, 2), 25 * MIN));
    // Once the music is fading, it is too late to add more.
    let err = r.h.send(Command::Append(vec![one("c", "focus")])).await.unwrap_err();
    assert!(matches!(err, EngineError::Invalid(_)));
}

#[tokio::test(start_paused = true)]
async fn liked_songs_and_artists_work_as_music_too() {
    // The built-in demo library has Liked Songs and artists.
    let clock = Clock::virtual_at(T0, 1.0);
    let sim = Arc::new(Sim::new(clock.clone(), 7));
    let h = engine::spawn(sim.clone(), clock.clone(), Settings::default());
    let r = Rig { sim, h, clock };
    let artist = Source {
        uri: "spotify:artist:simar0".into(),
        kind: SourceKind::Artist,
        name: "Anvil Choir".into(),
        image_url: None,
        subtitle: None,
        total: None,
    };
    let sp = Pomo {
        id: "x".into(),
        name: "x".into(),
        description: String::new(),
        focus: Side { secs: 25 * 60, source: Some(Source::liked(None)), order: PlayOrder::Shuffle },
        rest: Side { secs: 5 * 60, source: Some(artist), order: PlayOrder::InOrder },
    };
    r.h.send(Command::Start(SchedulePlan { entries: vec![ScheduleEntry { pomo: sp, repeat: 1 }], finish_at_ms: None }))
        .await
        .unwrap();
    assert!(r.sim.log().iter().any(|l| l.starts_with("play uris[")), "liked songs play as a list: {:?}", r.sim.log());
    assert!(r.sim.is_playing());
    let s = r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN), "focus ran {} ms", phase_len(&s, 0));
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:artist:simar0"));
    r.until(20 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
}

fn one_pomo(focus_min: u32, rest_min: u32, repeat: u32, finish_at_ms: Option<i64>) -> SchedulePlan {
    let pomo = pomo("s", ("focus", 30, focus_min), ("rest", 30, rest_min), PlayOrder::InOrder);
    SchedulePlan { entries: vec![ScheduleEntry { pomo, repeat }], finish_at_ms }
}

fn two_lists() -> Rig {
    let a: Vec<i64> = vec![210; 30];
    rig(&[("focus", true, &a), ("rest", true, &a), ("other", true, &a)])
}

#[tokio::test(start_paused = true)]
async fn five_more_minutes_during_the_final_fade_brings_the_volume_back() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    r.until(10 * 60, |_| r.sim.volume() < Some(60)).await;
    r.h.send(Command::Extend(5 * MIN)).await.unwrap();
    r.secs(3).await;
    assert_eq!(r.sim.volume(), Some(70));
    // It fades again at the new end.
    r.until(10 * 60, |_| r.sim.volume() < Some(60)).await;
    r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert_eq!(r.sim.volume(), Some(70));
}

#[tokio::test(start_paused = true)]
async fn rest_music_changed_while_paused_is_what_play_starts() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 2, None))).await.unwrap();
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    r.secs(30).await;
    r.h.send(Command::Pause).await.unwrap();
    r.h.send(Command::SetSource { index: 1, source: src("other", 30), order: None }).await.unwrap();
    assert!(!r.sim.is_playing(), "choosing music does not end the pause");
    r.h.send(Command::Resume).await.unwrap();
    assert!(r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
}

#[tokio::test(start_paused = true)]
async fn the_timer_keeps_running_while_the_music_is_paused() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    r.secs(600).await;
    r.h.send(Command::Pause).await.unwrap();
    // The block ends on time and the next one starts its music.
    r.until(16 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!((phase_len(&r.snap(), 0) - 25 * MIN).abs() <= 1_000);
    r.secs(2).await;
    assert!(r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:rest"));
    let s = r.snap();
    let ends = s.core.session.as_ref().unwrap().ends_at_ms;
    assert_eq!(s.secs_left(Duration::from_secs(60)), Some((ends - s.now_ms + 999) / 1000 - 60));
    // Pausing during the final fade is no different.
    r.until(10 * 60, |_| r.sim.volume() < Some(60)).await;
    r.h.send(Command::Pause).await.unwrap();
    r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert!((r.clock.now_ms() - ends).abs() <= 1_500);
}

#[tokio::test(start_paused = true)]
async fn skipping_a_block_during_a_finish_time_fade_fades_again() {
    let r = two_lists();
    // 30 min of blocks squeezed into 16: the fade starts before the last block.
    r.h.send(Command::UpdateSettings(Settings { wind_down_secs: 300, ..Default::default() })).await.unwrap();
    r.h.send(Command::Start(one_pomo(25, 5, 1, Some(T0 + 16 * MIN)))).await.unwrap();
    r.until(16 * 60, |_| r.sim.volume() < Some(70)).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 0, "still in focus");
    r.h.send(Command::SkipPhase).await.unwrap();
    r.secs(1).await;
    assert_eq!(r.sim.volume(), Some(70));
    // Five minutes are left, and a fade takes at most 40% of the last block.
    r.until(4 * 60, |_| r.sim.volume() < Some(70)).await;
}
