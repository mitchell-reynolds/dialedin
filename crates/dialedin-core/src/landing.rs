//! How a block ends.
//!
//! dialedin does not chop a song at an arbitrary second just because a timer
//! fired. Each block has a target end `T` and a tolerance window around it:
//!
//! ```text
//!            early                 late
//!   ----------[=========T==================]---------->
//!           T - early                    T + late
//! ```
//!
//! The Spotify app says which song is playing and how far along it is, and
//! nothing about the songs after it. So the rule looks at one song at a time:
//! when the song that is playing ends inside the window, the block ends with
//! it. When it ends before the window opens, another song follows and the
//! question is asked again. When it runs across the whole window (a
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
        let late = ((block * self.late_frac) as i64).max(self.late_min_ms).min(self.late_cap_ms);
        Window { early_ms: early, late_ms: late }
    }
}

/// How the running block ends, as far as it can be told now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Too early to say: the song that is playing ends before the window opens.
    Open,
    /// When the song that is playing ends.
    Boundary { at_ms: i64 },
    /// In the middle of a song, with a short fade.
    Cut { at_ms: i64 },
}

impl Ending {
    /// The moment the block is expected to end, if known.
    pub fn at_ms(&self) -> Option<i64> {
        match self {
            Ending::Open => None,
            Ending::Boundary { at_ms } | Ending::Cut { at_ms } => Some(*at_ms),
        }
    }
}

/// Decide how the running block ends.
///
/// `target_ms` is the block's target end `T`, and `cur_end_ms` is when the
/// song that is playing will end, if one is playing.
pub fn decide(now_ms: i64, target_ms: i64, window: Window, cur_end_ms: Option<i64>) -> Ending {
    let lo = target_ms - window.early_ms;
    let hi = target_ms + window.late_ms;
    // A song that has ended already says nothing about the one after it.
    match cur_end_ms.filter(|end| *end >= now_ms) {
        // Nothing is playing (or we cannot tell). End on time.
        None if now_ms >= target_ms => Ending::Cut { at_ms: now_ms },
        None => Ending::Open,
        // This song cannot finish inside the window.
        Some(end) if end > hi => Ending::Cut { at_ms: target_ms.max(now_ms) },
        Some(end) if end >= lo => Ending::Boundary { at_ms: end },
        Some(_) => Ending::Open,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    /// A block of `block` ms that started at 0, 30 s before the song that is
    /// playing ends at `cur_end`.
    fn at(block: i64, cur_end: i64) -> Ending {
        decide((cur_end - 30_000).max(0), block, Tolerance::default().window(block), Some(cur_end))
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
        // 5 min recharge: late tolerance has a 45 s floor.
        let w = tol.window(5 * MIN);
        assert_eq!(w, Window { early_ms: 15_000, late_ms: 45_000 });
        // 90 min: caps apply.
        let w = tol.window(90 * MIN);
        assert_eq!(w, Window { early_ms: 150_000, late_ms: 300_000 });
    }

    #[test]
    fn ends_with_the_song_when_it_lands_inside_the_window() {
        let t = 45 * MIN;
        assert_eq!(at(t, t + 40_000), Ending::Boundary { at_ms: t + 40_000 });
        assert_eq!(at(t, t - 30_000), Ending::Boundary { at_ms: t - 30_000 });
        // Both edges of the window count as inside.
        assert_eq!(at(t, t - 135_000), Ending::Boundary { at_ms: t - 135_000 });
        assert_eq!(at(t, t + 270_000), Ending::Boundary { at_ms: t + 270_000 });
    }

    #[test]
    fn a_song_that_ends_before_the_window_opens_is_followed_by_another() {
        let t = 45 * MIN;
        assert_eq!(at(t, 10 * MIN), Ending::Open);
        assert_eq!(at(t, t - 135_001), Ending::Open);
    }

    #[test]
    fn a_long_song_past_the_window_is_cut_at_the_target() {
        let t = 25 * MIN;
        let w = Tolerance::default().window(t);
        assert_eq!(decide(t - 3 * MIN, t, w, Some(t + 6 * MIN)), Ending::Cut { at_ms: t });
        // One millisecond past the window is past the window.
        assert_eq!(decide(t - MIN, t, w, Some(t + 150_001)), Ending::Cut { at_ms: t });
        assert_eq!(decide(t - MIN, t, w, Some(t + 150_000)), Ending::Boundary { at_ms: t + 150_000 });
        // Found out late, it is cut right away.
        assert_eq!(decide(t + 20_000, t, w, Some(t + 6 * MIN)), Ending::Cut { at_ms: t + 20_000 });
    }

    #[test]
    fn two_minutes_early_on_45_is_ok_but_not_on_25() {
        // 45-minute block: a song ending at 43:00 may end the block.
        assert_eq!(at(45 * MIN, 43 * MIN), Ending::Boundary { at_ms: 43 * MIN });
        // 25-minute block: a song ending at 23:00 may not.
        assert_eq!(at(25 * MIN, 23 * MIN), Ending::Open);
    }

    #[test]
    fn nothing_playing_ends_on_time() {
        let t = 10 * MIN;
        let w = Tolerance::default().window(t);
        assert_eq!(decide(0, t, w, None), Ending::Open);
        assert_eq!(decide(t - 1, t, w, None), Ending::Open);
        assert_eq!(decide(t + 1, t, w, None), Ending::Cut { at_ms: t + 1 });
        // A song that was read a while ago and has ended since is no song.
        assert_eq!(decide(t - 60_000, t, w, Some(t - 90_000)), Ending::Open);
        assert_eq!(decide(t + 1, t, w, Some(t - 90_000)), Ending::Cut { at_ms: t + 1 });
    }

    #[test]
    fn every_ending_is_inside_the_window_or_a_cut_at_the_target() {
        let tol = Tolerance::default();
        for block_min in [5, 15, 25, 45, 90] {
            let t = block_min * MIN;
            let w = tol.window(t);
            let (lo, hi) = (t - w.early_ms, t + w.late_ms);
            for cur_end in (t - 12 * MIN..t + 8 * MIN).step_by(7_000) {
                let now = cur_end - 30_000;
                match decide(now, t, w, Some(cur_end)) {
                    Ending::Cut { at_ms } => {
                        assert!(cur_end > hi);
                        assert_eq!(at_ms, t.max(now));
                    }
                    Ending::Open => assert!(cur_end < lo),
                    Ending::Boundary { at_ms } => {
                        assert!(at_ms >= lo && at_ms <= hi);
                        assert_eq!(at_ms, cur_end);
                    }
                }
            }
        }
    }
}
