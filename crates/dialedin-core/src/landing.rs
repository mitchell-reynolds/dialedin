//! How a block ends.
//!
//! dialedin never chops a song at an arbitrary second just because a timer fired.
//! Each block has a target end `T` and a tolerance window around it:
//!
//! ```text
//!            early                 late
//!   ----------[=========T==================]---------->
//!           T - early                    T + late
//! ```
//!
//! Spotify plays the playlist; the engine looks at the song that is playing and
//! the next five, and finds the song boundary inside the window that is closest
//! to `T`. When the songs do not land there in the order they have, the ones
//! after the next song are rearranged until they do (`fit`). The next song is
//! never touched: whoever presses Next hears the song they were shown. If no
//! boundary can fall inside the window (a 12-minute ambient piece, say) the
//! block fades out and cuts at `T`.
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

/// A track that could be played: only its identity and length matter here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cand {
    pub uri: String,
    pub duration_ms: i64,
}

/// How many upcoming songs the app shows. Only these are ever rearranged.
pub const VIEW: usize = 5;

/// Songs past the view are looked at only this far when the view cannot land.
const BENCH: usize = 20;

/// How the running block ends, as far as it can be told now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Too early to say: the end is further away than the songs in view.
    Open,
    /// When a song ends: the one that is playing (`after` 0), or the
    /// `after`-th of the upcoming ones.
    Boundary { after: usize, at_ms: i64 },
    /// In the middle of a song, with a short fade.
    Cut { at_ms: i64 },
}

impl Ending {
    /// The moment the block is expected to end, if known.
    pub fn at_ms(&self) -> Option<i64> {
        match self {
            Ending::Open => None,
            Ending::Boundary { at_ms, .. } | Ending::Cut { at_ms } => Some(*at_ms),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FitInput<'a> {
    pub now_ms: i64,
    /// Target end of the block (`T`).
    pub target_ms: i64,
    pub window: Window,
    /// When the song that is playing now will end, if something is playing.
    pub cur_end_ms: Option<i64>,
    /// The upcoming songs, in the order they would play as things stand.
    pub next: &'a [Cand],
    /// How many of them, from the front, have to stay where they are.
    pub pinned: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    /// `next` in the order it should play: indexes into it, each exactly once.
    pub order: Vec<usize>,
    pub ending: Ending,
}

/// Cost of landing at `at`. Running over is cheap, ending early costs double:
/// people forgive "one more song" more easily than a block that ends short.
pub fn cost(at_ms: i64, target_ms: i64) -> i64 {
    if at_ms >= target_ms { at_ms - target_ms } else { 2 * (target_ms - at_ms) }
}

/// Decide how the running block ends, and in which order the upcoming songs
/// should play for that.
///
/// The order is left alone whenever it already works: while the end is more
/// than a view of songs away, and while some song in view ends inside the
/// window. Otherwise a song in view runs across the whole window. One that is
/// too long to finish in this block wherever it is put goes to the back of the
/// list. One that would fit elsewhere stays, and the songs that may move are
/// rearranged so that a few of them, played first, end inside the window.
pub fn fit(input: &FitInput) -> Fit {
    let t = input.target_ms;
    let lo = t - input.window.early_ms;
    let hi = t + input.window.late_ms;
    let n = input.next.len();
    let as_it_is = |ending| Fit { order: (0..n).collect(), ending };

    let Some(cur_end) = input.cur_end_ms else {
        // Nothing is playing (or we cannot tell). End on time.
        return as_it_is(if input.now_ms >= t { Ending::Cut { at_ms: input.now_ms } } else { Ending::Open });
    };
    if cur_end > hi {
        // This song cannot finish inside the window.
        return as_it_is(Ending::Cut { at_ms: t.max(input.now_ms) });
    }

    let len = |i: usize| input.next[i].duration_ms.max(0);
    let pinned = input.pinned.min(n);
    // When the last song that cannot move ends.
    let base = cur_end + (0..pinned).map(len).sum::<i64>();
    // The songs that may move, in the order they have now, and the ones found
    // too long for what is left of the block.
    let mut free: Vec<usize> = (pinned..n).collect();
    let mut too_long: Vec<usize> = Vec::new();

    let ending = loop {
        // Walk the song boundaries of the view.
        let mut at = cur_end;
        let mut best = (at >= lo).then_some((0, at));
        let mut crossing = None;
        for (k, i) in (0..pinned).chain(free.iter().copied()).take(VIEW).enumerate() {
            at += len(i);
            if at > hi {
                crossing = Some(k);
                break;
            }
            if at >= lo && best.is_none_or(|(_, b)| cost(at, t) < cost(b, t)) {
                best = Some((k + 1, at));
            }
        }
        if let Some((after, at_ms)) = best {
            break Ending::Boundary { after, at_ms };
        }
        // Every song in view ends before the window opens: not close yet.
        let Some(k) = crossing else { break Ending::Open };
        // A song that cannot move: it is cut when its turn comes, unless the
        // person skips it first.
        if k < pinned {
            break Ending::Open;
        }
        let at_free = k - pinned;
        if base + len(free[at_free]) > hi {
            too_long.push(free.remove(at_free));
            continue;
        }
        let lens: Vec<i64> = free.iter().take(BENCH).map(|&i| len(i)).collect();
        let slots = VIEW.saturating_sub(pinned);
        let Some(first) = Search::run(&lens, slots, lo - base, hi - base, t - base) else {
            break Ending::Open;
        };
        let sum: i64 = first.iter().map(|&p| lens[p]).sum();
        let rest: Vec<usize> = (0..free.len()).filter(|p| !first.contains(p)).collect();
        let after = pinned + first.len();
        free = first.into_iter().chain(rest).map(|p| free[p]).collect();
        break Ending::Boundary { after, at_ms: base + sum };
    };
    Fit { order: (0..pinned).chain(free).chain(too_long).collect(), ending }
}

/// The search for the songs to play first: a handful of the songs that may
/// move whose lengths add up to something inside the window.
struct Search<'a> {
    lens: &'a [i64],
    /// How many songs may be picked: the places in view that may change.
    slots: usize,
    /// The sum has to fall between these two; `target` is the ideal.
    lo: i64,
    hi: i64,
    target: i64,
    best: Option<(Rank, Vec<usize>)>,
}

/// Lower is better: songs brought in from outside the view, then distance
/// from the target, then how many places in view change.
type Rank = (usize, i64, usize);

impl Search<'_> {
    /// Positions in `lens`, ascending, of the best pick, if any pick lands.
    fn run(lens: &[i64], slots: usize, lo: i64, hi: i64, target: i64) -> Option<Vec<usize>> {
        let mut search = Search { lens, slots, lo, hi, target, best: None };
        search.extend(&mut Vec::new(), 0, 0);
        search.best.map(|(_, pick)| pick)
    }

    fn extend(&mut self, pick: &mut Vec<usize>, from: usize, sum: i64) {
        if !pick.is_empty() && sum >= self.lo {
            let rank = self.rank(pick, sum);
            if self.best.as_ref().is_none_or(|(best, _)| rank < *best) {
                self.best = Some((rank, pick.clone()));
            }
        }
        if pick.len() == self.slots {
            return;
        }
        for p in from..self.lens.len() {
            let sum = sum + self.lens[p];
            if sum <= self.hi {
                pick.push(p);
                self.extend(pick, p + 1, sum);
                pick.pop();
            }
        }
    }

    fn rank(&self, pick: &[usize], sum: i64) -> Rank {
        let outside = pick.iter().filter(|&&p| p >= self.slots).count();
        // The order this pick gives: the picked songs, then the others.
        let others = (0..self.lens.len()).filter(|p| !pick.contains(p));
        let moved = pick.iter().copied().chain(others).take(self.slots).enumerate().filter(|(to, p)| to != p).count();
        (outside, cost(sum, self.target), moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn songs(secs: &[i64]) -> Vec<Cand> {
        secs.iter().enumerate().map(|(i, s)| Cand { uri: format!("s{i}"), duration_ms: s * 1000 }).collect()
    }

    /// A block of `block` ms that started at 0, with the current song ending at `cur_end`.
    fn at<'a>(block: i64, cur_end: i64, next: &'a [Cand], pinned: usize) -> FitInput<'a> {
        FitInput {
            now_ms: (cur_end - 30_000).max(0),
            target_ms: block,
            window: Tolerance::default().window(block),
            cur_end_ms: Some(cur_end),
            next,
            pinned,
        }
    }

    fn untouched(f: &Fit) -> bool {
        f.order.iter().copied().eq(0..f.order.len())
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
    fn ends_with_current_song_when_it_lands_just_over() {
        let t = 45 * MIN;
        let f = fit(&at(t, t + 40_000, &[], 1));
        assert_eq!(f.ending, Ending::Boundary { after: 0, at_ms: t + 40_000 });
    }

    #[test]
    fn long_song_past_the_window_is_cut_at_target() {
        let t = 25 * MIN;
        let next = songs(&[200, 200]);
        let mut input = at(t, t + 6 * MIN, &next, 1);
        input.now_ms = t - 3 * MIN;
        let f = fit(&input);
        assert_eq!(f.ending, Ending::Cut { at_ms: t });
        assert!(untouched(&f));
        // Found out late, it is cut right away.
        input.now_ms = t + 20_000;
        assert_eq!(fit(&input).ending, Ending::Cut { at_ms: t + 20_000 });
    }

    #[test]
    fn far_from_the_end_nothing_is_touched() {
        let t = 45 * MIN;
        // Five songs in view end at 27:30, long before the window opens, and
        // the 30-minute song behind them is not looked at yet.
        let next = songs(&[200, 240, 180, 210, 220, 1800, 200]);
        let f = fit(&at(t, 10 * MIN, &next, 1));
        assert_eq!(f.ending, Ending::Open);
        assert!(untouched(&f));
    }

    #[test]
    fn an_order_that_lands_is_kept() {
        let t = 45 * MIN;
        // Current song ends 3:10 before target, next is 3:30 long: lands 20 s
        // over. Other orders would land closer, and are not tried.
        let next = songs(&[210, 400, 195]);
        let f = fit(&at(t, t - 190_000, &next, 1));
        assert_eq!(f.ending, Ending::Boundary { after: 1, at_ms: t + 20_000 });
        assert!(untouched(&f));
    }

    #[test]
    fn of_two_boundaries_in_the_window_the_closer_one_ends_the_block() {
        let t = 45 * MIN;
        // Ending 30 s early costs 60; one more song would land 3:00 late (180).
        let next = songs(&[210]);
        let f = fit(&at(t, t - 30_000, &next, 1));
        assert_eq!(f.ending, Ending::Boundary { after: 0, at_ms: t - 30_000 });
        // Ending 60 s early costs 120; one more short song lands 30 s late.
        let next = songs(&[90]);
        let f = fit(&at(t, t - 60_000, &next, 1));
        assert_eq!(f.ending, Ending::Boundary { after: 1, at_ms: t + 30_000 });
    }

    #[test]
    fn two_minutes_early_on_45_is_ok_but_not_on_25() {
        // 45-minute block: a song ending at 43:00 may end the block.
        let t = 45 * MIN;
        assert_eq!(fit(&at(t, 43 * MIN, &[], 1)).ending, Ending::Boundary { after: 0, at_ms: 43 * MIN });
        // 25-minute block: a song ending at 23:00 may not.
        let t = 25 * MIN;
        assert_eq!(fit(&at(t, 23 * MIN, &[], 1)).ending, Ending::Open);
    }

    #[test]
    fn nothing_playing_ends_on_time() {
        let t = 10 * MIN;
        let mut i = at(t, 0, &[], 1);
        i.cur_end_ms = None;
        assert_eq!(fit(&i).ending, Ending::Open);
        i.now_ms = t + 1;
        assert_eq!(fit(&i).ending, Ending::Cut { at_ms: t + 1 });
    }

    #[test]
    fn songs_after_the_next_one_are_rearranged_to_land() {
        let t = 25 * MIN;
        // The current song ends at 5:00. As they stand, the songs end at 10:00,
        // 15:00, 20:00, 23:20 (too early) and 31:40 (too late).
        let next = songs(&[300, 300, 300, 200, 500, 150, 100]);
        let f = fit(&at(t, 5 * MIN, &next, 1));
        // The next song stays. Of the four behind it, three add up to 16:40
        // and land the block at 26:40; the one left over goes after them.
        assert_eq!(f.order, [0, 1, 3, 4, 2, 5, 6]);
        assert_eq!(f.ending, Ending::Boundary { after: 4, at_ms: 26 * MIN + 40_000 });
        // What it gives is stable: fitted again, nothing moves.
        let again: Vec<Cand> = f.order.iter().map(|&i| next[i].clone()).collect();
        let f2 = fit(&at(t, 5 * MIN, &again, 1));
        assert!(untouched(&f2));
        assert_eq!(f2.ending, f.ending);
    }

    #[test]
    fn a_song_from_outside_the_view_comes_in_only_when_the_view_cannot_land() {
        let t = 25 * MIN;
        // 9:00 is left after the next song. The songs in view are 7:00 each:
        // one is too short, two are too long. A 2:00 song further down makes it.
        let next = songs(&[300, 420, 420, 420, 420, 420, 120]);
        let f = fit(&at(t, 11 * MIN, &next, 1));
        assert_eq!(f.order[..3], [0, 1, 6]);
        assert_eq!(f.ending, Ending::Boundary { after: 3, at_ms: 25 * MIN });
    }

    #[test]
    fn a_song_too_long_for_the_block_leaves_the_view() {
        // A 30-minute block with a 30-minute song two places down.
        let t = 30 * MIN;
        let next = songs(&[180, 1800, 240, 200, 220, 210, 190]);
        let f = fit(&at(t, 4 * MIN, &next, 1));
        assert_eq!(f.order, [0, 2, 3, 4, 5, 6, 1]);
        // Without it the view ends long before the window: nothing else moves.
        assert_eq!(f.ending, Ending::Open);
    }

    #[test]
    fn the_next_song_is_never_moved() {
        // The same 30-minute song, now next in line.
        let t = 30 * MIN;
        let next = songs(&[1800, 240, 200, 220, 210]);
        let f = fit(&at(t, 4 * MIN, &next, 1));
        assert!(untouched(&f));
        assert_eq!(f.ending, Ending::Open);
        // Songs queued by hand stay put as well, however many there are.
        let next = songs(&[200, 200, 1800, 240, 200]);
        let f = fit(&at(t, 4 * MIN, &next, 3));
        assert!(untouched(&f));
    }

    #[test]
    fn in_order_music_is_never_rearranged() {
        let t = 25 * MIN;
        let next = songs(&[300, 300, 300, 200, 500, 150, 100]);
        let f = fit(&at(t, 5 * MIN, &next, next.len()));
        assert!(untouched(&f));
        assert_eq!(f.ending, Ending::Open);
    }

    #[test]
    fn when_nothing_lands_the_order_stays() {
        // 9:00 is left after the next song and every other song is 7:00: one
        // is too short, two are too long.
        let t = 25 * MIN;
        let next = songs(&[300, 420, 420, 420, 420, 420, 420]);
        let f = fit(&at(t, 11 * MIN, &next, 1));
        assert!(untouched(&f));
        assert_eq!(f.ending, Ending::Open);
        // A 5-minute block of 3:30 songs: none can finish after the next one.
        let t = 5 * MIN;
        let next = songs(&[210, 210, 210, 210, 210, 210]);
        let f = fit(&at(t, 60_000, &next, 1));
        assert!(untouched(&f));
        assert_eq!(f.ending, Ending::Open);
    }

    #[test]
    fn every_fit_lands_inside_the_window_or_cuts_at_target() {
        // Sweep a grid of situations and check the invariants.
        let tol = Tolerance::default();
        for block_min in [5, 15, 25, 45, 90] {
            let t = block_min * MIN;
            let w = tol.window(t);
            let (lo, hi) = (t - w.early_ms, t + w.late_ms);
            for cur_end in (t - 12 * MIN..t + 8 * MIN).step_by(7_000) {
                for (seed, pinned) in [(0, 1), (1, 1), (2, 2), (3, 1), (4, 9)] {
                    let secs: Vec<i64> = (0..9).map(|i| 60 + (i * 97 + seed * 151 + cur_end / 7_000) % 420).collect();
                    let next = songs(&secs);
                    let mut input = at(t, cur_end, &next, pinned);
                    input.now_ms = cur_end - 30_000;
                    let f = fit(&input);
                    // Every song is still there, and the pinned ones did not move.
                    let mut sorted = f.order.clone();
                    sorted.sort();
                    assert!(sorted.iter().copied().eq(0..next.len()));
                    assert!(f.order.iter().take(pinned).copied().eq(0..pinned.min(next.len())));
                    match f.ending {
                        Ending::Cut { at_ms } => {
                            assert!(cur_end > hi);
                            assert!(at_ms >= t);
                        }
                        Ending::Open => assert!(cur_end < lo),
                        Ending::Boundary { after, at_ms } => {
                            assert!(at_ms >= lo && at_ms <= hi, "{f:?}");
                            assert!(after <= VIEW);
                            // It is where the songs end in the order given.
                            let sum: i64 = f.order[..after].iter().map(|&i| next[i].duration_ms).sum();
                            assert_eq!(at_ms, cur_end + sum);
                        }
                    }
                }
            }
        }
    }
}
