//! The way a move takes to its target, judged before anything is sent.
//!
//! A sweep is a boundary a step, and the safety gate refuses a step with a
//! hard finding whoever asked for the move. So a move that would be refused on
//! the way never starts: [`clear`] walks the whole of it first, with the move
//! driver's own planner ([`simulate`]) on the herd's positions now and the map
//! as it will be when the move starts, and judges every step
//! ([`crate::gate::sweep_refusal`]). The pre-send check shows the same answer
//! ([`check`]). It is an estimate: the herd may walk otherwise and the map may
//! change, so every step still passes the gate as it is sent.

use chrono::{DateTime, Utc};
use op_core::check::Finding;
use op_core::severity::Severity;
use op_core::time::now;
use op_core::{ApiResult, Ctx, LonLat, Polygon};
use op_geo::{Projection, point_in_ring};

use crate::moves::{self, MoveState, Next, Situation, Sweep};
use crate::planner::Frame;

/// Back lines in the preview are about this far apart (m).
pub const BACK_LINE_EVERY_M: f64 = 10.0;
/// Pieces of a back line closer than this (m) are drawn as one.
const BACK_LINE_JOIN_M: f64 = 60.0;
/// A cued animal in the preview walks at most this far ahead along the sweep (m).
const WALK_AHEAD_M: f64 = 12.0;
/// A cued animal in the preview walks this far clear of the warning band (m).
pub const CLEAR_OF_BAND_M: f64 = 1.0;
/// The simulation gives up past this many steps (about 11 km), or this many steps waiting.
const MAX_STEPS: u32 = 2000;
const MAX_WAITS: u32 = 40;

/// The way to a target from where the herd is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Way {
    /// The sweep that would walk the herd in; `None` when there is nothing to
    /// walk (it is in it already, or has no fresh positions).
    pub walk: Option<Simulated>,
    /// The hard findings of the first step the gate would refuse, the target
    /// included as the last one. When none would be but the walk that began never
    /// reached the target, [`WAY_UNKNOWN`]: what it didn't see could stop the
    /// herd half way. Empty when the way is clear, or no step can go yet (the
    /// first one is judged again when it can).
    pub refused: Vec<Finding>,
    /// Animals it was walked with.
    pub animals: usize,
}

/// The code of a way that couldn't be followed to its end.
pub const WAY_UNKNOWN: &str = "way_unknown";

/// Why a move with this on its way waits: "Crosses County road on the way there".
pub fn reason(f: &Finding) -> String {
    if f.code == WAY_UNKNOWN { f.text.clone() } else { format!("{} on the way there", f.text) }
}

/// The way to `target` (already prepared) with a move started now that takes
/// effect at `at`. Nothing is stored or logged.
pub async fn check(ctx: &Ctx, herd_id: &str, target: &Polygon, warn_m: f64, at: DateTime<Utc>) -> ApiResult<Way> {
    let t = now();
    let sit = moves::situation(ctx, herd_id, t, None, Some(t)).await?;
    judge(ctx, herd_id, target, warn_m, sit, t, at).await
}

async fn judge(ctx: &Ctx, herd_id: &str, target: &Polygon, warn_m: f64, sit: Situation, t: DateTime<Utc>, at: DateTime<Utc>) -> ApiResult<Way> {
    let animals = sit.positions.len();
    let goal = target.clone();
    // The planner runs once a step: off the async threads.
    let walk = tokio::task::spawn_blocking(move || simulate(&goal, warn_m, sit, t)).await.map_err(anyhow::Error::from)?;
    let Some(s) = &walk else { return Ok(Way { walk, refused: vec![], animals }) };
    // The last step is the target, judged as a step like the ones before it.
    let mut steps = s.steps.clone();
    steps.push(target.clone());
    let mut refused = crate::gate::sweep_refusal(ctx, herd_id, steps, warn_m, at).await?;
    if refused.is_empty() && !s.finished && s.count > 0 {
        let text = "Couldn't check the whole way there".into();
        refused.push(Finding { code: WAY_UNKNOWN.into(), severity: Severity::Critical, text, geometry: None, targets: vec![] });
    }
    Ok(Way { walk, refused, animals })
}

/// [`check`], refused (409 with the findings, nothing to confirm) and logged
/// when a step on the way would be. For a move about to be approved or started.
pub async fn clear(ctx: &Ctx, herd_id: &str, decision_id: &str, target: &Polygon, warn_m: f64, at: DateTime<Utc>) -> ApiResult<()> {
    let way = check(ctx, herd_id, target, warn_m, at).await?;
    crate::gate::way_clear(ctx, herd_id, decision_id, target, &way.refused).await
}

/// [`clear`] from a situation the caller has read.
pub(crate) async fn clear_from(
    ctx: &Ctx,
    herd_id: &str,
    decision_id: &str,
    target: &Polygon,
    warn_m: f64,
    sit: Situation,
    t: DateTime<Utc>,
    at: DateTime<Utc>,
) -> ApiResult<()> {
    let way = judge(ctx, herd_id, target, warn_m, sit, t, at).await?;
    crate::gate::way_clear(ctx, herd_id, decision_id, target, &way.refused).await
}

/// Steps of a simulated sweep: how many boundaries it sends, its back lines,
/// and how far its back line has to go (the first step's `remaining_m`).
/// `finished` is false when it never reached the target: the steps are then
/// only the start of the way.
#[derive(Debug, Clone, PartialEq)]
pub struct Simulated {
    pub count: u32,
    pub back_lines: Vec<Vec<LonLat>>,
    pub start_m: f64,
    /// The boundaries it sends before the target, first to last, as planned.
    pub steps: Vec<Polygon>,
    pub finished: bool,
}

/// Run [`moves::advance`] forward from `sit`, each step [`moves::STEP_EVERY`]
/// or more apart, with every animal a step cues (inside the warning band of
/// its edge) walking on along the sweep until 1 m clear of the band, and again
/// at each wait while it is still in it. `None` when there is nothing to walk:
/// the herd is already in `target`, or has no fresh positions. Pure.
pub fn simulate(target: &Polygon, warn_m: f64, mut sit: Situation, start: DateTime<Utc>) -> Option<Simulated> {
    if sit.positions.is_empty() {
        return None;
    }
    let proj = Projection::new(target.centroid()?);
    let mut sweep = Sweep::default();
    let mut stragglers: Vec<String> = Vec::new();
    let (mut step, mut waits) = (0u32, 0u32);
    let mut back_lines = Vec::new();
    let mut steps = Vec::new();
    let mut last_level = f64::NEG_INFINITY;
    let mut t = start;
    let mut finished = false;
    while step < MAX_STEPS {
        let out = moves::advance(&MoveState { target, warn_m, step, sweep: &sweep, stragglers: &stragglers }, &sit, t);
        sweep = out.sweep;
        stragglers = out.stragglers;
        match out.next {
            Next::Send { last: true, .. } if step == 0 => return None,
            Next::Send { last: true, .. } => {
                step += 1;
                finished = true;
                break;
            }
            Next::Send { polygon, .. } => {
                step += 1;
                waits = 0;
                // The first step is planned from the fixes the collars sent, as the driver plans
                // it. From here on the animals walk in `positions` alone, from where each one's
                // newest fix has it: kept, those fixes would hold the whole herd at the start.
                for (c, p) in sit.positions.iter_mut() {
                    if let Some(n) = sit.newest.get(c) {
                        *p = *n;
                    }
                }
                sit.newest.clear();
                sit.heard.clear();
                if let (Some(frame), Some(level)) = (sweep.frame, sweep.level)
                    && (back_lines.is_empty() || level >= last_level + BACK_LINE_EVERY_M)
                    && let Some(line) = back_line(&proj, &polygon, frame, level)
                {
                    back_lines.push(line);
                    last_level = level;
                }
                cue(&proj, &mut sit.positions, &polygon, warn_m, sweep.frame, &stragglers);
                steps.push(polygon.clone());
                sit.active = Some(polygon);
            }
            Next::Wait => {
                waits += 1;
                if waits > MAX_WAITS {
                    break;
                }
                // Cued animals keep being cued while they stay in the band (@L).
                if let Some(active) = sit.active.clone() {
                    cue(&proj, &mut sit.positions, &active, warn_m, sweep.frame, &stragglers);
                }
            }
        }
        t += moves::STEP_EVERY;
    }
    Some(Simulated { count: step, back_lines, start_m: sweep.start_m.unwrap_or(0.0), steps, finished })
}

type P = [f64; 2];

/// Animals inside `step` within the warning band of its edge walk until 1 m
/// clear of the band: on along the sweep, else away from the nearest edge.
fn cue(proj: &Projection, positions: &mut [(String, LonLat)], step: &Polygon, warn_m: f64, frame: Option<Frame>, stragglers: &[String]) {
    let ring: Vec<P> = proj.forward_ring(&step.outer_ring());
    if ring.len() < 3 {
        return;
    }
    for (c, p) in positions.iter_mut() {
        if stragglers.contains(c) {
            continue;
        }
        let q = proj.forward(*p);
        if !point_in_ring(q, &ring) {
            continue;
        }
        let (d, away) = nearest_edge(q, &ring);
        let need = warn_m + CLEAR_OF_BAND_M - d;
        if need <= 0.0 {
            continue;
        }
        // Along the sweep: the shortest walk ahead that clears the band.
        if let Some(Frame::Axis { axis }) = frame {
            let ahead = (1..=4 * WALK_AHEAD_M as usize)
                .map(|k| k as f64 * 0.25)
                .map(|t| [q[0] + axis[0] * t, q[1] + axis[1] * t])
                .find(|r| point_in_ring(*r, &ring) && nearest_edge(*r, &ring).0 >= warn_m + CLEAR_OF_BAND_M);
            if let Some(r) = ahead {
                *p = proj.inverse(r);
                continue;
            }
        }
        let moved = [q[0] + away[0] * need, q[1] + away[1] * need];
        if point_in_ring(moved, &ring) {
            *p = proj.inverse(moved);
        }
    }
}

/// Distance to the nearest edge of a ring and the unit direction from that edge to `q`.
fn nearest_edge(q: P, ring: &[P]) -> (f64, P) {
    let n = ring.len();
    let mut best = (f64::INFINITY, [0.0, 0.0]);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let ab = [b[0] - a[0], b[1] - a[1]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        let s = if len2 > 0.0 { (((q[0] - a[0]) * ab[0] + (q[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let c = [a[0] + ab[0] * s, a[1] + ab[1] * s];
        let v = [q[0] - c[0], q[1] - c[1]];
        let d = v[0].hypot(v[1]);
        if d < best.0 {
            let dir = if d > 1e-9 {
                [v[0] / d, v[1] / d]
            } else {
                // On the edge: its inward normal, whichever way the ring winds.
                let l = len2.sqrt().max(1e-12);
                let left = [-ab[1] / l, ab[0] / l];
                if point_in_ring([q[0] + left[0] * 0.01, q[1] + left[1] * 0.01], ring) { left } else { [-left[0], -left[1]] }
            };
            best = (d, dir);
        }
    }
    best
}

/// The back line of a step: across the step at `level` along the sweep's
/// axis (the longest piece inside it, joining pieces less than
/// [`BACK_LINE_JOIN_M`] apart: a step's back edge follows the animals, so the
/// line leaves it at the notch behind each), or the step's edge when
/// gathering.
fn back_line(proj: &Projection, step: &Polygon, frame: Frame, level: f64) -> Option<Vec<LonLat>> {
    let ring: Vec<P> = proj.forward_ring(&step.outer_ring());
    if ring.len() < 3 {
        return None;
    }
    let axis = match frame {
        Frame::Axis { axis } => axis,
        Frame::Gather => {
            let mut edge: Vec<LonLat> = step.outer_ring();
            edge.push(edge[0]);
            return Some(edge);
        }
    };
    let across = [-axis[1], axis[0]];
    let dot = |p: P, d: P| p[0] * d[0] + p[1] * d[1];
    let n = ring.len();
    let mut hits: Vec<f64> = Vec::new();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let (fa, fb) = (dot(a, axis) - level, dot(b, axis) - level);
        if (fa < 0.0) != (fb < 0.0) {
            let k = fa / (fa - fb);
            hits.push(dot([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k], across));
        }
    }
    hits.sort_by(f64::total_cmp);
    let mut pieces: Vec<(f64, f64)> = Vec::new();
    for w in hits.chunks_exact(2) {
        match pieces.last_mut() {
            Some(last) if w[0] - last.1 < BACK_LINE_JOIN_M => last.1 = w[1],
            _ => pieces.push((w[0], w[1])),
        }
    }
    let (s0, s1) = pieces.into_iter().max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0)))?;
    let at = |s: f64| {
        let p = proj.inverse([axis[0] * level + across[0] * s, axis[1] * level + across[1] * s]);
        [op_geo::projection::round7(p[0]), op_geo::projection::round7(p[1])]
    };
    Some(vec![at(s0), at(s1)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use op_core::time;

    const O: LonLat = [-93.6225, 42.0318];

    fn at(x: f64, y: f64) -> LonLat {
        Projection::new(O).inverse([x, y])
    }
    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
        Polygon::from_ring(vec![at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)])
    }

    #[test]
    fn a_herd_already_inside_has_no_sweep() {
        let target = rect(0.0, 0.0, 200.0, 200.0);
        let sit = Situation { active: Some(rect(-50.0, -50.0, 250.0, 250.0)), positions: vec![("c1".into(), at(100.0, 100.0))], ..Default::default() };
        assert_eq!(simulate(&target, 5.0, sit, time::now()), None);
        assert_eq!(simulate(&target, 5.0, Situation::default(), time::now()), None, "no positions");
    }

    #[test]
    fn a_sweep_steps_toward_the_target_about_three_metres_a_step() {
        // 12 animals in the west of a 400 m paddock, target its east end.
        let paddock = rect(0.0, 0.0, 400.0, 150.0);
        let target = rect(300.0, 0.0, 400.0, 150.0);
        let positions = (0..12).map(|i| (format!("c{i}"), at(20.0 + 5.0 * (i % 4) as f64, 30.0 + 25.0 * (i / 4) as f64))).collect();
        let sit = Situation { active: Some(paddock), positions, ..Default::default() };
        let s = simulate(&target, 5.0, sit, time::now()).expect("a sweep");
        assert!(s.finished);
        // From the rearmost animal (x 20, back line 3 m behind it) to the target's rear edge (x 300).
        let per_step = (300.0 - 17.0) / (s.count - 1) as f64;
        assert!((2.5..=4.0).contains(&per_step), "{per_step} m a step over {} steps", s.count);
        assert!(s.back_lines.len() >= 20, "about every 10 m: {}", s.back_lines.len());
        // Back lines run across the sweep (north-south) and advance east.
        let x = |l: &Vec<LonLat>| Projection::new(O).forward(l[0])[0];
        assert!(s.back_lines.windows(2).all(|w| x(&w[1]) > x(&w[0])));
        let l = &s.back_lines[0];
        let (a, b) = (Projection::new(O).forward(l[0]), Projection::new(O).forward(*l.last().unwrap()));
        // Across the herd, whose buffered hull is the step.
        assert!((a[1] - b[1]).abs() > 3.0 * (a[0] - b[0]).abs() && (a[1] - b[1]).abs() > 20.0, "{a:?} {b:?}");
    }

    /// Two paddocks side by side, as the simulated farm lies: a herd in the middle of one
    /// is walked over the shared line into the other.
    #[test]
    fn a_move_to_the_paddock_next_door_gets_a_preview() {
        let (from, target) = (rect(0.0, 0.0, 200.0, 200.0), rect(0.0, 200.0, 200.0, 400.0));
        let positions: Vec<_> = [(96.0, 113.0), (104.0, 119.0), (88.0, 99.0), (103.0, 92.0), (88.0, 92.0), (72.0, 116.0)]
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (format!("c{i}"), at(*x, *y)))
            .collect();
        let now = time::now();
        for active in [Some(from.clone()), None] {
            for paddock in [Some(from.clone()), None] {
                // Collars that have reported for a while: each has a newest fix a little off the
                // average of its last few, as any GPS does.
                let newest = positions.iter().map(|(c, p)| (c.clone(), [p[0], p[1] - 1e-5])).collect();
                let heard = positions.iter().map(|(c, _)| (c.clone(), now)).collect();
                let spread = positions.iter().map(|(c, _)| (c.clone(), 1.5)).collect();
                let sit =
                    Situation { active: active.clone(), paddock: paddock.clone(), positions: positions.clone(), newest, heard, spread, ..Default::default() };
                let s = simulate(&target, 5.0, sit, now);
                assert!(s.is_some_and(|s| s.finished), "no preview with active {} and paddock {}", active.is_some(), paddock.is_some());
            }
        }
    }

    /// A herd of 250 bunched in a 50 m blob: the preview still finishes,
    /// though the tenth of the herd at its back hardly moves each step.
    #[test]
    fn a_herd_of_250_gets_a_preview() {
        let paddock = rect(0.0, 0.0, 413.0, 400.0);
        let target = rect(270.0, 0.0, 413.0, 400.0);
        let mut seed: u64 = 0x9E3779B97F4A7C15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let positions = (0..250).map(|i| (format!("c{i}"), at(185.0 + 50.0 * next(), 172.0 + 57.0 * next()))).collect();
        let sit = Situation { active: Some(paddock), positions, ..Default::default() };
        let s = simulate(&target, 5.0, sit, time::now()).expect("a sweep");
        assert!(s.finished);
        assert!((60.0..=90.0).contains(&s.start_m), "the back line starts {} m from the target", s.start_m);
        assert!(s.back_lines.len() >= 6, "{}", s.back_lines.len());
    }

    #[test]
    fn nearest_edge_points_inside() {
        let ring: Vec<P> = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let (d, dir) = nearest_edge([2.0, 5.0], &ring);
        assert!((d - 2.0).abs() < 1e-9 && (dir[0] - 1.0).abs() < 1e-9);
        let (d, dir) = nearest_edge([5.0, 0.0], &ring);
        assert!(d < 1e-9 && (dir[1] - 1.0).abs() < 1e-9, "{dir:?}");
    }

    /// GPS averaging puts an animal walking toward the target behind its newest fix. The driver
    /// plans its first step from that newest fix, so the simulated first step is the same one.
    #[test]
    fn the_first_step_is_the_one_the_driver_sends() {
        let target = rect(300.0, 0.0, 400.0, 150.0);
        let positions: Vec<_> = (0..4).map(|i| (format!("c{i}"), at(50.0, 40.0 + 20.0 * i as f64))).collect();
        let newest = positions.iter().map(|(c, p)| (c.clone(), Projection::new(*p).offset(3.0, 0.0))).collect();
        let sit = Situation { active: Some(rect(0.0, 0.0, 400.0, 150.0)), positions, newest, ..Default::default() };
        let t = time::now();
        let out = moves::advance(&MoveState { target: &target, warn_m: 5.0, step: 0, sweep: &Sweep::default(), stragglers: &[] }, &sit, t);
        let Next::Send { polygon, last: false, .. } = out.next else { panic!("a first step") };
        assert_eq!(simulate(&target, 5.0, sit, t).unwrap().steps[0], polygon);
    }
}
