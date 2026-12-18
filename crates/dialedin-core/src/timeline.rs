//! Turning a session's pomos into a timeline.
//!
//! Without a finish time each block simply runs for its nominal length from the
//! moment it starts, so a session drifts a little long (songs are allowed to
//! finish). With a finish time ("I have a call at 17:00") the remaining blocks
//! are rescaled every time a block starts, so the drift is absorbed and the
//! last block ends on the anchor. Blocks only stretch so far: when there are
//! too few of them to fill the time, they keep their length and the session
//! ends early.

use crate::model::{PhaseKind, PlayOrder, Pomo, SessionPlan, Source};
use serde::Serialize;

/// Blocks are never squeezed or stretched beyond these factors. Squeezed as
/// far as they go and still too long, the session stops when the anchor is
/// reached. An anchor that stretching cannot reach is no reason to stretch:
/// see `scale_for`.
pub const SCALE_MIN: f64 = 0.5;
pub const SCALE_MAX: f64 = 1.5;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PhaseSpec {
    /// Which pomo of the session this block belongs to. It stays the same when pomos move.
    pub entry: usize,
    pub pomo_id: String,
    pub pomo_name: String,
    pub kind: PhaseKind,
    pub nominal_ms: i64,
    pub source: Source,
    pub order: PlayOrder,
}

/// The ordered blocks of these pomos. Sides without music or with zero length
/// are skipped (a pomo may have no recharge).
pub fn expand(pomos: &[Pomo]) -> Vec<PhaseSpec> {
    let mut out = Vec::new();
    for (entry, p) in pomos.iter().enumerate() {
        for (kind, side) in [(PhaseKind::Focus, &p.focus), (PhaseKind::Recharge, &p.recharge)] {
            let Some(source) = side.source.clone() else { continue };
            if side.secs == 0 {
                continue;
            }
            out.push(PhaseSpec {
                entry,
                pomo_id: p.id.clone(),
                pomo_name: p.name.clone(),
                kind,
                nominal_ms: side.secs as i64 * 1000,
                source,
                order: side.order,
            });
        }
    }
    out
}

/// Factor that makes `nominal_ms` of blocks fit into `avail_ms`.
///
/// Up to `SCALE_MAX` the blocks stretch to fill the time. Past it they cannot,
/// so the stretch lets go again, and with twice the time or more the blocks
/// run at their own length. It lets go gradually: a block that ends a little
/// early must not turn the rest of a stretched session back to normal.
pub fn scale_for(avail_ms: i64, nominal_ms: i64) -> f64 {
    if nominal_ms <= 0 {
        return 1.0;
    }
    let raw = avail_ms.max(0) as f64 / nominal_ms as f64;
    if raw > SCALE_MAX { (2.0 * SCALE_MAX - raw).max(1.0) } else { raw.max(SCALE_MIN) }
}

/// Target end for a block that starts (or resumes) now.
///
/// `this_ms` is what is left of this block at nominal speed, `later_ms` the
/// nominal total of all blocks after it.
pub fn target_end(now_ms: i64, this_ms: i64, later_ms: i64, anchor_ms: Option<i64>) -> i64 {
    let Some(anchor) = anchor_ms else { return now_ms + this_ms };
    let s = scale_for(anchor - now_ms, this_ms + later_ms);
    (now_ms + (this_ms as f64 * s).round() as i64).min(anchor.max(now_ms))
}

/// Projected `(start, end)` of the blocks after the current one, for display.
pub fn project_later(cur_end_ms: i64, later_nominal_ms: &[i64], anchor_ms: Option<i64>) -> Vec<(i64, i64)> {
    let total: i64 = later_nominal_ms.iter().sum();
    let s = match anchor_ms {
        Some(a) => scale_for(a - cur_end_ms, total),
        None => 1.0,
    };
    let mut at = cur_end_ms;
    let mut nominal_so_far = 0;
    let mut out = Vec::with_capacity(later_nominal_ms.len());
    for nominal in later_nominal_ms {
        // From the running total, so that rounding does not add up.
        nominal_so_far += nominal;
        let scaled = cur_end_ms + (nominal_so_far as f64 * s).round() as i64;
        let end = anchor_ms.map_or(scaled, |a| scaled.min(a.max(at)));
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
    /// False when the blocks cannot be squeezed enough to end by the finish
    /// time; the session will then stop at the finish time wherever it is.
    pub fits: bool,
}

/// What the timeline would look like if the plan started at `now_ms`.
pub fn preview(plan: &SessionPlan, now_ms: i64) -> Preview {
    let phases = expand(&plan.pomos);
    let nominal: Vec<i64> = phases.iter().map(|p| p.nominal_ms).collect();
    let total: i64 = nominal.iter().sum();
    let (scale, fits) = match plan.finish_at_ms {
        Some(a) if total > 0 => (scale_for(a - now_ms, total), (a - now_ms) as f64 >= total as f64 * SCALE_MIN),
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
    let end_ms = blocks.last().map_or(now_ms, |b| b.end_ms);
    Preview { blocks, start_ms: now_ms, end_ms, nominal_ms: total, scale, fits }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Side;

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

    fn pomo(name: &str, focus_min: u32, recharge_min: u32) -> Pomo {
        Pomo {
            id: name.into(),
            name: name.into(),
            description: String::new(),
            focus: Side { secs: focus_min * 60, source: Some(src("f")), order: PlayOrder::Shuffle },
            recharge: Side { secs: recharge_min * 60, source: Some(src("r")), order: PlayOrder::Shuffle },
        }
    }

    fn plan(entries: &[(&str, u32, u32, u32)], finish: Option<i64>) -> SessionPlan {
        SessionPlan {
            pomos: entries.iter().flat_map(|(n, f, r, times)| vec![pomo(n, *f, *r); *times as usize]).collect(),
            finish_at_ms: finish,
        }
    }

    #[test]
    fn expand_orders_blocks_and_skips_empty_recharge() {
        let p = plan(&[("metal", 45, 15, 2), ("sprint", 25, 0, 1)], None);
        let kinds: Vec<_> = expand(&p.pomos).iter().map(|p| (p.entry, p.kind)).collect();
        use PhaseKind::{Focus, Recharge};
        assert_eq!(kinds, vec![(0, Focus), (0, Recharge), (1, Focus), (1, Recharge), (2, Focus)]);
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
        // Second block starts 3 minutes late; 15 min recharge + 2 h later, anchor fixed.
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
    fn an_anchor_out_of_reach_leaves_the_blocks_their_length() {
        // 3 h of blocks. Up to 4 h 30 min they stretch to end on the anchor.
        let p = plan(&[("metal", 45, 15, 3)], Some(270 * MIN));
        let pv = preview(&p, 0);
        assert_eq!((pv.scale, pv.end_ms, pv.fits), (SCALE_MAX, 270 * MIN, true));
        // With 6 h or more they are what they are, and the session ends early.
        for anchor in [360 * MIN, 1_435 * MIN] {
            let pv = preview(&plan(&[("metal", 45, 15, 3)], Some(anchor)), 0);
            assert_eq!((pv.scale, pv.end_ms, pv.fits), (1.0, 180 * MIN, true));
            assert_eq!(pv.blocks[0].end_ms, 45 * MIN);
            assert_eq!(target_end(0, 45 * MIN, 135 * MIN, Some(anchor)), 45 * MIN);
        }
        // In between the stretch lets go little by little, with no jump.
        let near = preview(&plan(&[("metal", 45, 15, 3)], Some(279 * MIN)), 0);
        assert!((near.scale - 1.45).abs() < 1e-9 && near.end_ms < 279 * MIN);
    }

    #[test]
    fn impossible_fit_is_reported_and_clamped() {
        // A 3 h session, 1 h available: cannot squeeze below 50%.
        let p = plan(&[("metal", 45, 15, 3)], Some(60 * MIN));
        let pv = preview(&p, 0);
        assert!(!pv.fits);
        assert_eq!(pv.scale, SCALE_MIN);
        assert_eq!(pv.end_ms, 60 * MIN);
        assert!(pv.blocks.iter().all(|b| b.end_ms <= 60 * MIN));
    }
}
