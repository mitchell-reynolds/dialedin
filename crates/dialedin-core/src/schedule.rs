//! Turning a schedule into a timeline.
//!
//! Without a finish time each block simply runs for its nominal length from the
//! moment it starts, so a session drifts a little long (songs are allowed to
//! finish). With a finish time ("I have a call at 17:00") the remaining blocks
//! are rescaled every time a block starts, so the drift is absorbed and the
//! last block ends exactly on the anchor.

use crate::model::{PhaseKind, PlayOrder, SchedulePlan, Source};
use serde::Serialize;

/// Blocks are never squeezed or stretched beyond these factors. Outside this
/// range the anchor still wins: the session simply stops when it is reached.
pub const SCALE_MIN: f64 = 0.5;
pub const SCALE_MAX: f64 = 1.5;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PhaseSpec {
    pub index: usize,
    /// Which schedule entry this block came from.
    pub entry: usize,
    /// Which repeat of that entry (0-based).
    pub round: u32,
    pub pomo_id: String,
    pub pomo_name: String,
    pub kind: PhaseKind,
    pub nominal_ms: i64,
    pub source: Source,
    pub order: PlayOrder,
}

/// Expand a plan into its ordered blocks. Sides without music or with zero
/// length are skipped (a pomo may have no rest).
pub fn expand(plan: &SchedulePlan) -> Vec<PhaseSpec> {
    let mut out = Vec::new();
    for (entry, e) in plan.entries.iter().enumerate() {
        for round in 0..e.repeat {
            for (kind, side) in [(PhaseKind::Focus, &e.pomo.focus), (PhaseKind::Rest, &e.pomo.rest)] {
                let Some(source) = side.source.clone() else { continue };
                if side.secs == 0 {
                    continue;
                }
                out.push(PhaseSpec {
                    index: out.len(),
                    entry,
                    round,
                    pomo_id: e.pomo.id.clone(),
                    pomo_name: e.pomo.name.clone(),
                    kind,
                    nominal_ms: side.secs as i64 * 1000,
                    source,
                    order: side.order,
                });
            }
        }
    }
    out
}

/// Factor that makes `nominal_ms` of blocks fit into `avail_ms`, clamped.
pub fn scale_for(avail_ms: i64, nominal_ms: i64) -> f64 {
    if nominal_ms <= 0 {
        return 1.0;
    }
    (avail_ms.max(0) as f64 / nominal_ms as f64).clamp(SCALE_MIN, SCALE_MAX)
}

/// Target end for a block that starts (or resumes) now.
///
/// `this_ms` is what is left of this block at nominal speed, `later_ms` the
/// nominal total of all blocks after it.
pub fn target_end(now_ms: i64, this_ms: i64, later_ms: i64, anchor_ms: Option<i64>) -> i64 {
    match anchor_ms {
        None => now_ms + this_ms,
        Some(anchor) if later_ms <= 0 => anchor.max(now_ms),
        Some(anchor) => {
            let s = scale_for(anchor - now_ms, this_ms + later_ms);
            (now_ms + (this_ms as f64 * s).round() as i64).min(anchor.max(now_ms))
        }
    }
}

/// Projected `(start, end)` of the blocks after the current one, for display.
pub fn project_later(cur_end_ms: i64, later_nominal_ms: &[i64], anchor_ms: Option<i64>) -> Vec<(i64, i64)> {
    let total: i64 = later_nominal_ms.iter().sum();
    let s = match anchor_ms {
        Some(a) => scale_for(a - cur_end_ms, total),
        None => 1.0,
    };
    let mut at = cur_end_ms;
    let n = later_nominal_ms.len();
    let mut out = Vec::with_capacity(n);
    for (i, nominal) in later_nominal_ms.iter().enumerate() {
        let mut end = at + (*nominal as f64 * s).round() as i64;
        if let Some(a) = anchor_ms
            && (i + 1 == n || end > a)
        {
            end = if i + 1 == n { a.max(at) } else { end.min(a.max(at)) };
        }
        out.push((at, end));
        at = end;
    }
    out
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PreviewBlock {
    pub kind: PhaseKind,
    pub pomo_name: String,
    pub entry: usize,
    pub start_ms: i64,
    pub end_ms: i64,
    pub nominal_ms: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Preview {
    pub blocks: Vec<PreviewBlock>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub nominal_ms: i64,
    /// 1.0 unless a finish time rescales the blocks.
    pub scale: f64,
    /// False when the schedule cannot be scaled enough to meet the finish time;
    /// the session will then stop at the finish time wherever it is.
    pub fits: bool,
}

/// What the timeline would look like if the plan started at `now_ms`.
pub fn preview(plan: &SchedulePlan, now_ms: i64) -> Preview {
    let phases = expand(plan);
    let nominal: Vec<i64> = phases.iter().map(|p| p.nominal_ms).collect();
    let total: i64 = nominal.iter().sum();
    let (scale, fits) = match plan.finish_at_ms {
        Some(a) if total > 0 => {
            let raw = (a - now_ms).max(0) as f64 / total as f64;
            (raw.clamp(SCALE_MIN, SCALE_MAX), (SCALE_MIN..=SCALE_MAX).contains(&raw))
        }
        _ => (1.0, true),
    };
    let times = project_later(now_ms, &nominal, plan.finish_at_ms);
    let blocks: Vec<PreviewBlock> = phases
        .iter()
        .zip(times.iter())
        .map(|(p, (s, e))| PreviewBlock {
            kind: p.kind,
            pomo_name: p.pomo_name.clone(),
            entry: p.entry,
            start_ms: *s,
            end_ms: *e,
            nominal_ms: p.nominal_ms,
        })
        .collect();
    let end_ms = match plan.finish_at_ms {
        Some(a) => a.max(now_ms),
        None => blocks.last().map(|b| b.end_ms).unwrap_or(now_ms),
    };
    Preview { blocks, start_ms: now_ms, end_ms, nominal_ms: total, scale, fits }
}

/// How many repeats of a pomo best fill `avail_ms`, and the scale it implies.
pub fn suggest_repeat(avail_ms: i64, pomo_ms: i64) -> (u32, f64) {
    if pomo_ms <= 0 || avail_ms <= 0 {
        return (1, 1.0);
    }
    let ratio = avail_ms as f64 / pomo_ms as f64;
    let lo = (ratio.floor() as u32).max(1);
    let hi = lo + 1;
    let dist = |n: u32| (ratio / n as f64).ln().abs();
    let n = if dist(lo) <= dist(hi) { lo } else { hi };
    (n, ratio / n as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Pomo, ScheduleEntry, Side};

    const MIN: i64 = 60_000;

    fn src(name: &str) -> Source {
        Source {
            uri: format!("spotify:playlist:{name}"),
            kind: crate::model::SourceKind::Playlist,
            name: name.into(),
            image_url: None,
            subtitle: None,
            total: None,
        }
    }

    fn pomo(name: &str, focus_min: u32, rest_min: u32) -> Pomo {
        Pomo {
            id: name.into(),
            name: name.into(),
            description: String::new(),
            focus: Side { secs: focus_min * 60, source: Some(src("f")), order: PlayOrder::Shuffle },
            rest: Side { secs: rest_min * 60, source: Some(src("r")), order: PlayOrder::Shuffle },
        }
    }

    fn plan(entries: &[(&str, u32, u32, u32)], finish: Option<i64>) -> SchedulePlan {
        SchedulePlan {
            entries: entries
                .iter()
                .map(|(n, f, r, rep)| ScheduleEntry { pomo: pomo(n, *f, *r), repeat: *rep })
                .collect(),
            finish_at_ms: finish,
        }
    }

    #[test]
    fn expand_orders_blocks_and_skips_empty_rest() {
        let p = plan(&[("metal", 45, 15, 2), ("sprint", 25, 0, 1)], None);
        let phases = expand(&p);
        let kinds: Vec<_> = phases.iter().map(|p| (p.entry, p.round, p.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                (0, 0, PhaseKind::Focus),
                (0, 0, PhaseKind::Rest),
                (0, 1, PhaseKind::Focus),
                (0, 1, PhaseKind::Rest),
                (1, 0, PhaseKind::Focus),
            ]
        );
        assert_eq!(phases[4].index, 4);
    }

    #[test]
    fn three_hours_of_45_15_ends_exactly_on_the_anchor() {
        let start = 14 * 60 * MIN;
        let p = plan(&[("metal", 45, 15, 3)], Some(start + 180 * MIN));
        let pv = preview(&p, start);
        assert!(pv.fits);
        assert!((pv.scale - 1.0).abs() < 1e-9);
        assert_eq!(pv.blocks.len(), 6);
        assert_eq!(pv.blocks[0].end_ms, start + 45 * MIN);
        assert_eq!(pv.end_ms, start + 180 * MIN);
        assert_eq!(pv.blocks.last().unwrap().end_ms, start + 180 * MIN);
    }

    #[test]
    fn a_late_start_squeezes_every_block_a_little() {
        let start = 0;
        // 3 h of blocks, but only 2 h 50 min until the anchor.
        let p = plan(&[("metal", 45, 15, 3)], Some(170 * MIN));
        let pv = preview(&p, start);
        assert!(pv.fits);
        assert!((pv.scale - 170.0 / 180.0).abs() < 1e-9);
        assert!((pv.blocks[0].end_ms - 2_550_000).abs() <= 1);
        assert_eq!(pv.blocks.last().unwrap().end_ms, 170 * MIN);
    }

    #[test]
    fn drift_is_absorbed_at_each_block_start() {
        // Second block starts 3 minutes late; 15 min rest + 2 h later, anchor fixed.
        let anchor = 180 * MIN;
        let now = 48 * MIN;
        let end = target_end(now, 15 * MIN, 120 * MIN, Some(anchor));
        let s = (anchor - now) as f64 / (135 * MIN) as f64;
        assert!((end - (now + (15.0 * MIN as f64 * s).round() as i64)).abs() <= 1);
        assert!(end < now + 15 * MIN);
        // The last block always ends on the anchor.
        assert_eq!(target_end(170 * MIN, 15 * MIN, 0, Some(anchor)), anchor);
        // No anchor: nominal.
        assert_eq!(target_end(now, 15 * MIN, 120 * MIN, None), now + 15 * MIN);
    }

    #[test]
    fn impossible_fit_is_reported_and_clamped() {
        // 3 h schedule, 1 h available: cannot squeeze below 50%.
        let p = plan(&[("metal", 45, 15, 3)], Some(60 * MIN));
        let pv = preview(&p, 0);
        assert!(!pv.fits);
        assert_eq!(pv.scale, SCALE_MIN);
        assert_eq!(pv.end_ms, 60 * MIN);
        assert!(pv.blocks.iter().all(|b| b.end_ms <= 60 * MIN));
    }

    #[test]
    fn suggest_repeat_picks_the_least_distortion() {
        // 173 min of 60-min pomos: 3 repeats at 96%.
        let (n, s) = suggest_repeat(173 * MIN, 60 * MIN);
        assert_eq!(n, 3);
        assert!((s - 173.0 / 180.0).abs() < 1e-9);
        // 150 min: 3 at 83% beats 2 at 125%.
        assert_eq!(suggest_repeat(150 * MIN, 60 * MIN).0, 3);
        // 40 min: one short pomo.
        assert_eq!(suggest_repeat(40 * MIN, 60 * MIN).0, 1);
    }
}
