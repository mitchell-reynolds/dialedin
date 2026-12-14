//! How a block ends.
//!
//! Split never chops a song at an arbitrary second just because a timer fired.
//! Each block has a target end `T` and a tolerance window around it:
//!
//! ```text
//!            early                 late
//!   ----------[=========T==================]---------->
//!           T - early                    T + late
//! ```
//!
//! The engine lets Spotify play the playlist natively and only decides where to
//! *land*: at the end of the current song, at the end of the next one, or at
//! the end of a hand-picked "landing track" that it queues so a song boundary
//! falls inside the window. If no boundary can fall inside the window (a
//! 12-minute ambient piece, say) the block fades out and cuts at `T`.
//!
//! Everything in this module is pure so it can be tested exhaustively.

use serde::{Deserialize, Serialize};

/// Tolerance rules, as fractions of the block length with caps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub early_frac: f64,
    pub early_cap_ms: i64,
    pub late_frac: f64,
    pub late_min_ms: i64,
    pub late_cap_ms: i64,
}

impl Default for Tolerance {
    /// Early: 5% of the block, at most 2.5 min. Late: 10%, at least 45 s, at
    /// most 5 min. A 45-minute block may end between 42:45 and 49:30; a
    /// 25-minute block between 23:45 and 27:30.
    fn default() -> Self {
        Tolerance {
            early_frac: 0.05,
            early_cap_ms: 150_000,
            late_frac: 0.10,
            late_min_ms: 45_000,
            late_cap_ms: 300_000,
        }
    }
}

/// The window for one block, in millis before and after the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub early_ms: i64,
    pub late_ms: i64,
}

impl Tolerance {
    pub fn window(&self, block_ms: i64) -> Window {
        let block = block_ms.max(0) as f64;
        let early = ((block * self.early_frac) as i64).min(self.early_cap_ms);
        let late = ((block * self.late_frac) as i64)
            .max(self.late_min_ms)
            .min(self.late_cap_ms);
        Window { early_ms: early, late_ms: late }
    }
}

/// A track that could be played: only its identity and length matter here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cand {
    pub uri: String,
    pub duration_ms: i64,
}

#[derive(Clone, Debug)]
pub struct LandingInput<'a> {
    pub now_ms: i64,
    /// Target end of the block (`T`).
    pub target_ms: i64,
    pub window: Window,
    /// When the song that is playing now will end, if something is playing.
    pub cur_end_ms: Option<i64>,
    /// The track Spotify will play next on its own.
    pub next: Option<&'a Cand>,
    /// A landing track we already queued that has not started yet.
    pub pending: Option<&'a Cand>,
    /// Other tracks we could queue as a landing track.
    pub pool: &'a [Cand],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LandingPlan {
    /// Keep playing. No boundary can be chosen yet.
    Continue,
    /// The next track ends inside the window; nothing to do until it starts.
    AfterNext { at_ms: i64 },
    /// Switch when the current track ends.
    AtTrackEnd { at_ms: i64 },
    /// Queue `cand` so it plays next; the block ends when it does.
    Queue { cand: Cand, at_ms: i64 },
    /// The current track runs past the window: fade and cut at this time.
    Cut { at_ms: i64 },
}

impl LandingPlan {
    /// The moment the block is expected to end under this plan, if known.
    pub fn at_ms(&self) -> Option<i64> {
        match self {
            LandingPlan::Continue => None,
            LandingPlan::AfterNext { at_ms }
            | LandingPlan::AtTrackEnd { at_ms }
            | LandingPlan::Queue { at_ms, .. }
            | LandingPlan::Cut { at_ms } => Some(*at_ms),
        }
    }
}

/// Cost of landing at `at`. Running over is cheap, ending early costs double:
/// people forgive "one more song" more easily than a block that ends short.
pub fn cost(at_ms: i64, target_ms: i64) -> i64 {
    if at_ms >= target_ms {
        at_ms - target_ms
    } else {
        2 * (target_ms - at_ms)
    }
}

/// Decide how the current block should end, given what is playing now.
pub fn decide(input: &LandingInput) -> LandingPlan {
    let t = input.target_ms;
    let lo = t - input.window.early_ms;
    let hi = t + input.window.late_ms;

    let Some(cur_end) = input.cur_end_ms else {
        // Nothing is playing (or we cannot tell). End on time.
        return if input.now_ms >= t {
            LandingPlan::Cut { at_ms: input.now_ms }
        } else {
            LandingPlan::Continue
        };
    };

    if cur_end > hi {
        // This song cannot finish inside the window.
        return LandingPlan::Cut { at_ms: t.max(input.now_ms) };
    }

    let in_window = |at: i64| at >= lo && at <= hi;

    // Option 0: end with the current song.
    let c0 = in_window(cur_end).then(|| cost(cur_end, t));

    // Option 1: end with whatever plays next anyway. A queued landing track
    // plays before Spotify's own next track.
    let upcoming = input.pending.or(input.next);
    let l1 = upcoming.map(|n| cur_end + n.duration_ms).filter(|at| in_window(*at));
    let c1 = l1.map(|at| cost(at, t));

    // Option 2: queue a better landing track. Only if we have not queued one.
    let best_pool = if input.pending.is_none() {
        input
            .pool
            .iter()
            .filter(|c| c.duration_ms > 0)
            .map(|c| (cur_end + c.duration_ms, c))
            .filter(|(at, _)| in_window(*at))
            .min_by_key(|(at, c)| (cost(*at, t), c.duration_ms))
    } else {
        None
    };
    let c2 = best_pool.as_ref().map(|(at, _)| cost(*at, t));

    // Prefer the option that needs the least intervention on ties.
    let mut best: Option<(i64, u8)> = None;
    for (c, rank) in [(c0, 0u8), (c1, 1), (c2, 2)] {
        if let Some(c) = c {
            if best.is_none_or(|(bc, _)| c < bc) {
                best = Some((c, rank));
            }
        }
    }

    match best {
        Some((_, 0)) => LandingPlan::AtTrackEnd { at_ms: cur_end },
        Some((_, 1)) => LandingPlan::AfterNext { at_ms: l1.unwrap() },
        Some((_, 2)) => {
            let (at, cand) = best_pool.unwrap();
            LandingPlan::Queue { cand: cand.clone(), at_ms: at }
        }
        _ => LandingPlan::Continue,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn c(uri: &str, secs: i64) -> Cand {
        Cand { uri: uri.into(), duration_ms: secs * 1000 }
    }

    fn input<'a>(
        target: i64,
        block: i64,
        cur_end: Option<i64>,
        next: Option<&'a Cand>,
        pending: Option<&'a Cand>,
        pool: &'a [Cand],
    ) -> LandingInput<'a> {
        LandingInput {
            now_ms: 0,
            target_ms: target,
            window: Tolerance::default().window(block),
            cur_end_ms: cur_end,
            next,
            pending,
            pool,
        }
    }

    #[test]
    fn windows_match_the_spec() {
        let tol = Tolerance::default();
        // 45 min: up to 2:15 early (43:00 is fine), up to 4:30 late (48:00 is fine).
        let w = tol.window(45 * MIN);
        assert_eq!(w, Window { early_ms: 135_000, late_ms: 270_000 });
        // 25 min: 23:00 is NOT fine (only 1:15 early allowed).
        let w = tol.window(25 * MIN);
        assert_eq!(w.early_ms, 75_000);
        assert!(2 * MIN > w.early_ms);
        // 5 min rest: late tolerance has a 45 s floor.
        let w = tol.window(5 * MIN);
        assert_eq!(w, Window { early_ms: 15_000, late_ms: 45_000 });
        // 90 min: caps apply.
        let w = tol.window(90 * MIN);
        assert_eq!(w, Window { early_ms: 150_000, late_ms: 300_000 });
    }

    #[test]
    fn ends_with_current_song_when_it_lands_just_over() {
        let t = 45 * MIN;
        let p = decide(&input(t, t, Some(t + 40_000), None, None, &[]));
        assert_eq!(p, LandingPlan::AtTrackEnd { at_ms: t + 40_000 });
    }

    #[test]
    fn long_song_past_the_window_is_cut_at_target() {
        let t = 25 * MIN;
        let p = decide(&input(t, t, Some(t + 6 * MIN), None, None, &[]));
        assert_eq!(p, LandingPlan::Cut { at_ms: t });
    }

    #[test]
    fn far_from_the_end_just_continues() {
        let t = 45 * MIN;
        let next = c("n", 200);
        let pool = [c("a", 180), c("b", 240)];
        let p = decide(&input(t, t, Some(10 * MIN), Some(&next), None, &pool));
        assert_eq!(p, LandingPlan::Continue);
    }

    #[test]
    fn natural_next_song_is_kept_when_it_fits() {
        let t = 45 * MIN;
        // Current song ends 3:10 before target, next is 3:30 long: lands 20 s over.
        let cur_end = t - 190_000;
        let next = c("n", 210);
        let pool = [c("a", 400)];
        let p = decide(&input(t, t, Some(cur_end), Some(&next), None, &pool));
        assert_eq!(p, LandingPlan::AfterNext { at_ms: t + 20_000 });
    }

    #[test]
    fn queues_a_landing_track_when_next_would_overshoot() {
        let t = 25 * MIN;
        // 3:00 left after this song; Spotify's next is 7 minutes (overshoots).
        let cur_end = t - 180_000;
        let next = c("long", 420);
        let pool = [c("short", 120), c("fit", 195), c("big", 300)];
        let p = decide(&input(t, t, Some(cur_end), Some(&next), None, &pool));
        assert_eq!(
            p,
            LandingPlan::Queue { cand: c("fit", 195), at_ms: t + 15_000 }
        );
    }

    #[test]
    fn prefers_slightly_over_to_slightly_under() {
        let t = 45 * MIN;
        let cur_end = t - 200_000;
        // 190 s lands 10 s early (cost 20), 215 s lands 15 s late (cost 15).
        let pool = [c("under", 190), c("over", 215)];
        let p = decide(&input(t, t, Some(cur_end), None, None, &pool));
        assert_eq!(p, LandingPlan::Queue { cand: c("over", 215), at_ms: t + 15_000 });
    }

    #[test]
    fn ending_a_little_early_beats_running_far_over() {
        let t = 45 * MIN;
        // Current song ends 30 s early (cost 60). One more song would land
        // 3:00 late (cost 180). End now.
        let cur_end = t - 30_000;
        let next = c("n", 210);
        let p = decide(&input(t, t, Some(cur_end), Some(&next), None, &[]));
        assert_eq!(p, LandingPlan::AtTrackEnd { at_ms: cur_end });
    }

    #[test]
    fn two_minutes_early_on_45_is_ok_but_not_on_25() {
        // 45-minute block: a song ending at 43:00 may end the block.
        let t = 45 * MIN;
        let p = decide(&input(t, t, Some(43 * MIN), None, None, &[]));
        assert_eq!(p, LandingPlan::AtTrackEnd { at_ms: 43 * MIN });
        // 25-minute block: a song ending at 23:00 may not.
        let t = 25 * MIN;
        let p = decide(&input(t, t, Some(23 * MIN), None, None, &[]));
        assert_eq!(p, LandingPlan::Continue);
    }

    #[test]
    fn pending_landing_track_is_not_replaced() {
        let t = 25 * MIN;
        let cur_end = t - 180_000;
        let pending = c("queued", 200);
        let next = c("native", 420);
        let pool = [c("better", 181)];
        let p = decide(&input(t, t, Some(cur_end), Some(&next), Some(&pending), &pool));
        assert_eq!(p, LandingPlan::AfterNext { at_ms: t + 20_000 });
    }

    #[test]
    fn nothing_playing_ends_on_time() {
        let t = 10 * MIN;
        let mut i = input(t, t, None, None, None, &[]);
        assert_eq!(decide(&i), LandingPlan::Continue);
        i.now_ms = t + 1;
        assert_eq!(decide(&i), LandingPlan::Cut { at_ms: t + 1 });
    }

    #[test]
    fn every_plan_lands_inside_the_window_or_cuts_at_target() {
        // Sweep a grid of situations and check the invariant.
        let tol = Tolerance::default();
        for block_min in [5, 15, 25, 45, 90] {
            let t = block_min * MIN;
            let w = tol.window(t);
            let pool: Vec<Cand> = (0..12).map(|i| c(&format!("p{i}"), 95 + i * 37)).collect();
            for cur_end in (t - 12 * MIN..t + 8 * MIN).step_by(7_000) {
                for next_secs in [60, 150, 215, 300, 480, 900] {
                    let next = c("next", next_secs);
                    let p = decide(&LandingInput {
                        now_ms: cur_end - 30_000,
                        target_ms: t,
                        window: w,
                        cur_end_ms: Some(cur_end),
                        next: Some(&next),
                        pending: None,
                        pool: &pool,
                    });
                    match p {
                        LandingPlan::Cut { at_ms } => {
                            assert!(cur_end > t + w.late_ms);
                            assert!(at_ms >= t);
                        }
                        LandingPlan::Continue => assert!(cur_end < t - w.early_ms),
                        other => {
                            let at = other.at_ms().unwrap();
                            assert!(at >= t - w.early_ms && at <= t + w.late_ms, "{other:?}");
                        }
                    }
                }
            }
        }
    }
}
