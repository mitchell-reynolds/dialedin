//! End-to-end sessions against the simulated Spotify, on a paused clock.
//!
//! These tests run whole sessions in virtual time: hours of "music" finish in
//! milliseconds, and every boundary is checked against the tolerance window.

use dialedin_core::clock::Clock;
use dialedin_core::engine::{
    self, BELL_GAP_MS, Command, EngineError, EngineEvent, EngineHandle, LandingMode, SessionStatus, Snapshot,
};
use dialedin_core::landing;
use dialedin_core::model::*;
use dialedin_core::spotify::sim::Sim;
use dialedin_core::spotify::{RepeatMode, SpotifyApi, SpotifyError};
use std::sync::{Arc, Mutex};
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

fn pomo(name: &str, focus: (&str, usize, u32), recharge: (&str, usize, u32), order: PlayOrder) -> Pomo {
    Pomo {
        id: name.into(),
        name: name.into(),
        description: String::new(),
        focus: Side { secs: focus.2 * 60, source: Some(src(focus.0, focus.1)), order },
        recharge: Side { secs: recharge.2 * 60, source: Some(src(recharge.0, recharge.1)), order },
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
    async fn until(&self, max_secs: u64, mut f: impl FnMut(&Snapshot) -> bool) -> Arc<Snapshot> {
        for _ in 0..max_secs {
            let s = self.snap();
            if f(&s) {
                return s;
            }
            self.secs(1).await;
        }
        panic!("condition not reached within {max_secs}s; last snapshot: {:#?}", self.snap().core.session);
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
}

/// The queue as the app shows it.
fn queue(r: &Rig) -> Vec<String> {
    r.snap().core.upcoming.iter().map(|t| t.id.clone()).collect()
}

/// How many times Spotify was handed a list of songs in place of its own order.
fn lists_sent(r: &Rig) -> usize {
    r.sim.log().iter().filter(|l| l.starts_with("play uris[")).count()
}

fn playing(r: &Rig) -> String {
    r.sim.current_uri().unwrap_or_default().replace("spotify:track:", "")
}

fn phase_len(s: &Snapshot, i: usize) -> i64 {
    let p = &s.core.session.as_ref().unwrap().phases[i];
    p.end_ms - p.start_ms
}

fn in_window(len_ms: i64, nominal_ms: i64) -> bool {
    let w = landing::window(nominal_ms);
    // One second of slack for the switch lead and tick granularity.
    len_ms >= nominal_ms - w.early_ms - 1_000 && len_ms <= nominal_ms + w.late_ms + 1_000
}

#[tokio::test(start_paused = true)]
async fn a_pomo_lands_on_song_boundaries_and_rings_the_bell() {
    let focus: Vec<i64> = vec![210; 20];
    let recharge: Vec<i64> = vec![180; 10];
    let r = rig(&[("focus", true, &focus), ("recharge", true, &recharge)]);
    let mut events = r.h.subscribe();
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 20, 25), ("recharge", 10, 5), PlayOrder::InOrder); 1],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));

    // Focus: 7 songs of 3:30 end at 24:30, which is inside the window; an
    // eighth would end at 28:00, which is not.
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    let len = phase_len(&s, 0);
    assert!((len - (24 * MIN + 30_000 - 700)).abs() <= 1_000, "focus ran {len} ms");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    assert_eq!(s.core.session.as_ref().unwrap().landing.mode, LandingMode::Final);

    // Rest is the last block: it ends exactly on time with a fade and the bell.
    let recharge_start = s.core.session.as_ref().unwrap().phases[1].start_ms;
    let s = r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert!((phase_len(&s, 1) - 5 * MIN).abs() <= 50, "recharge ran {} ms", phase_len(&s, 1));
    assert!((r.clock.now_ms() - (recharge_start + 5 * MIN)).abs() <= 1_500);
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

fn tricky_plan(order: PlayOrder) -> SessionPlan {
    let mut sp = pomo("s", ("focus", 11, 25), ("recharge", 6, 5), order);
    // No track count: the engine then starts at the top of the list, which
    // keeps this scenario predictable.
    sp.focus.source.as_mut().unwrap().total = None;
    SessionPlan { pomos: vec![sp; 1], finish_at_ms: None }
}

#[tokio::test(start_paused = true)]
async fn the_songs_after_the_next_one_are_rearranged_so_one_ends_inside_the_window() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    r.secs(5).await;

    // The queue shows five songs. Left alone they would end at 10:00, 15:00,
    // 20:00, 23:20 and 31:40. The next one stays; of the four behind it, three
    // now add up to end at 26:40, and the one left over comes after them.
    assert_eq!(queue(&r), ["t2", "t3", "t5", "t6", "t4"]);
    let s = r.snap();
    let landing = &s.core.session.as_ref().unwrap().landing;
    assert_eq!(landing.mode, LandingMode::Song);
    assert_eq!(landing.track_uri.as_deref(), Some("spotify:track:t6"));
    assert!((landing.at_ms.unwrap() - (T0 + 26 * MIN + 40_000)).abs() <= 1_000);

    // Spotify is told when it starts to matter: at the end of the song after
    // which its own order would differ.
    r.until(6 * 60, |_| playing(&r) == "t2").await;
    assert_eq!(lists_sent(&r), 0);
    r.until(6 * 60, |_| playing(&r) == "t3").await;
    assert_eq!(lists_sent(&r), 1);
    r.secs(5).await;
    assert_eq!(queue(&r), ["t5", "t6", "t4", "t7", "t8"]);
    let pb = r.snap().core.playback.clone().unwrap();
    assert!(pb.shuffle, "the block is still a shuffled one");
    assert_eq!(pb.context_uri.as_deref(), Some("spotify:playlist:focus"), "and still plays from its playlist");

    let (heard, s) = r.heard_until(20 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(heard, ["t3", "t5", "t6"], "t6 is the last song of the block");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    assert_eq!(lists_sent(&r), 1);
    assert!(!r.sim.log().iter().any(|l| l.starts_with("queue ")), "nothing is added to Spotify's queue");
    // Two song changes were made a moment early: the hand-over and the switch.
    let len = phase_len(&s, 0);
    assert!((len - (26 * MIN + 40_000 - 1_400)).abs() <= 1_000, "focus ran {len} ms");
}

#[tokio::test(start_paused = true)]
async fn next_always_plays_the_song_that_was_shown_as_next() {
    let focus: Vec<i64> = (0..40).map(|i| 150 + (i * 37) % 210).collect();
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", false, &focus), ("recharge", false, &recharge)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 40, 25), ("recharge", 6, 5), PlayOrder::Shuffle); 1],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    // Skips all through the block, some with the app's button and some from
    // outside it, as a media key would.
    for (i, wait) in [200, 150, 95, 240, 60, 170, 20, 110, 45, 130, 80].into_iter().enumerate() {
        r.secs(wait).await;
        if r.snap().core.session.as_ref().unwrap().current != 0 {
            break;
        }
        let shown = queue(&r);
        if i % 2 == 0 {
            r.sim.next().await.unwrap();
        } else {
            r.h.send(Command::Next).await.unwrap();
        }
        assert_eq!(playing(&r), shown[0], "skip {i} at {} s", r.elapsed() / 1000);
        assert_eq!(shown.len(), 5);
    }
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN), "focus ran {} ms", phase_len(&s, 0));
    assert!(!r.sim.log().iter().any(|l| l.starts_with("queue ")));
}

#[tokio::test(start_paused = true)]
async fn the_next_button_fits_the_songs_behind_the_next_one_again() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    r.secs(60).await;
    assert_eq!(queue(&r), ["t2", "t3", "t5", "t6", "t4"]);
    // Next, four minutes before the song would have ended: t2 plays, and what
    // comes after it has four minutes more to fill.
    r.h.send(Command::Next).await.unwrap();
    assert_eq!(playing(&r), "t2");
    r.secs(2).await;
    assert_eq!(queue(&r), ["t3", "t5", "t6", "t7", "t4"]);
    assert_eq!(lists_sent(&r), 0, "Spotify's own order still has the right song next");
    // Next again. t3 plays, and the song after it is not the one Spotify had
    // there: the new order goes out with the skip itself.
    r.secs(8).await;
    r.h.send(Command::Next).await.unwrap();
    assert_eq!(playing(&r), "t3");
    assert_eq!(lists_sent(&r), 1);
    r.secs(2).await;
    assert_eq!(queue(&r), ["t5", "t6", "t7", "t4", "t8"]);

    let (heard, s) = r.heard_until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(heard, ["t3", "t5", "t6", "t7", "t4"]);
    // 1:10 of skipped songs, then 5:00 + 3:20 + 8:20 + 2:30 + 5:00.
    let len = phase_len(&s, 0);
    assert!((len - (25 * MIN + 20_000 - 700)).abs() <= 1_000, "focus ran {len} ms");
    assert_eq!(lists_sent(&r), 1);
    assert!(r.sim.log().iter().all(|l| !l.starts_with("volume ")), "it ended with a song, not with a fade");
}

#[tokio::test(start_paused = true)]
async fn a_skip_from_outside_is_made_up_for_when_that_song_ends() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    r.secs(60).await;
    r.sim.next().await.unwrap();
    assert_eq!(playing(&r), "t2");
    r.secs(10).await;
    // The songs behind t3 are fitted to the four minutes that were skipped.
    assert_eq!(queue(&r), ["t3", "t5", "t6", "t7", "t4"]);
    assert_eq!(lists_sent(&r), 0, "nothing is sent in the middle of a song");
    r.until(6 * 60, |_| playing(&r) == "t3").await;
    assert_eq!(lists_sent(&r), 1);
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    // 1:00 + 5:00 + 5:00 + 3:20 + 8:20 + 2:30 is 25:10.
    let len = phase_len(&s, 0);
    assert!((len - (25 * MIN + 10_000 - 1_400)).abs() <= 1_000, "focus ran {len} ms");
}

#[tokio::test(start_paused = true)]
async fn a_song_too_long_for_the_block_leaves_the_queue() {
    // A 30-minute song in a 30-minute block, third in line.
    let focus: [i64; 12] = [200, 180, 1800, 240, 200, 220, 210, 190, 230, 205, 215, 225];
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &focus), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    let mut plan = tricky_plan(PlayOrder::Shuffle);
    plan.pomos[0].focus.secs = 30 * 60;
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(5).await;
    assert_eq!(queue(&r), ["t2", "t4", "t5", "t6", "t7"]);
    r.until(10 * 60, |_| playing(&r) == "t4").await;
    assert_eq!(lists_sent(&r), 1);
    let s = r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 30 * MIN), "focus ran {} ms", phase_len(&s, 0));
    assert!(r.sim.log().iter().all(|l| !l.starts_with("volume ")), "no song had to be cut");
}

#[tokio::test(start_paused = true)]
async fn a_song_too_long_that_is_next_is_left_alone_and_can_be_skipped() {
    let focus: [i64; 12] = [200, 1800, 180, 240, 200, 220, 210, 190, 230, 205, 215, 225];
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &focus), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    let mut plan = tricky_plan(PlayOrder::Shuffle);
    plan.pomos[0].focus.secs = 30 * 60;
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(5).await;
    assert_eq!(queue(&r)[0], "t2");
    assert_eq!(lists_sent(&r), 0);
    // It starts when its turn comes. Skipped, the block goes on to land on a song.
    r.until(5 * 60, |_| playing(&r) == "t2").await;
    r.secs(20).await;
    r.h.send(Command::Next).await.unwrap();
    assert_eq!(playing(&r), "t3");
    let s = r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 30 * MIN), "focus ran {} ms", phase_len(&s, 0));
    assert!(r.sim.log().iter().all(|l| !l.starts_with("volume ")), "no song had to be cut");
}

#[tokio::test(start_paused = true)]
async fn a_song_queued_by_hand_plays_next_and_only_once() {
    let recharge: Vec<i64> = vec![180; 6];
    let extra: [i64; 1] = [120];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge), ("extra", true, &extra)]);
    r.sim.lock_shuffle();
    // Queueing is for Recharge Blocks, so the tricky list is the recharge music here.
    let mut sp = pomo("s", ("recharge", 6, 5), ("focus", 11, 25), PlayOrder::Shuffle);
    sp.recharge.source.as_mut().unwrap().total = None;
    r.h.send(Command::Start(SessionPlan { pomos: vec![sp; 2], finish_at_ms: None })).await.unwrap();
    r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    r.secs(30).await;
    r.h.send(Command::QueueAdd("spotify:track:t18".into())).await.unwrap();
    r.secs(2).await;
    assert_eq!(queue(&r)[..2], ["t18", "t2"], "it goes in front, and the song behind it stays as well");
    let (heard, s) = r.heard_until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 2)).await;
    assert_eq!(heard.iter().filter(|t| *t == "t18").count(), 1, "heard {heard:?}");
    assert_eq!(heard[..3], ["t1", "t18", "t2"]);
    assert!(in_window(phase_len(&s, 1), 25 * MIN), "recharge ran {} ms", phase_len(&s, 1));
}

#[tokio::test(start_paused = true)]
async fn when_spotify_goes_quiet_over_a_list_the_playlist_plays_on() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.sim.break_lists();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    // The first list goes out when t2 ends, and Spotify stops.
    r.until(11 * 60, |_| lists_sent(&r) == 1).await;
    assert!(!r.sim.is_playing());
    r.secs(4).await;
    assert!(r.sim.is_playing(), "the playlist was started again");
    assert_eq!(playing(&r), "t3", "at the song that was due");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    // Nothing is rearranged after that: the block ends as "in order" would.
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(lists_sent(&r), 1);
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50, "focus ran {} ms", phase_len(&s, 0));
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_does_not_turn_rearranging_back_on() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.sim.break_lists();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    r.until(11 * 60, |_| lists_sent(&r) == 1).await;
    r.secs(4).await;
    r.sim.fail_next(6);
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap_err();
    r.sim.fail_next(0);
    r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(lists_sent(&r), 1, "the session that was left running still sends no list");
}

#[tokio::test(start_paused = true)]
async fn a_list_that_runs_out_gives_way_to_the_playlist() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    // Spotify gets a list of 20 songs when t2 ends. Then the block is made an
    // hour longer, and the person skips through all of the list.
    r.until(11 * 60, |_| lists_sent(&r) == 1).await;
    r.h.send(Command::Extend(60 * MIN)).await.unwrap();
    for _ in 0..19 {
        r.secs(4).await;
        r.sim.next().await.unwrap();
    }
    r.secs(6).await;
    assert_eq!(r.sim.context_uri(), None, "the last song of the list is playing");
    // Spotify would start the list over. The playlist takes over instead, at
    // the song that is shown as next.
    let next = queue(&r)[0].clone();
    r.until(10 * 60, |_| r.sim.context_uri().is_some()).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    assert_eq!(playing(&r), next);
    assert_eq!(lists_sent(&r), 1);
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 0);
}

#[tokio::test(start_paused = true)]
async fn shuffle_turned_off_brings_the_playlist_back_in_its_own_order() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.sim.lock_shuffle();
    r.h.send(Command::Start(tricky_plan(PlayOrder::Shuffle))).await.unwrap();
    r.until(11 * 60, |_| playing(&r) == "t3").await;
    assert_eq!(lists_sent(&r), 1);
    r.secs(5).await;
    assert_eq!(queue(&r)[0], "t5");
    r.h.send(Command::Shuffle(false)).await.unwrap();
    r.secs(2).await;
    assert!(!r.snap().core.playback.as_ref().unwrap().shuffle);
    // The next song is still the one that was shown; after it the playlist
    // goes on as it is written.
    r.until(6 * 60, |_| playing(&r) == "t5").await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    r.secs(5).await;
    assert_eq!(queue(&r), ["t6", "t7", "t8", "t9", "t10"]);
    assert_eq!(lists_sent(&r), 1);
}

#[tokio::test(start_paused = true)]
async fn in_order_playback_is_never_reordered() {
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &TRICKY), ("recharge", true, &recharge)]);
    r.h.send(Command::Start(tricky_plan(PlayOrder::InOrder))).await.unwrap();
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(lists_sent(&r), 0, "the order is Spotify's own all the way");
    assert!(!r.sim.log().iter().any(|l| l.starts_with("queue ")));
    // The 8:20 song is faded out at the 25:00 target instead.
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50);
}

#[tokio::test(start_paused = true)]
async fn skipping_songs_never_breaks_the_window() {
    // Mixed song lengths, shuffled, with the person skipping at 10 min and
    // twice at 20 min (from outside the app, as media keys would).
    let focus: Vec<i64> = (0..40).map(|i| 150 + (i * 37) % 210).collect();
    let recharge: Vec<i64> = (0..20).map(|i| 170 + (i * 53) % 160).collect();
    let r = rig(&[("focus", false, &focus), ("recharge", false, &recharge)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 40, 45), ("recharge", 20, 15), PlayOrder::Shuffle); 2],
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
    let recharge: Vec<i64> = vec![180; 6];
    let r = rig(&[("focus", true, &focus), ("recharge", true, &recharge)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 6, 25), ("recharge", 6, 5), PlayOrder::InOrder); 1],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.until(24 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.landing.mode == LandingMode::Cut)).await;
    r.sim.clear_log();
    let s = r.until(6 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!((phase_len(&s, 0) - 25 * MIN).abs() <= 50, "cut exactly at the target");
    let log = r.sim.log();
    let play = log.iter().position(|l| l == "play spotify:playlist:recharge").expect("switched to recharge");
    let before: Vec<u8> =
        log[..play].iter().filter_map(|l| l.strip_prefix("volume ")).filter_map(|v| v.parse().ok()).collect();
    assert_eq!(before, vec![56, 45, 36], "fade before the cut");
    assert!(log[play..].iter().any(|l| l == "volume 70"), "volume restored after the cut");
    assert_eq!(r.sim.volume(), Some(70));
}

#[tokio::test(start_paused = true)]
async fn a_finish_time_is_met_exactly_and_drift_is_absorbed() {
    let focus: Vec<i64> = vec![210; 30];
    let recharge: Vec<i64> = vec![180; 30];
    let r = rig(&[("focus", true, &focus), ("recharge", true, &recharge)]);
    let mut events = r.h.subscribe();
    let anchor = T0 + 60 * MIN;
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 30, 25), ("recharge", 30, 5), PlayOrder::InOrder); 2],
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

fn set_source(index: usize, name: &str) -> Command {
    Command::SetSource { index, source: src(name, 30), order: None }
}

#[tokio::test(start_paused = true)]
async fn nothing_that_plays_can_change_during_a_focus_block() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.secs(60).await;
    assert!(r.snap().core.session.as_ref().unwrap().locked);

    // Not the running block, not a later one, and no songs from elsewhere.
    let play = Command::PlaySource { source: src("other", 30), order: None, track_uri: None };
    let queue = Command::QueueAdd("spotify:track:t61".into());
    for cmd in [play, queue, set_source(0, "other"), set_source(1, "other"), set_source(2, "other")] {
        let what = format!("{cmd:?}");
        let res = r.h.send(cmd).await;
        assert!(matches!(res, Err(EngineError::Locked(_))), "{what} gave {res:?}");
    }
    let names: Vec<String> =
        r.snap().core.session.as_ref().unwrap().phases.iter().map(|p| p.source.name.clone()).collect();
    assert_eq!(names, ["focus", "recharge", "focus", "recharge"]);

    // The three player buttons still work.
    let before = r.sim.current_uri();
    r.h.send(Command::Next).await.unwrap();
    assert_ne!(r.sim.current_uri(), before);
    r.h.send(Command::Previous).await.unwrap();
    r.h.send(Command::Pause).await.unwrap();
    assert!(!r.sim.is_playing());
    r.h.send(Command::Resume).await.unwrap();
    assert!(r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
}

#[tokio::test(start_paused = true)]
async fn any_block_can_change_during_a_recharge_block() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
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

    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
    assert!(matches!(r.h.send(set_source(3, "recharge")).await, Err(EngineError::Locked(_))));
}

#[tokio::test(start_paused = true)]
async fn outages_at_a_boundary_are_retried() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("recharge", true, &a)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 30, 25), ("recharge", 30, 15), PlayOrder::InOrder); 2],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    // Knock Spotify out right before the first switch (24:30).
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 27_000).await;
    r.sim.fail_next(6);
    let s = r.until(120, |_| r.sim.context_uri().as_deref() == Some("spotify:playlist:recharge")).await;
    assert_eq!(s.core.session.as_ref().unwrap().current, 1);
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    assert!(s.core.session.as_ref().unwrap().phases[1].start_ms - T0 < 26 * MIN);
    // And the session still completes.
    r.until(4 * 3600, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
}

#[tokio::test(start_paused = true)]
async fn starting_without_a_device_is_a_clear_error() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("recharge", true, &a)]);
    r.sim.drop_devices();
    r.secs(6).await;
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 30, 25), ("recharge", 30, 5), PlayOrder::InOrder); 1],
        finish_at_ms: None,
    };
    let err = r.h.send(Command::Start(plan)).await.unwrap_err();
    assert_eq!(err, EngineError::Spotify(dialedin_core::spotify::SpotifyError::NoDevice));
    assert!(r.snap().core.session.is_none());
}

#[tokio::test(start_paused = true)]
async fn repeat_one_and_skip_phase_and_stop() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("recharge", true, &a)]);
    let plan = SessionPlan {
        pomos: vec![pomo("s", ("focus", 30, 25), ("recharge", 30, 5), PlayOrder::InOrder); 2],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(30).await;
    // Looping one song for a whole block still ends inside the window.
    r.h.send(Command::Repeat(RepeatMode::Track)).await.unwrap();
    let s = r.until(30 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN));
    // Skip the recharge block by hand.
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
async fn a_start_that_fails_leaves_the_running_session_alone() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("recharge", true, &a)]);
    let plan = |name: &str| SessionPlan {
        pomos: vec![pomo(name, ("focus", 30, 25), ("recharge", 30, 5), PlayOrder::InOrder)],
        finish_at_ms: None,
    };
    r.h.send(Command::Start(plan("first"))).await.unwrap();
    r.secs(30).await;
    r.sim.fail_next(6);
    let err = r.h.send(Command::Start(plan("second"))).await.unwrap_err();
    assert!(matches!(err, EngineError::Spotify(SpotifyError::Network(_))));
    r.sim.fail_next(0);
    let s = r.snap();
    let session = s.core.session.as_ref().unwrap();
    assert_eq!(session.phases[0].pomo_name, "first");
    assert_eq!(session.status, SessionStatus::Running);
    // And a start that works still takes its place.
    r.h.send(Command::Start(plan("second"))).await.unwrap();
    assert_eq!(r.snap().core.session.as_ref().unwrap().phases[0].pomo_name, "second");
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_leaves_the_summary_of_the_last_session() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.until(3600, done).await;
    r.sim.fail_next(6);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap_err();
    r.sim.fail_next(0);
    assert!(done(&r.snap()));
    let nothing = SessionPlan { pomos: vec![], finish_at_ms: None };
    assert!(matches!(r.h.send(Command::Start(nothing)).await, Err(EngineError::Invalid(_))));
    assert!(done(&r.snap()));
}

#[tokio::test(start_paused = true)]
async fn pomos_can_be_added_to_a_running_session() {
    let a: Vec<i64> = vec![210; 30];
    let r = rig(&[("focus", true, &a), ("recharge", true, &a), ("other", true, &a)]);
    let one = |name: &str, focus: &str| pomo(name, (focus, 30, 25), ("recharge", 30, 5), PlayOrder::InOrder);
    r.h.send(Command::Start(SessionPlan { pomos: vec![one("a", "focus")], finish_at_ms: None })).await.unwrap();
    // During the last block of the original session, add another pomo.
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Final);
    r.h.send(Command::Append(vec![one("b", "other")])).await.unwrap();
    r.secs(2).await;
    let sess = r.snap().core.session.clone().unwrap();
    assert_eq!(sess.phases.len(), 4);
    assert_ne!(sess.landing.mode, LandingMode::Final, "the recharge block is no longer the end");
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
        recharge: Side { secs: 5 * 60, source: Some(artist), order: PlayOrder::InOrder },
    };
    r.h.send(Command::Start(SessionPlan { pomos: vec![sp; 1], finish_at_ms: None })).await.unwrap();
    assert!(r.sim.log().iter().any(|l| l.starts_with("play uris[")), "liked songs play as a list: {:?}", r.sim.log());
    assert!(r.sim.is_playing());
    let s = r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    assert!(in_window(phase_len(&s, 0), 25 * MIN), "focus ran {} ms", phase_len(&s, 0));
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:artist:simar0"));
    r.until(20 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
}

fn one_pomo(focus_min: u32, recharge_min: u32, repeat: usize, finish_at_ms: Option<i64>) -> SessionPlan {
    let pomo = pomo("s", ("focus", 30, focus_min), ("recharge", 30, recharge_min), PlayOrder::InOrder);
    SessionPlan { pomos: vec![pomo; repeat], finish_at_ms }
}

fn two_lists() -> Rig {
    let a: Vec<i64> = vec![210; 30];
    rig(&[("focus", true, &a), ("recharge", true, &a), ("other", true, &a)])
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
async fn music_chosen_for_the_running_block_plays_right_then_even_when_paused() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 2, None))).await.unwrap();
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    r.secs(30).await;
    r.h.send(Command::Pause).await.unwrap();
    assert!(!r.sim.is_playing());
    r.h.send(set_source(1, "other")).await.unwrap();
    assert!(r.sim.is_playing(), "choosing music for the block that is running plays it");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));

    // Music for a later block is only noted: a pause stays a pause.
    r.h.send(Command::Pause).await.unwrap();
    r.h.send(set_source(3, "focus")).await.unwrap();
    assert!(!r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:other"));
}

#[tokio::test(start_paused = true)]
async fn music_that_could_not_start_starts_when_spotify_plays_again() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    // Spotify is closed when the recharge block begins, and the person presses
    // pause while dialedin is still trying.
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 20_000).await;
    r.sim.drop_devices();
    r.until(60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    r.secs(3).await;
    let _ = r.h.send(Command::Pause).await;
    r.sim.clear_log();
    r.secs(30).await;
    assert!(r.sim.log().iter().all(|l| !l.starts_with("play")), "no more tries after the pause: {:?}", r.sim.log());
    // Spotify is opened again and plays what it had. The block's own music takes over.
    r.sim.wake_device();
    r.until(30, |_| r.sim.context_uri().as_deref() == Some("spotify:playlist:recharge")).await;
    assert!(r.sim.is_playing());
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
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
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
    let r = rig(&[("recharge", true, &a), ("a", true, &a), ("b", true, &a), ("c", true, &a), ("d", true, &a)]);
    let one = |name: &str| pomo(name, (name, 30, 25), ("recharge", 30, 5), PlayOrder::InOrder);
    let plan = SessionPlan { pomos: ["a", "b", "c", "d"].map(one).to_vec(), finish_at_ms: None };
    r.h.send(Command::Start(plan)).await.unwrap();
    r.secs(60).await;
    let names = || pomos_of(&r.snap()).into_iter().map(|p| p.0).collect::<String>();
    let entry = |name: &str| pomos_of(&r.snap()).into_iter().find(|p| p.0 == name).unwrap().1;
    let (a, b, c, d) = (entry("a"), entry("b"), entry("c"), entry("d"));

    // While a Focus Block runs, the pomos that follow stay as they are.
    assert!(matches!(r.h.send(Command::MovePomo { entry: d, to: 0 }).await, Err(EngineError::Locked(_))));
    assert!(matches!(r.h.send(Command::RemovePomo(d)).await, Err(EngineError::Locked(_))));
    assert_eq!(names(), "abcd");
    r.h.send(Command::SkipPhase).await.unwrap();
    r.secs(1).await;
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

    // They play in the new order. A pomo can be added in a Focus Block too,
    // and gets a number of its own.
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 2)).await;
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:b"));
    r.h.send(Command::Append(vec![one("c")])).await.unwrap();
    r.secs(1).await;
    assert_eq!(names(), "abdc");
    let mut numbers: Vec<usize> = pomos_of(&r.snap()).iter().map(|p| p.1).collect();
    numbers.sort();
    numbers.dedup();
    assert_eq!(numbers.len(), 4);
    assert!(matches!(r.h.send(Command::RemovePomo(entry("c"))).await, Err(EngineError::Locked(_))));

    // With nothing left after it, the running pomo is the end of the session.
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 3)).await;
    for gone in [a, b] {
        assert!(matches!(r.h.send(Command::RemovePomo(gone)).await, Err(EngineError::Invalid(_))));
    }
    r.h.send(Command::RemovePomo(d)).await.unwrap();
    r.h.send(Command::RemovePomo(entry("c"))).await.unwrap();
    r.secs(1).await;
    assert_eq!(r.snap().core.session.as_ref().unwrap().landing.mode, LandingMode::Final);
    let s = r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert!((phase_len(&s, 3) - 5 * MIN).abs() <= 50);
    assert!(!r.sim.is_playing());
    assert!(matches!(r.h.send(Command::MovePomo { entry: b, to: 0 }).await, Err(EngineError::Invalid(_))));
}

fn done(s: &Snapshot) -> bool {
    s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)
}

fn at_block(i: usize) -> impl Fn(&Snapshot) -> bool {
    move |s| s.core.session.as_ref().is_some_and(|x| x.current == i)
}

fn ends(s: &Snapshot) -> i64 {
    s.core.session.as_ref().unwrap().ends_at_ms
}

#[tokio::test(start_paused = true)]
async fn removing_a_pomo_from_a_session_with_a_set_end_still_ends_it_at_that_time() {
    let r = two_lists();
    // Two hours of pomos, squeezed into an hour and a half.
    let anchor = T0 + 90 * MIN;
    r.h.send(Command::Start(one_pomo(25, 5, 4, Some(anchor)))).await.unwrap();
    r.until(30 * 60, at_block(1)).await;
    let before = r.snap();
    assert_eq!(ends(&before), anchor);
    let last = before.core.session.as_ref().unwrap().phases[7].entry;
    r.h.send(Command::RemovePomo(last)).await.unwrap();
    r.secs(1).await;
    let after = r.snap();
    assert_eq!(after.core.session.as_ref().unwrap().phases.len(), 6);
    assert_eq!(ends(&after), anchor, "the time that was set is the time it ends");
    // The pomos that are left get the room: their blocks are longer than they were.
    let length = |s: &Snapshot, i: usize| {
        let p = &s.core.session.as_ref().unwrap().phases[i];
        p.end_ms - p.start_ms
    };
    assert!(length(&after, 2) > length(&before, 2));

    let s = r.until(100 * 60, done).await;
    assert!((ends(&s) - anchor).abs() <= 50);
}

#[tokio::test(start_paused = true)]
async fn a_set_end_too_far_off_is_not_filled_with_one_long_last_block() {
    let r = two_lists();
    // One hour of pomos and four hours until the set end: stretching cannot
    // fill that, so the blocks run at their own length.
    let anchor = T0 + 240 * MIN;
    r.h.send(Command::Start(one_pomo(25, 5, 2, Some(anchor)))).await.unwrap();
    r.secs(1).await;
    assert!(r.snap().core.session.as_ref().unwrap().anchored);
    assert!((ends(&r.snap()) - (T0 + 60 * MIN)).abs() <= 5 * MIN, "it says when it will really end");

    let s = r.until(120 * 60, done).await;
    assert_eq!(phase_len(&s, 3) / 1000, 300, "the last Recharge Block ran its 5:00, not hours");
    assert!((ends(&s) - (T0 + 60 * MIN)).abs() <= 8 * MIN);
    assert!(!r.sim.is_playing());
}

#[tokio::test(start_paused = true)]
async fn five_minutes_can_be_added_to_a_block_or_taken_off_it() {
    let r = two_lists();
    let target = |r: &Rig| r.snap().core.session.as_ref().unwrap().target_ms;
    r.h.send(Command::Start(one_pomo(25, 5, 2, None))).await.unwrap();
    r.secs(60).await;
    r.h.send(Command::Extend(5 * MIN)).await.unwrap();
    r.secs(1).await;
    assert_eq!(target(&r), T0 + 30 * MIN);
    r.h.send(Command::Extend(-5 * MIN)).await.unwrap();
    r.h.send(Command::Extend(-5 * MIN)).await.unwrap();
    r.secs(1).await;
    assert_eq!(target(&r), T0 + 20 * MIN);

    // A block cannot lose more time than it has left.
    r.secs(16 * 60).await;
    let too_much = EngineError::Invalid("This block has less time left than that.".into());
    assert_eq!(r.h.send(Command::Extend(-5 * MIN)).await, Err(too_much));
    assert_eq!(r.snap().core.session.as_ref().unwrap().current, 0);
    let s = r.until(10 * 60, at_block(1)).await;
    let ran = phase_len(&s, 0);
    assert!(ran > 18 * MIN && ran < 23 * MIN, "the Focus Block ran {ran} ms");

    // With a set end, no block is pushed past it.
    let r = two_lists();
    let anchor = T0 + 30 * MIN;
    r.h.send(Command::Start(one_pomo(25, 5, 1, Some(anchor)))).await.unwrap();
    r.secs(60).await;
    r.h.send(Command::Extend(5 * MIN)).await.unwrap();
    r.secs(1).await;
    assert_eq!(target(&r), anchor);
    let set = EngineError::Invalid("This session has a set ending time.".into());
    assert_eq!(r.h.send(Command::Extend(5 * MIN)).await, Err(set));
    assert_eq!(ends(&r.snap()), anchor);
}

// ------------------------------------------------------------------
// The bell
// ------------------------------------------------------------------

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

#[tokio::test(start_paused = true)]
async fn the_bell_rings_a_moment_after_the_last_block_ends() {
    let r = two_lists();
    let rang = bells(&r);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    let s = r.until(40 * 60, done).await;
    // The music stops, there are 200 ms of nothing, and then the bell.
    assert_eq!(BELL_GAP_MS, 200);
    assert_eq!(*rang.lock().unwrap(), [(ends(&s) + 200, false)]);
    assert_eq!(r.sim.volume(), Some(70));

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

// ------------------------------------------------------------------
// Silence
// ------------------------------------------------------------------

fn silent_recharge(repeat: usize) -> SessionPlan {
    let mut plan = one_pomo(25, 5, repeat, None);
    for pomo in &mut plan.pomos {
        pomo.recharge.source = Some(Source::silence());
    }
    plan
}

#[tokio::test(start_paused = true)]
async fn a_silent_recharge_block_pauses_the_music_until_the_next_focus_block() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    let rang = bells(&r);
    r.h.send(Command::Start(silent_recharge(2))).await.unwrap();
    let s = r.until(30 * 60, at_block(1)).await;
    assert!(!r.sim.is_playing());
    let view = s.core.session.as_ref().unwrap();
    assert_eq!((view.phases[1].source.name.as_str(), view.phases[1].kind), ("Silence", PhaseKind::Recharge));
    assert!(!view.locked);

    // Nothing plays, and the block ends on its time.
    for _ in 0..4 {
        r.secs(60).await;
        assert!(!r.sim.is_playing());
        assert_eq!(r.snap().core.notice, None);
    }
    let s = r.until(2 * 60, at_block(2)).await;
    assert!((phase_len(&s, 1) - 5 * MIN).abs() <= 50, "silence ran {} ms", phase_len(&s, 1));
    r.secs(2).await;
    assert!(r.sim.is_playing(), "the focus music is back");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));

    // A session that ends in silence ends on time, with the bell.
    let s = r.until(60 * 60, done).await;
    assert!((phase_len(&s, 3) - 5 * MIN).abs() <= 50);
    assert_eq!(r.sim.volume(), Some(70));
    assert_eq!(*rang.lock().unwrap(), [(ends(&s) + 200, false)]);
    let mut blocks = Vec::new();
    while let Ok(e) = events.try_recv() {
        if let EngineEvent::PhaseChanged { source_name, .. } = e {
            blocks.push(source_name);
        }
    }
    assert_eq!(blocks, ["focus", "Silence", "focus", "Silence"]);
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
    // Silence is nothing to play from the Spotify page.
    let play = Command::PlaySource { source: Source::silence(), order: None, track_uri: None };
    assert!(matches!(r.h.send(play).await, Err(EngineError::Invalid(_))));
}

#[tokio::test(start_paused = true)]
async fn music_started_by_hand_during_silence_is_ended_like_any_other() {
    let r = two_lists();
    r.h.send(Command::Start(silent_recharge(2))).await.unwrap();
    r.until(30 * 60, at_block(1)).await;
    r.secs(30).await;
    // Play is pressed in Spotify: what was paused goes on.
    r.sim.play(dialedin_core::spotify::PlayRequest::resume()).await.unwrap();
    r.secs(10).await;
    assert!(r.sim.is_playing(), "dialedin leaves it playing");
    let s = r.until(10 * 60, at_block(2)).await;
    assert!(in_window(phase_len(&s, 1), 5 * MIN), "the block ran {} ms", phase_len(&s, 1));
}

// ------------------------------------------------------------------
// Devices
// ------------------------------------------------------------------

const MAC: &str = "sim-mac";
const SPEAKER: &str = "sim-speaker";

fn play(list: &str) -> Command {
    Command::PlaySource { source: src(list, 30), order: None, track_uri: None }
}

/// The device the app shows the music on.
fn on(s: &Snapshot) -> Option<&str> {
    s.core.playback.as_ref().map(|p| p.device.id.as_str())
}

/// How many times Spotify was asked to move the music.
fn moves(r: &Rig) -> usize {
    r.sim.log().iter().filter(|l| l.starts_with("transfer")).count()
}

fn toasts(events: &mut tokio::sync::broadcast::Receiver<EngineEvent>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(e) = events.try_recv() {
        if let EngineEvent::Toast { message, .. } = e {
            out.push(message);
        }
    }
    out
}

#[tokio::test(start_paused = true)]
async fn music_moved_to_another_device_plays_on_there() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    let s = r.until(5, |s| on(s) == Some(SPEAKER) && s.core.moving_to.is_none()).await;
    assert_eq!(s.core.chosen_device.as_deref(), Some(SPEAKER));
    assert!(r.sim.is_playing());
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:focus"));
    // Picking the device the music is on asks Spotify for nothing.
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(12).await;
    assert_eq!(moves(&r), 1);
    assert_eq!(toasts(&mut events), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_move_spotify_loses_is_asked_for_a_second_time() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    // A device that woke up a moment ago takes the request and does nothing.
    r.sim.lose_moves(1);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(3).await;
    let s = r.snap();
    assert_eq!((on(&s), s.core.moving_to.as_deref()), (Some(MAC), Some(SPEAKER)), "on its way");
    r.until(10, |s| on(s) == Some(SPEAKER) && s.core.moving_to.is_none()).await;
    assert_eq!(moves(&r), 2);
    assert!(r.sim.is_playing());
    assert_eq!(toasts(&mut events), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_move_that_never_happens_is_reported_once() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    r.sim.lose_moves(9);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(60).await;
    let s = r.snap();
    assert_eq!((on(&s), s.core.moving_to.as_deref(), s.core.chosen_device.as_deref()), (Some(MAC), None, None));
    assert_eq!(moves(&r), 2, "asked twice and then left alone");
    assert!(r.sim.is_playing());
    assert_eq!(
        toasts(&mut events),
        ["Spotify did not move the music to Studio Monitor. It is still playing on This Mac."]
    );
}

#[tokio::test(start_paused = true)]
async fn a_device_picked_while_nothing_plays_gets_the_next_music() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.secs(1).await;
    // With nothing to move, Spotify can leave the device as it is.
    r.sim.lose_moves(1);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(20).await;
    let s = r.snap();
    assert_eq!(
        (on(&s), s.core.moving_to.as_deref(), s.core.chosen_device.as_deref()),
        (Some(MAC), None, Some(SPEAKER))
    );
    assert_eq!(moves(&r), 1, "nothing was playing, so nothing is asked twice");
    r.h.send(play("focus")).await.unwrap();
    r.until(5, |s| on(s) == Some(SPEAKER)).await;
    assert!(r.sim.is_playing());
    assert_eq!(toasts(&mut events), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn with_no_device_active_the_one_picked_plays_before_this_computer() {
    let r = two_lists();
    r.h.send(Command::Here(vec![Sim::COMPUTER.into()])).await.unwrap();
    r.sim.close_app();
    r.secs(20).await;
    assert_eq!(on(&r.snap()), None);
    r.sim.lose_moves(1);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.sim.open_app_in(0);
    r.secs(20).await;
    let s = r.snap();
    assert_eq!(s.core.here_device.as_deref(), Some(MAC));
    assert_eq!((on(&s), s.core.chosen_device.as_deref()), (None, Some(SPEAKER)));
    r.h.send(play("focus")).await.unwrap();
    r.until(5, |s| on(s) == Some(SPEAKER)).await;

    // Without a pick it is this computer.
    let r = two_lists();
    r.sim.close_app();
    r.secs(20).await;
    r.sim.open_app_in(0);
    r.h.send(play("focus")).await.unwrap();
    r.until(5, |s| on(s) == Some(MAC)).await;
}

#[tokio::test(start_paused = true)]
async fn music_moved_from_spotify_itself_ends_the_pick() {
    let r = two_lists();
    r.h.send(play("focus")).await.unwrap();
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.until(5, |s| on(s) == Some(SPEAKER) && s.core.chosen_device.as_deref() == Some(SPEAKER)).await;
    // The person moves it back in the Spotify app.
    r.sim.transfer(MAC, true).await.unwrap();
    let s = r.until(15, |s| on(s) == Some(MAC)).await;
    assert_eq!(s.core.chosen_device, None);
    r.h.send(Command::Pause).await.unwrap();
    r.h.send(Command::Resume).await.unwrap();
    r.secs(10).await;
    assert_eq!(r.sim.active_device().as_deref(), Some(MAC), "the music stays where the person put it");
    assert!(r.sim.is_playing());
}

#[tokio::test(start_paused = true)]
async fn music_waiting_for_a_device_starts_on_the_one_that_is_picked() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    // Spotify is closed when the recharge block begins.
    r.until(30 * 60, |_| r.elapsed() >= 24 * MIN + 20_000).await;
    r.sim.drop_devices();
    let s = r.until(60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    let began = s.core.session.as_ref().unwrap().phases[1].start_ms;
    assert!(!r.sim.is_playing());
    // It is opened again and picked in the device menu, before dialedin's
    // next try at starting the music on its own.
    r.sim.open_app_in(0);
    r.h.send(Command::Devices).await.unwrap();
    r.h.send(Command::Transfer(MAC.into())).await.unwrap();
    tokio::task::yield_now().await;
    assert!(r.clock.now_ms() < began + 5_000);
    assert!(r.sim.is_playing(), "the block's music starts as the device is picked");
    assert_eq!(r.sim.context_uri().as_deref(), Some("spotify:playlist:recharge"));
    assert_eq!(r.sim.active_device().as_deref(), Some(MAC));
}

#[tokio::test(start_paused = true)]
async fn a_fade_stays_with_the_device_it_began_on() {
    let r = two_lists();
    r.h.send(Command::Start(one_pomo(25, 10, 1, None))).await.unwrap();
    r.until(40 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.current == 1)).await;
    // The day is fading out on the Mac (70) when the music moves to the speaker (45).
    r.until(10 * 60, |_| r.sim.volume_of(MAC) < Some(60)).await;
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(5).await;
    assert_eq!(r.sim.volume_of(MAC), Some(70), "the Mac gets its volume back");
    let faded = r.sim.volume_of(SPEAKER);
    assert!(faded < Some(45) && faded >= Some(20), "the speaker fades from its own volume: {faded:?}");
    r.until(10 * 60, |s| s.core.session.as_ref().is_some_and(|x| x.status == SessionStatus::Done)).await;
    assert_eq!((r.sim.volume_of(MAC), r.sim.volume_of(SPEAKER)), (Some(70), Some(45)));
}

#[tokio::test(start_paused = true)]
async fn the_device_list_says_which_one_is_this_computer_and_is_read_on_request() {
    let r = two_lists();
    r.secs(1).await;
    assert_eq!(r.snap().core.here_device, None, "not known until the computer's name is");
    r.h.send(Command::Here(vec!["this-mac".into(), "Some Other Name".into()])).await.unwrap();
    r.secs(1).await;
    assert_eq!(r.snap().core.here_device.as_deref(), Some(MAC));

    // The device menu asks for the list while it is open.
    r.sim.close_app();
    r.h.send(Command::Devices).await.unwrap();
    tokio::task::yield_now().await;
    let ids = |s: &Snapshot| s.core.devices.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
    assert_eq!((ids(&r.snap()), r.snap().core.here_device.clone()), (vec![SPEAKER.to_string()], None));
    r.sim.open_app_in(0);
    r.h.send(Command::Devices).await.unwrap();
    tokio::task::yield_now().await;
    assert_eq!(ids(&r.snap()), [MAC, SPEAKER]);

    // A device Spotify keeps to itself is not asked for.
    r.sim.restrict(SPEAKER);
    r.h.send(Command::Devices).await.unwrap();
    let err = r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap_err();
    assert_eq!(err, EngineError::Invalid("Spotify does not let other apps play on Studio Monitor.".into()));
    assert_eq!(moves(&r), 0);
}

#[tokio::test(start_paused = true)]
async fn music_that_went_quiet_on_its_way_is_asked_for_again() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    // The device it played on stops, and the other one never starts.
    r.sim.lose_moves(1);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.sim.pause().await.unwrap();
    r.until(10, |s| on(s) == Some(SPEAKER) && s.core.moving_to.is_none()).await;
    assert!(r.sim.is_playing());
    assert_eq!(toasts(&mut events), Vec::<String>::new());

    // When the second request is lost as well, nothing is said to be playing.
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    r.sim.lose_moves(9);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.sim.pause().await.unwrap();
    r.secs(60).await;
    assert_eq!(moves(&r), 2);
    assert_eq!(toasts(&mut events), ["Spotify did not move the music to Studio Monitor."]);
}

#[tokio::test(start_paused = true)]
async fn a_pause_during_a_move_leaves_nothing_to_ask_for_again() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    r.sim.lose_moves(9);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(1).await;
    r.h.send(Command::Pause).await.unwrap();
    r.secs(30).await;
    let s = r.snap();
    assert_eq!(
        (on(&s), s.core.moving_to.as_deref(), s.core.chosen_device.as_deref()),
        (Some(MAC), None, Some(SPEAKER))
    );
    assert_eq!(moves(&r), 1);
    assert_eq!(toasts(&mut events), Vec::<String>::new());
    // The speaker is still the device picked: play starts there.
    r.h.send(Command::Resume).await.unwrap();
    r.until(5, |s| on(s) == Some(SPEAKER)).await;
    assert!(r.sim.is_playing());
}

#[tokio::test(start_paused = true)]
async fn picking_the_device_the_music_is_still_on_calls_a_move_back() {
    let r = two_lists();
    let mut events = r.h.subscribe();
    r.h.send(play("focus")).await.unwrap();
    r.secs(2).await;
    r.sim.lose_moves(1);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(1).await;
    r.h.send(Command::Transfer(MAC.into())).await.unwrap();
    r.secs(30).await;
    let s = r.snap();
    assert_eq!((on(&s), s.core.moving_to.as_deref(), s.core.chosen_device.as_deref()), (Some(MAC), None, Some(MAC)));
    let asked: Vec<String> = r.sim.log().into_iter().filter(|l| l.starts_with("transfer")).collect();
    assert_eq!(asked, ["transfer sim-speaker", "transfer sim-mac"]);
    assert!(r.sim.is_playing());
    assert_eq!(toasts(&mut events), Vec::<String>::new());
}

fn playing_now(s: &Snapshot) -> bool {
    s.core.playback.as_ref().is_some_and(|p| p.is_playing)
}

/// The speaker is picked while nothing plays, so the music is still on the Mac.
async fn speaker_picked(r: &Rig) {
    r.secs(1).await;
    r.sim.lose_moves(1);
    r.h.send(Command::Transfer(SPEAKER.into())).await.unwrap();
    r.secs(10).await;
    let s = r.snap();
    assert_eq!((on(&s), s.core.chosen_device.as_deref()), (Some(MAC), Some(SPEAKER)));
}

#[tokio::test(start_paused = true)]
async fn a_picked_device_that_is_gone_gives_way_to_the_one_spotify_is_on() {
    // Switched off, and no longer in the list.
    let r = two_lists();
    speaker_picked(&r).await;
    r.sim.unplug(SPEAKER);
    r.h.send(play("focus")).await.unwrap();
    let s = r.until(5, |s| on(s) == Some(MAC) && playing_now(s)).await;
    assert_eq!(s.core.chosen_device, None);
    assert!(r.sim.is_playing());

    // In the list, and "not found" when it is asked to play.
    let r = two_lists();
    speaker_picked(&r).await;
    r.sim.jam(SPEAKER, SpotifyError::NoDevice);
    r.h.send(play("focus")).await.unwrap();
    let s = r.until(5, |s| on(s) == Some(MAC) && playing_now(s)).await;
    assert_eq!(s.core.chosen_device, None);
    assert!(r.sim.is_playing());
}

#[tokio::test(start_paused = true)]
async fn a_picked_device_that_will_not_play_gets_one_try() {
    let r = two_lists();
    speaker_picked(&r).await;
    r.sim.jam(SPEAKER, SpotifyError::Api { status: 502, message: "Bad gateway.".into() });
    assert!(r.h.send(play("focus")).await.is_err());
    r.secs(1).await;
    assert_eq!(r.snap().core.chosen_device, None);
    // The next try plays where Spotify is.
    r.h.send(play("focus")).await.unwrap();
    r.until(5, |s| on(s) == Some(MAC) && playing_now(s)).await;
    assert!(r.sim.is_playing());

    // An outage says nothing about the device: it stays picked.
    let r = two_lists();
    speaker_picked(&r).await;
    r.sim.fail_next(1);
    assert!(r.h.send(play("focus")).await.is_err());
    r.h.send(play("focus")).await.unwrap();
    r.until(5, |s| on(s) == Some(SPEAKER)).await;
    assert!(r.sim.is_playing());
}

// ------------------------------------------------------------------
// The end of a session, through an outage
// ------------------------------------------------------------------

/// A session run to 300 ms before its end, where the next `fails` calls to
/// Spotify fail. Gives the bells and the toasts from then on.
async fn end_in_an_outage(fails: u32) -> (Rig, Arc<Mutex<Vec<(i64, bool)>>>, Vec<String>) {
    let r = two_lists();
    let rang = bells(&r);
    r.h.send(Command::Start(one_pomo(25, 5, 1, None))).await.unwrap();
    r.until(40 * 60, at_block(1)).await;
    let end = ends(&r.snap());
    while r.clock.now_ms() < end - 300 {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let mut events = r.h.subscribe();
    r.sim.fail_next(fails);
    r.secs(60).await;
    let said = toasts(&mut events);
    (r, rang, said)
}

async fn music_stops_before_the_bell_through(fails: u32) {
    let (r, rang, said) = end_in_an_outage(fails).await;
    assert!(done(&r.snap()));
    assert!(!r.sim.is_playing(), "the music stopped");
    assert_eq!(r.sim.volume(), Some(70), "the volume came back");
    let rang = rang.lock().unwrap();
    assert_eq!(rang.len(), 1);
    assert!(!rang[0].1, "the bell rang into silence");
    assert!(said.is_empty(), "{said:?}");
}

#[tokio::test(start_paused = true)]
async fn one_failed_call_as_the_session_ends_still_stops_the_music() {
    music_stops_before_the_bell_through(1).await;
}

#[tokio::test(start_paused = true)]
async fn two_failed_calls_as_the_session_ends_still_stop_the_music() {
    music_stops_before_the_bell_through(2).await;
}

#[tokio::test(start_paused = true)]
async fn music_that_cannot_be_stopped_at_the_end_is_said() {
    // Three tries at the pause and three at the volume, all failing.
    let (r, rang, said) = end_in_an_outage(6).await;
    assert!(done(&r.snap()));
    assert_eq!(rang.lock().unwrap().len(), 1);
    assert_eq!(said, ["Spotify did not pause the music."]);
}

// ------------------------------------------------------------------
// Liked Songs
// ------------------------------------------------------------------

/// The demo library, which has Liked Songs.
fn demo() -> Rig {
    let clock = Clock::virtual_at(T0, 1.0);
    let sim = Arc::new(Sim::new(clock.clone(), 7));
    let h = engine::spawn(sim.clone(), clock.clone(), Settings::default());
    Rig { sim, h, clock }
}

fn play_liked(uri: Option<&str>) -> Command {
    Command::PlaySource { source: Source::liked(None), order: Some(PlayOrder::InOrder), track_uri: uri.map(Into::into) }
}

/// How many songs were in the last list handed to Spotify.
fn last_list(r: &Rig) -> usize {
    r.sim.log().iter().rev().find_map(|l| l.strip_prefix("play uris[")?.strip_suffix(']')?.parse().ok()).unwrap()
}

async fn liked_uris(r: &Rig) -> Vec<String> {
    let mut all = Vec::new();
    loop {
        let p = r.sim.liked_tracks(all.len() as u32).await.unwrap();
        if p.items.is_empty() {
            return all;
        }
        all.extend(p.items.into_iter().map(|t| t.uri));
    }
}

#[tokio::test(start_paused = true)]
async fn a_song_liked_while_the_app_runs_plays_when_clicked_and_in_the_next_session() {
    let r = demo();
    let liked = liked_uris(&r).await;
    r.h.send(play_liked(Some(&liked[2]))).await.unwrap();
    assert_eq!(r.sim.current_uri().as_deref(), Some(liked[2].as_str()));
    let known = last_list(&r);

    // A song liked after the app read Liked Songs.
    let id = &r.sim.my_playlists(0).await.unwrap().items[0].id;
    let tracks = r.sim.playlist_tracks(id, 0).await.unwrap().items;
    let new = tracks.into_iter().map(|t| t.uri).find(|u| !liked.contains(u)).unwrap();
    r.sim.like(&new);
    r.h.send(play_liked(Some(&new))).await.unwrap();
    assert_eq!(r.sim.current_uri().as_deref(), Some(new.as_str()), "the song clicked plays");

    // A new session reads Liked Songs again.
    let liked_side = Side { secs: 25 * 60, source: Some(Source::liked(None)), order: PlayOrder::InOrder };
    let p = Pomo {
        id: "x".into(),
        name: "x".into(),
        description: String::new(),
        focus: liked_side.clone(),
        recharge: liked_side,
    };
    r.h.send(Command::Start(SessionPlan { pomos: vec![p], finish_at_ms: None })).await.unwrap();
    assert_eq!(last_list(&r), known + 1);
}

#[tokio::test(start_paused = true)]
async fn a_local_file_in_liked_songs_loads_no_song_twice() {
    let r = demo();
    let songs = liked_uris(&r).await.len();
    assert!((51..200).contains(&songs), "more than one page, less than one list: {songs}");
    r.sim.like("spotify:local:Someone:Something:Song:180");
    r.h.send(play_liked(None)).await.unwrap();
    assert_eq!(last_list(&r), songs);
}
