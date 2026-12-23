//! The pre-send check (field-ready §2.13): `POST /api/herds/{id}/check` and
//! the MCP tool `check_boundary`. What a boundary would do before it goes to
//! the collars, in SI:
//!
//! - `sent`: the shape as the collars get it, exactly what sending it now
//!   stores (it goes through the same [`op_ingest::prepare`]: exclusion
//!   holes and cuts, fitting); `legacy`: the ring a firmware 0.1 collar
//!   enforces, when the herd has one.
//! - facts: area, head, area per head, forage and grazing days from the
//!   containing paddock's forage (a measured height, else imagery;
//!   [`calc::grazing_days`] of forage × area, as strips), rest days, corners,
//!   holes, and the sweep's minutes.
//! - findings: [`op_ingest::prepare`]'s (map features, collars, slots) plus
//!   `forage_short`, `area_per_head_low`, `rested_short` and `weak_coverage`
//!   (from G's coverage day tables, never raw fixes).
//! - `sweep`: when asked, the sweep that would walk the herd in, found by
//!   running the move driver's own planner on the herd's current
//!   positions: back lines about every 10 m, the minutes it takes, and what
//!   the safety gate would refuse on the way ([`op_ingest::route`]; the send
//!   is refused for the same).
//!
//! The check itself refuses nothing (only a shape that can't be sent is
//! 400); `gate` says what the safety gate will: the critical findings a
//! person has to confirm by code to send it, and those nobody may.

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use op_analytics::coverage::{self, Metric};
use op_analytics::range::TimeRange;
use op_core::check::Finding;
use op_core::tools::{ToolCall, ToolSpec};
use op_core::units::Fmt;
use op_core::{ApiError, ApiJson, ApiResult, Ctx, Herd, LonLat, Paddock, Polygon, Role, Severity, Species, time};
use op_ingest::SendOpts;
use op_ingest::moves::{self, Sweep};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;

use crate::{calc, db, signals, strips};

pub fn router() -> Router<Ctx> {
    Router::new().route("/api/herds/{id}/check", post(route))
}

/// Rested less than this since last grazed: `rested_short` (three weeks of regrowth).
pub const MIN_REST_DAYS: f64 = 21.0;
/// Less grass than this many days for the herd: `forage_short`.
pub const SHORT_FORAGE_DAYS: f64 = 0.5;
/// A 10 m coverage cell is weak from this median accuracy (m)…
pub const WEAK_ACCURACY_M: f64 = 5.0;
/// …or below this share of the fixes its collars should have sent.
pub const WEAK_FIX_SHARE: f64 = 0.9;
/// Fewer weak cells than this inside the shape is noise.
const WEAK_MIN_CELLS: usize = 3;
/// Coverage looks back this far.
const COVERAGE_DAYS: i64 = 7;
/// Area per head below which a shape is tight (m²).
pub fn tight_m2_per_head(species: Species) -> f64 {
    match species {
        Species::Cattle => 25.0,
        Species::Sheep | Species::Goats => 4.0,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckRequest {
    pub geometry: Polygon,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_at: Option<DateTime<Utc>>,
    /// Preview the sweep that walks the herd in.
    #[serde(default)]
    pub sweep: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckFacts {
    pub area_ha: f64,
    pub head: u32,
    pub m2_per_head: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grazing_days: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forage_kg_dm: Option<f64>,
    /// `ndvi` or `measured`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forage_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_days: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep_minutes: Option<f64>,
    pub vertices: usize,
    pub holes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepPreview {
    /// Where the back of the sweep will be, first to last, about every 10 m.
    pub back_lines: Vec<Vec<LonLat>>,
    pub minutes: f64,
    /// The hard findings that would stop the sweep on its way (the safety gate
    /// refuses the step that has them, whoever confirmed the target). Empty
    /// when the way is clear.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub sent: Polygon,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy: Option<Polygon>,
    pub facts: CheckFacts,
    pub findings: Vec<Finding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<SweepPreview>,
    /// What the safety gate makes of a person sending it: the hard findings
    /// they would have to confirm (`confirm`), and those nobody may send (`never`).
    pub gate: Gate,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Gate {
    #[serde(default)]
    pub confirm: Vec<String>,
    #[serde(default)]
    pub never: Vec<String>,
}

async fn route(State(ctx): State<Ctx>, Path(herd_id): Path<String>, ApiJson(req): ApiJson<CheckRequest>) -> ApiResult<Json<CheckResult>> {
    Ok(Json(check(&ctx, &herd_id, &req).await?))
}

/// Check a boundary for a herd (see the module docs).
pub async fn check(ctx: &Ctx, herd_id: &str, req: &CheckRequest) -> ApiResult<CheckResult> {
    let store = ctx.store();
    let herd = store.get_herd(herd_id).await?.ok_or_else(|| ApiError::not_found("No such herd."))?;
    let opts = SendOpts { warn_m: req.warn_m, effective_at: req.effective_at, ..Default::default() };
    let prepared = op_ingest::prepare(ctx, herd_id, &req.geometry, &opts).await?;
    let sent = prepared.geometry;
    let now = time::now();
    let fmt = Fmt::of(ctx).await?;
    let legacy = match op_ingest::prepare::has_legacy_collars(ctx, herd_id).await? {
        true => Some(op_ingest::prepare::legacy_fence(&sent, prepared.warn_m)?),
        false => None,
    };

    let paddocks = store.list_paddocks().await?;
    let paddock = sent.interior_point().and_then(|c| signals::paddock_at(&paddocks, c)).cloned();
    let area_ha = sent.area_ha();
    let (head, au) = strips::feeding(Some(&herd), None);
    let m2_per_head = if head > 0 { calc::round(area_ha * 10_000.0 / head as f64, 1) } else { 0.0 };
    let forage = match &paddock {
        Some(p) => strips::paddock_forage(ctx, p).await?,
        None => None,
    };
    let forage_kg_dm = forage.as_ref().map(|f| calc::round(f.kg_dm_per_ha * area_ha, 0));
    // The rule strip days use, so a strip and its check say the same days.
    let grazing_days = forage_kg_dm.and_then(|kg| calc::grazing_days(kg, au));
    let forage_source = forage.and_then(|f| f.source).map(|s| if s == "imagery" { "ndvi".to_owned() } else { s });
    let rest_days = match &paddock {
        Some(p) => rest_days(ctx, p, now).await?,
        None => None,
    };

    let mut findings = prepared.findings;
    if let Some(d) = grazing_days.filter(|d| *d < SHORT_FORAGE_DAYS) {
        findings.push(finding("forage_short", Severity::Warning, format!("Grass for {d:.1} d"), None, vec![]));
    }
    if head > 0 && m2_per_head < tight_m2_per_head(herd.species) {
        findings.push(finding("area_per_head_low", Severity::Warning, format!("Only {}", fmt.per_head(m2_per_head)), None, vec![]));
    }
    // Rest counts when the herd would move onto ground it isn't on now.
    if let (Some(p), Some(r)) = (&paddock, rest_days)
        && herd.paddock_id.as_deref() != Some(p.id.as_str())
        && r < MIN_REST_DAYS
    {
        let text = if r < 1.0 { format!("{} grazed in the last day", p.name) } else { format!("{} rested {r:.0} d", p.name) };
        findings.push(finding("rested_short", Severity::Warning, text, None, vec![("paddock".into(), p.id.clone())]));
    }
    if let Some(f) = weak_coverage(ctx, &sent, now, &fmt).await? {
        findings.push(f);
    }

    let found = match req.sweep {
        true => sweep_preview(ctx, &herd, &sent, prepared.warn_m, op_ingest::prepare::activation(&opts)).await?,
        false => None,
    };
    // Walked only part of the way, with nothing in it so far: not a clear way, and no time to give.
    let unsure = found.as_ref().is_some_and(|(s, finished)| !finished && s.refused.is_empty());
    if unsure {
        findings.push(finding("way_unknown", Severity::Warning, "Couldn't check the whole way there".into(), None, vec![]));
    }
    let sweep = found.filter(|_| !unsure).map(|(s, _)| s);
    if sweep.is_some() {
        // The sweep walks them in: shown by its back lines, not a warning.
        for f in findings.iter_mut().filter(|f| f.code == "animals_outside") {
            f.severity = Severity::Info;
        }
    }
    op_ingest::prepare::sort(&mut findings);

    let facts = CheckFacts {
        area_ha: calc::round(area_ha, 3),
        head,
        m2_per_head,
        grazing_days,
        forage_kg_dm,
        forage_source,
        rest_days,
        sweep_minutes: sweep.as_ref().map(|s| s.minutes),
        vertices: sent.total_vertices(),
        holes: sent.coordinates.len().saturating_sub(1),
    };
    let v = op_ingest::gate::judge(&findings, &op_ingest::gate::Sender::of(op_ingest::gate::SenderKind::Farmer));
    let gate = Gate { confirm: v.confirm, never: v.never };
    Ok(CheckResult { sent, legacy, facts, findings, sweep, gate })
}

fn finding(code: &str, severity: Severity, text: String, geometry: Option<Value>, targets: Vec<(String, String)>) -> Finding {
    Finding { code: code.into(), severity, text, geometry, targets }
}

/// Days since the paddock was last grazed, from the record: 0 while a herd with
/// head is in it, else the latest of its `grazed_until`, an applied move out of it,
/// and the last day collars grazed it ([`signals::collar_grazed`]: a real
/// share of a herd's tracked day there, from hot fixes, rolled-up days and
/// imported history, so fixes across a fence from the herd next door don't
/// count). Any herd counts. A few small reads, never a walk of the fixes, so
/// it answers while the farmer draws.
pub async fn rest_days(ctx: &Ctx, p: &Paddock, now: DateTime<Utc>) -> anyhow::Result<Option<f64>> {
    let herds = ctx.store().list_herds().await?;
    // A herd with head in it grazes it now. An empty one (the Training herd
    // once its animals went back) isn't grazing anything.
    if herds.iter().any(|h| h.count > 0 && h.paddock_id.as_deref() == Some(p.id.as_str())) {
        return Ok(Some(0.0));
    }
    let history = db::list(ctx, None, 100).await?;
    let mut last = signals::last_grazed(ctx, None, std::slice::from_ref(p), None, &history, now).await?.remove(&p.id).flatten();
    let since = now - Duration::days(signals::REST_LOOKBACK_DAYS);
    // A collar clock running ahead counts as now.
    for at in signals::collar_grazed(ctx, signals::Grazer::Paddock(&p.id), since, None).await?.into_values() {
        last = last.max(Some(at.min(now)));
    }
    Ok(last.map(|at| calc::round((now - at).num_milliseconds().max(0) as f64 / 86_400_000.0, 1)))
}

/// Weak GPS inside the shape over the last week: 10 m cells whose median
/// accuracy is 5 m or worse, or that got under 90 % of their fixes.
async fn weak_coverage(ctx: &Ctx, sent: &Polygon, now: DateTime<Utc>, fmt: &Fmt) -> anyhow::Result<Option<Finding>> {
    let Some(bbox) = sent.bbox() else { return Ok(None) };
    let range = TimeRange::new(now - Duration::days(COVERAGE_DAYS), now);
    let mut weak: Vec<[f64; 4]> = Vec::new();
    for (metric, is_weak) in [(Metric::Accuracy, (|v: f64| v >= WEAK_ACCURACY_M) as fn(f64) -> bool), (Metric::Fixes, |v: f64| v < WEAK_FIX_SHARE)] {
        for c in coverage::grid(ctx, bbox, range, metric).await? {
            if is_weak(c.value) && sent.contains([c.lon, c.lat]) && !weak.contains(&c.bbox) {
                weak.push(c.bbox);
            }
        }
    }
    if weak.len() < WEAK_MIN_CELLS {
        return Ok(None);
    }
    let Some((geometry, ha)) = op_ingest::prepare::clip_boxes(sent, &weak) else { return Ok(None) };
    Ok(Some(finding("weak_coverage", Severity::Warning, format!("Weak GPS on {}", fmt.area(ha)), Some(geometry), vec![])))
}

/// The sweep that would walk the herd into `target` (already prepared) with a
/// move that takes effect at `at`, as [`op_ingest::route`] walks and judges it.
/// Its minutes are the length of the sweep over the pace ([`pace_m_per_min`]),
/// plus half a base report interval for the first step to reach the collars.
/// `None` when the herd is already in it or has no fresh positions.
pub async fn sweep_preview(ctx: &Ctx, herd: &Herd, target: &Polygon, warn_m: f64, at: DateTime<Utc>) -> ApiResult<Option<(SweepPreview, bool)>> {
    let way = op_ingest::route::check(ctx, &herd.id, target, warn_m, at).await?;
    let Some(walk) = way.walk else { return Ok(None) };
    let pace = pace_m_per_min(ctx, &herd.id, way.animals).await?;
    let c = op_ingest::config::load(ctx).await?;
    // The first step reaches each collar at its next report on the base cadence.
    let first = c.report_s as f64 / 2.0 / 60.0;
    let minutes = calc::round(first + walk.start_m / pace, 1);
    Ok(Some((SweepPreview { back_lines: walk.back_lines, minutes, refused: way.refused }, walk.finished)))
}

/// A sweep's pace, metres of back line a minute: this herd's own over its
/// last finished sweeps (five at most, of five steps or more, that recorded
/// their length), else [`default_pace`] for `head` animals at the fast
/// intervals of `collars.config`.
pub async fn pace_m_per_min(ctx: &Ctx, herd_id: &str, head: usize) -> anyhow::Result<f64> {
    let rows =
        sqlx::query("SELECT started_at, updated_at, sweep FROM moves WHERE herd_id = ? AND status = 'done' AND step >= 5 ORDER BY started_at DESC LIMIT 5")
            .bind(herd_id)
            .fetch_all(ctx.db())
            .await?;
    let mut paces: Vec<f64> = Vec::new();
    for r in &rows {
        let (from, to) = (time::from_db(&r.try_get::<String, _>("started_at")?)?, time::from_db(&r.try_get::<String, _>("updated_at")?)?);
        let sweep: Sweep = serde_json::from_str(&r.try_get::<String, _>("sweep")?).unwrap_or_default();
        let minutes = (to - from).num_milliseconds() as f64 / 60_000.0;
        if let Some(m) = sweep.start_m.filter(|m| *m > 0.0 && minutes > 0.0) {
            paces.push(m / minutes);
        }
    }
    if !paces.is_empty() {
        paces.sort_by(f64::total_cmp);
        return Ok(paces[paces.len() / 2]);
    }
    let c = op_ingest::config::load(ctx).await?;
    Ok(default_pace(head, c.fast_poll_s, c.fast_report_s))
}

/// Pace of a sweep with no history, metres a minute: measured with
/// collar-sim at the default fast intervals (10 s), `13.1 × head^-0.23`
/// (about 7.4 for 12 head, 4.9 for 72, 3.7 for 250); slower fast intervals
/// slow each step's round (a step, then the poll that fetches it and the
/// report that shows the walk) in proportion.
pub fn default_pace(head: usize, fast_poll_s: u32, fast_report_s: u32) -> f64 {
    let round = moves::STEP_EVERY.num_seconds() as f64 + (fast_poll_s + fast_report_s) as f64 / 2.0;
    let default_round = moves::STEP_EVERY.num_seconds() as f64 + 10.0;
    PACE_AT_ONE * (head.max(1) as f64).powf(-PACE_HEAD_EXPONENT) * default_round / round
}

/// [`default_pace`]'s fit: metres a minute for one animal, and how it falls with the head count.
pub const PACE_AT_ONE: f64 = 13.1;
pub const PACE_HEAD_EXPONENT: f64 = 0.23;

/// MCP `check_boundary` (read).
pub fn tool() -> ToolSpec {
    ToolSpec {
        name: "check_boundary",
        description: "Check a boundary for a herd before sending it, without sending anything: the shape as the collars would get it (exclusion holes cut in, fitted to the collars), the ring old collars without holes enforce, facts (area in hectares, head, square metres per head, forage kg DM and grazing days, rest days, corners, holes, sweep minutes) and findings: water inside or none, short forage, tight area per head, exclusions kept out, hazards taken in, roads, neighbour lines or the farm boundary crossed, weak GPS, collars offline or unable to hold holes, short rest, animals left in new holes or outside, simplified, no room for a staged boundary. With sweep, the back lines and minutes of the sweep that walks the herd in, and in sweep.refused what the safety gate would stop it for on the way (a road between here and there): don't propose that move.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "herd_id": { "type": "string", "description": "Herd id. Optional when the farm has one herd." },
                "geometry": { "type": "object", "description": "GeoJSON Polygon, [longitude, latitude]; inner rings are holes." },
                "warn_m": { "type": "number", "minimum": 0, "maximum": 1000, "description": "Warning distance inside the line, metres (5 when absent)." },
                "effective_at": { "type": "string", "description": "RFC 3339 time it would take effect (staged); now when absent." },
                "sweep": { "type": "boolean", "description": "Preview the sweep that walks the herd in." }
            },
            "required": ["geometry"],
            "additionalProperties": false,
        }),
        read: true,
        brain: false,
        min_role: Role::Viewer,
        run: ToolSpec::run_fn(|c: ToolCall| async move {
            let herd = herd_of(&c.ctx, c.args.get("herd_id").and_then(Value::as_str)).await?;
            let mut args = c.args.clone();
            if let Some(o) = args.as_object_mut() {
                o.remove("herd_id");
            }
            let req: CheckRequest = serde_json::from_value(args).map_err(|e| ApiError::bad_request(format!("geometry must be a GeoJSON Polygon: {e}")))?;
            Ok(serde_json::to_value(check(&c.ctx, &herd.id, &req).await?).map_err(anyhow::Error::from)?)
        }),
    }
}

async fn herd_of(ctx: &Ctx, id: Option<&str>) -> ApiResult<Herd> {
    if let Some(id) = id.map(str::trim).filter(|s| !s.is_empty()) {
        return ctx.store().get_herd(id).await?.ok_or_else(|| ApiError::not_found(format!("No herd {id}.")));
    }
    let mut herds = ctx.store().list_herds().await?;
    match herds.len() {
        1 => Ok(herds.remove(0)),
        0 => Err(ApiError::not_found("The farm has no herds yet.")),
        n => Err(ApiError::bad_request(format!("The farm has {n} herds; pass herd_id."))),
    }
}
