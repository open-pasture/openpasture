//! Standing grass on every cell of the farm, every day: [`model`] run from a
//! year ago to a week ahead on what this server knows ([`refresh`]).
//!
//! It is always made whole from the records, never carried on from the last
//! run: a satellite pass that came late, a height typed in for last week or a
//! herd's corrected move changes every day after it by itself.

pub mod model;

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use op_core::{Ctx, Paddock, time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;

use super::grid::Grid;
use super::{SoilMeta, boundary, f32_blob, layer, look, put_layers, sources};
use crate::calc;
use model::{Bite, Day, Inputs, Look, Measured, Rules, Soil, WEEK};

/// How far back the model starts, days: a year forgets where it began.
const SPIN_DAYS: i64 = 365;
/// Days of the past kept to look at.
pub const KEEP_DAYS: i64 = 90;
/// Cells the rules are fitted on, spread over the farm.
const FIT_CELLS: usize = 400;
/// How often the rules are fitted again, days.
const FIT_EVERY_DAYS: i64 = 7;
/// Cells times days kept at most; a bigger farm keeps every second day, or third.
const KEEP_CELLS: usize = 25_000_000;
/// kg/ha a step of a stored day, and steps of its green share.
const STEP: f32 = 50.0;
const GREEN_STEPS: f32 = 200.0;
const UNKNOWN: u8 = u8::MAX;
/// Ground no pass ever had a greenness for, after this many, is a pond or a roof.
const NEVER_SEEN: usize = 10;
/// The layers of today; `grass` carries the run's facts in its meta.
pub const TODAY: [&str; 6] = ["grass", "grass_green", "grass_growth", "grass_eaten", "grass_water", "grass_doubt"];
/// Under this mean of [`model::warmth`] over the week, cold (or heat) is what holds grass back.
const HELD: f64 = 0.3;
/// The model foretells something when it misses by less than this much of what "no change" does: closer is a tie.
const BEATS: f64 = 0.95;

/// What the last run was made from. Another run is due when it differs.
async fn inputs_mark(ctx: &Ctx, now: DateTime<Utc>) -> anyhow::Result<String> {
    // The clock's hour covers collar fixes and herd moves, which come all day.
    let hour = now.format("%Y-%m-%dT%H").to_string();
    let mut mark = vec![hour];
    for q in [
        "SELECT COALESCE(MAX(updated_at), '') FROM land_sources WHERE source IN ('soil', 'weather')",
        "SELECT COUNT(*) || COALESCE(MAX(fetched_at), '') FROM land_scenes",
        "SELECT COUNT(*) || COALESCE(MAX(created_at), '') FROM paddock_heights",
        "SELECT COALESCE(MAX(fetched_at), '') FROM land_layers WHERE name = 'cover'",
    ] {
        mark.push(sqlx::query_scalar::<_, String>(q).fetch_one(ctx.db()).await?);
    }
    Ok(mark.join("|"))
}

/// Make the grass again if anything it is made from changed. Without weather there is none.
pub(super) async fn refresh(ctx: &Ctx, g: &Grid, now: DateTime<Utc>) -> anyhow::Result<()> {
    let mark = inputs_mark(ctx, now).await?;
    let last: Option<String> = sqlx::query_scalar("SELECT meta FROM land_layers WHERE name = 'grass'").fetch_optional(ctx.db()).await?;
    if last.and_then(|m| serde_json::from_str::<Value>(&m).ok()).is_some_and(|m| m["made_from"] == json!(mark)) {
        return Ok(());
    }
    let today = now.date_naive();
    let weather = weather(ctx).await?;
    let Some((days, at_today)) = span(&weather, today) else { return Ok(()) };

    // Only the farm's own ground: a hay field next door is not ours to guess at.
    let paddocks = ctx.store().list_paddocks().await?;
    let mut own: Vec<usize> = paddocks.iter().flat_map(|p| g.cells_of(&p.geometry)).collect();
    if let Some(b) = boundary(ctx).await?.and_then(|b| b.geometry.polygon()) {
        own.extend(g.cells_of(&b));
    }
    if let Some((cover, _)) = layer(ctx, g, "cover").await? {
        own.retain(|c| !sources::no_grass(cover[*c]));
    }
    own.sort_unstable();
    own.dedup();
    if own.is_empty() {
        return Ok(());
    }
    // Whole days only, for what an average year is.
    let past = fill(&weather, weather[0].date, today - Duration::days(1));
    let soils = Soils::load(ctx, g).await?;
    let rules = rules(ctx, g, &soils, &own, &paddocks, &past, now).await?;
    let mut input = inputs(ctx, g, &soils, &own, &paddocks, days, at_today, now).await?;
    input.rules = rules;
    input.sites = soils.kinds.iter().map(|k| model::site(&rules, &past, k)).collect();
    let kept = usize::try_from(KEEP_DAYS).unwrap_or(0) + WEEK + 1;
    input.keep_from = at_today.saturating_sub(KEEP_DAYS as usize);
    input.keep_every = (g.len() * kept).div_ceil(KEEP_CELLS).max(1);
    let (input, out) = tokio::task::spawn_blocking(move || {
        let out = model::run(&input);
        (input, out)
    })
    .await?;

    let grass: Vec<bool> = (0..own.len()).map(|c| input.passes.len() < NEVER_SEEN || input.passes.values().any(|p| !p.ndvi[c].is_nan())).collect();
    let mut tx = op_core::store::begin_immediate(ctx.db()).await?;
    let mut dates = Vec::new();
    for f in &out.frames {
        let (mut data, mut green) = (vec![UNKNOWN; g.len()], vec![UNKNOWN; g.len()]);
        for (i, c) in own.iter().enumerate().filter(|(i, _)| grass[*i]) {
            data[*c] = (f.standing[i] / STEP).round().clamp(0.0, 254.0) as u8;
            green[*c] = (f.green[i] * GREEN_STEPS).round() as u8;
        }
        let date = input.days[f.day].date.to_string();
        // Most of the past comes out the same each time: don't write it again.
        sqlx::query(
            "INSERT INTO land_grass (date, data, green) VALUES (?, ?, ?) ON CONFLICT (date) DO UPDATE SET data = excluded.data, green = excluded.green \
             WHERE data IS NOT excluded.data OR green IS NOT excluded.green",
        )
        .bind(&date)
        .bind(data)
        .bind(green)
        .execute(&mut *tx)
        .await?;
        dates.push(date);
    }
    sqlx::query("DELETE FROM land_grass WHERE date NOT IN (SELECT value FROM json_each(?))").bind(json!(dates).to_string()).execute(&mut *tx).await?;
    tx.commit().await?;

    let week = &input.days[(at_today + 1).saturating_sub(WEEK)..=at_today];
    let warm = week.iter().map(|d| rules.warmth(d)).sum::<f64>() / week.len() as f64;
    let mean_c = week.iter().map(|d| (d.temp_min_c + d.temp_max_c) / 2.0).sum::<f64>() / week.len() as f64;
    let last_pass = input.passes.keys().next_back().map(|d| input.days[*d].date);
    let missed = |f: fn(&model::Miss) -> f64| calc::round(out.misses.iter().map(f).sum::<f64>() / out.misses.len().max(1) as f64, 0);
    let meta = json!({
        "made_from": mark,
        "date": today.to_string(),
        "kg_ha_per_cm": calc::round(calc::KG_DM_PER_HA_PER_INCH / 2.54, 1),
        "weather_holds": (warm < HELD).then_some(if mean_c < 18.0 { "cold" } else { "heat" }),
        "last_pass": last_pass,
        "check": {
            "passes": out.misses.len(), "green_seen_kg_ha": missed(|m| m.seen), "off_kg_ha": missed(|m| m.off),
            "bias_kg_ha": missed(|m| m.bias), "unchanged_off_kg_ha": missed(|m| m.unchanged_off),
            "beats_no_change": missed(|m| m.off) < BEATS * missed(|m| m.unchanged_off),
        },
    });
    let full = |v: &[f32]| {
        let mut all = vec![f32::NAN; g.len()];
        for ((c, x), _) in own.iter().zip(v).zip(&grass).filter(|x| *x.1) {
            all[*c] = *x;
        }
        f32_blob(&all)
    };
    let n = &out.now;
    // Last: a run that stopped before this is made again.
    let layers = TODAY.into_iter().zip([&n.standing, &n.green, &n.growth, &n.eaten, &n.water, &n.doubt]);
    put_layers(ctx, layers.map(|(name, v)| (name, full(v), if name == "grass" { meta.clone() } else { json!({}) })).collect()).await
}

async fn weather(ctx: &Ctx) -> anyhow::Result<Vec<Day>> {
    sqlx::query("SELECT * FROM land_weather ORDER BY date")
        .fetch_all(ctx.db())
        .await?
        .into_iter()
        .map(|r| {
            Ok(Day {
                date: r.try_get::<String, _>("date")?.parse()?,
                temp_min_c: r.try_get("temp_min_c")?,
                temp_max_c: r.try_get("temp_max_c")?,
                rain_mm: r.try_get("rain_mm")?,
                sun_mj_m2: r.try_get("sun_mj_m2")?,
                et0_mm: r.try_get("et0_mm")?,
            })
        })
        .collect()
}

/// The model's days, a year back to a week ahead, and today's place in them.
/// `None` when today is past what is known.
fn span(weather: &[Day], today: NaiveDate) -> Option<(Vec<Day>, usize)> {
    let first = weather.first()?.date.max(today - Duration::days(SPIN_DAYS));
    let last = weather.last()?.date.min(today + Duration::days(WEEK as i64));
    (first <= today && last >= today).then(|| (fill(weather, first, last), (today - first).num_days() as usize))
}

/// Every day from `from` to `to`, one after the other. One the weather service
/// left out gets the day before's, dry.
fn fill(weather: &[Day], from: NaiveDate, to: NaiveDate) -> Vec<Day> {
    let mut known = weather.iter().peekable();
    let mut last = weather[0];
    from.iter_days()
        .take_while(|d| *d <= to)
        .map(|date| {
            let mut day = None;
            while let Some(w) = known.next_if(|w| w.date <= date) {
                last = *w;
                day = (w.date == date).then_some(*w);
            }
            day.unwrap_or(Day { date, rain_mm: 0.0, ..last })
        })
        .collect()
}

/// The farm's soils, and which each cell of the grid is.
struct Soils {
    kinds: Vec<Soil>,
    /// Empty without a survey: all one kind.
    cells: Vec<f32>,
}

impl Soils {
    async fn load(ctx: &Ctx, g: &Grid) -> anyhow::Result<Soils> {
        let Some((cells, meta)) = layer(ctx, g, "soil").await? else { return Ok(Soils { kinds: vec![Soil::default()], cells: vec![] }) };
        let mut kinds: Vec<Soil> = serde_json::from_value::<SoilMeta>(meta)?
            .units
            .iter()
            .map(|u| Soil {
                // A soil too thin to hold 25 mm still has grass in its cracks.
                water_mm: u.available_water_cm.map_or(model::DEFAULT_WATER_MM, |cm| (cm * 10.0).max(25.0)),
                production: u.production_kg_ha_yr.or(u.pasture_kg_ha_yr.map(|y| y / model::HARVESTED)),
            })
            .collect();
        // Last: ground the survey left out.
        kinds.push(Soil::default());
        Ok(Soils { kinds, cells })
    }

    fn kind(&self, cell: usize) -> u16 {
        self.cells.get(cell).filter(|v| !v.is_nan()).map_or(self.kinds.len() as u16 - 1, |v| *v as u16)
    }
}

/// What the records say happened on `cells` over `days`. Rules and sites are the caller's to set.
#[allow(clippy::too_many_arguments)]
async fn inputs(
    ctx: &Ctx,
    g: &Grid,
    soils: &Soils,
    cells: &[usize],
    paddocks: &[Paddock],
    days: Vec<Day>,
    today: usize,
    now: DateTime<Utc>,
) -> anyhow::Result<Inputs> {
    let first = days[0].date;
    let mut place = vec![u32::MAX; g.len()];
    for (i, c) in cells.iter().enumerate() {
        place[*c] = i as u32;
    }
    let index = |d: NaiveDate| usize::try_from((d - first).num_days()).ok().filter(|i| *i <= today);
    let mut passes = BTreeMap::new();
    let dates: Vec<String> =
        sqlx::query_scalar("SELECT date FROM land_scenes WHERE clear > 0 AND date >= ?").bind(first.to_string()).fetch_all(ctx.db()).await?;
    for date in dates {
        if let (Some(i), Some(v)) = (index(date.parse()?), look(ctx, g, &date).await?) {
            let own = |all: &[f32]| cells.iter().map(|c| all[*c]).collect();
            passes.insert(i, Look { ndvi: own(&v.ndvi), ndti: own(&v.ndti) });
        }
    }
    let mut measured: BTreeMap<usize, Vec<Measured>> = BTreeMap::new();
    for r in sqlx::query("SELECT paddock_id, at, height_cm, residual_cm FROM paddock_heights WHERE at >= ? AND at <= ? ORDER BY at")
        .bind(first.to_string())
        .bind(time::to_db(&now))
        .fetch_all(ctx.db())
        .await?
    {
        let id: String = r.try_get("paddock_id")?;
        let day = time::from_db(&r.try_get::<String, _>("at")?)?.date_naive();
        let cm = r.try_get::<Option<f64>, _>("residual_cm")?.unwrap_or(r.try_get("height_cm")?);
        let (Some(i), Some(p)) = (index(day), paddocks.iter().find(|p| p.id == id)) else { continue };
        let cells: Vec<u32> = g.cells_of(&p.geometry).into_iter().map(|c| place[c]).filter(|c| *c != u32::MAX).collect();
        measured.entry(i).or_default().push(Measured { cells, kg_ha: cm / 2.54 * calc::KG_DM_PER_HA_PER_INCH });
    }
    let bites = bites(ctx, g, &place, paddocks, first, now).await?.into_iter().filter_map(|(d, b)| Some((index(d)?, b))).collect();
    Ok(Inputs {
        rules: Rules::default(),
        cell_ha: g.cell_m * g.cell_m / 10_000.0,
        sites: vec![],
        site: cells.iter().map(|c| soils.kind(*c)).collect(),
        days,
        today,
        passes,
        bites,
        measured,
        keep_from: usize::MAX,
        keep_every: 1,
    })
}

/// The rules fitted to this farm's own satellite history, kept a week. While
/// that history still comes in, each hour's run fits them again.
async fn rules(ctx: &Ctx, g: &Grid, soils: &Soils, own: &[usize], paddocks: &[Paddock], past: &[Day], now: DateTime<Utc>) -> anyhow::Result<Rules> {
    let passes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM land_scenes WHERE clear > 0").fetch_one(ctx.db()).await?;
    let kept: Option<String> = sqlx::query_scalar("SELECT meta FROM land_layers WHERE name = 'grass_rules'").fetch_optional(ctx.db()).await?;
    if let Some(k) = kept.and_then(|m| serde_json::from_str::<Fitted>(&m).ok())
        && now - k.at < Duration::days(FIT_EVERY_DAYS)
        && (passes - k.passes).abs() < 10
    {
        return Ok(k.rules);
    }
    if past.is_empty() || passes < model::FIT_PASSES as i64 {
        return Ok(Rules::default());
    }
    let some: Vec<usize> = own.iter().step_by(own.len().div_ceil(FIT_CELLS)).copied().collect();
    let mut input = inputs(ctx, g, soils, &some, paddocks, past.to_vec(), past.len() - 1, now).await?;
    let (kinds, past) = (soils.kinds.clone(), past.to_vec());
    let rules = tokio::task::spawn_blocking(move || model::fit(&mut input, &kinds, &past)).await?;
    put_layers(ctx, vec![("grass_rules", vec![], serde_json::to_value(Fitted { rules, at: now, passes })?)]).await?;
    Ok(rules)
}

#[derive(Serialize, Deserialize)]
struct Fitted {
    rules: Rules,
    at: DateTime<Utc>,
    passes: i64,
}

/// A herd as the farm record has it from `at` on.
struct Stay {
    at: DateTime<Utc>,
    animal_units: f64,
    paddock_id: Option<String>,
}

/// What every herd ate, by day. Where it was comes from its collars' fixes
/// (`coverage_days`), else imported positions by paddock, else the paddock the
/// farm record has it in, evenly. Hay logged for a day is eaten first.
async fn bites(
    ctx: &Ctx,
    g: &Grid,
    place: &[u32],
    paddocks: &[Paddock],
    first: NaiveDate,
    now: DateTime<Utc>,
) -> anyhow::Result<BTreeMap<NaiveDate, Vec<Bite>>> {
    let mut herds: BTreeMap<String, Vec<Stay>> = BTreeMap::new();
    for r in sqlx::query("SELECT herd_id, at, count, paddock_id, species FROM herd_history ORDER BY at, id").fetch_all(ctx.db()).await? {
        herds.entry(r.try_get("herd_id")?).or_default().push(Stay {
            at: time::from_db(&r.try_get::<String, _>("at")?)?,
            animal_units: calc::animal_units(&r.try_get::<String, _>("species")?, r.try_get("count")?, None),
            paddock_id: r.try_get("paddock_id")?,
        });
    }
    // A herd taken off the farm leaves its history behind.
    let here: HashSet<String> = ctx.store().list_herds().await?.into_iter().map(|h| h.id).collect();
    let mine = |cell: usize| Some(place[cell]).filter(|c| *c != u32::MAX);
    let evenly: HashMap<&str, Vec<(u32, f64)>> = paddocks
        .iter()
        .map(|p| {
            let cells: Vec<u32> = g.cells_of(&p.geometry).into_iter().filter_map(mine).collect();
            let share = 1.0 / cells.len().max(1) as f64;
            (p.id.as_str(), cells.into_iter().map(|c| (c, share)).collect())
        })
        .collect();

    let mut fixes: HashMap<(String, String), HashMap<Option<u32>, f64>> = HashMap::new();
    if let Some(cover) = op_analytics::days::grid(ctx).await? {
        let rows: Vec<(String, String, i64, i64, i64)> =
            sqlx::query_as("SELECT herd_id, date, cx, cy, got FROM coverage_days WHERE date >= ? AND herd_id != '' AND got > 0")
                .bind(first.to_string())
                .fetch_all(ctx.db())
                .await?;
        for (herd, date, cx, cy, got) in rows {
            let day = fixes.entry((herd, date)).or_default();
            for (cell, share) in around(g, g.cell_at(cover.block_center(cx, cy, 1))) {
                *day.entry(cell.and_then(mine)).or_default() += got as f64 * share;
            }
        }
    }
    let mut imported: HashMap<(String, String), Vec<(String, f64)>> = HashMap::new();
    let rows: Vec<(String, String, String, f64)> =
        sqlx::query_as("SELECT herd_id, date, paddock_id, dwell_s FROM paddock_day_dwell WHERE date >= ? AND source = 'imported' AND dwell_s > 0")
            .bind(first.to_string())
            .fetch_all(ctx.db())
            .await?;
    for (herd, date, paddock, s) in rows {
        imported.entry((herd, date)).or_default().push((paddock, s));
    }
    let fed: HashMap<(String, String), f64> =
        sqlx::query_as::<_, (String, String, f64)>("SELECT herd_id, date, SUM(kg_dm) FROM feed_log WHERE date >= ? GROUP BY herd_id, date")
            .bind(first.to_string())
            .fetch_all(ctx.db())
            .await?
            .into_iter()
            .map(|(h, d, kg)| ((h, d), kg))
            .collect();

    let today = now.date_naive();
    let mut out: BTreeMap<NaiveDate, Vec<Bite>> = BTreeMap::new();
    for (herd, stays) in &herds {
        for date in first.iter_days().take_while(|d| *d <= today) {
            let key = (herd.clone(), date.to_string());
            let ends = (date + Duration::days(1)).and_time(chrono::NaiveTime::MIN).and_utc().min(now);
            let stay = stays.iter().rev().find(|s| s.at <= ends);
            let at: Vec<(u32, f64)> = if let Some(day) = fixes.get(&key) {
                let all: f64 = day.values().sum();
                day.iter().filter_map(|(c, n)| Some(((*c)?, n / all))).collect()
            } else if let Some(day) = imported.get(&key) {
                let all: f64 = day.iter().map(|p| p.1).sum();
                day.iter().flat_map(|(p, s)| evenly.get(p.as_str()).into_iter().flatten().map(move |(c, share)| (*c, share * s / all))).collect()
            } else if let Some(p) = stay.filter(|_| here.contains(herd)).and_then(|s| s.paddock_id.as_deref()) {
                evenly.get(p).cloned().unwrap_or_default()
            } else {
                continue;
            };
            // Positions from before the herd was on record: as many as it started with.
            let Some(units) = stay.or(stays.first()).map(|s| s.animal_units) else { continue };
            let part = (ends - date.and_time(chrono::NaiveTime::MIN).and_utc()).num_seconds() as f64 / 86_400.0;
            let kg = (units * calc::DEFAULT_INTAKE_KG_DM_PER_AU_DAY - fed.get(&key).copied().unwrap_or(0.0)).max(0.0) * part;
            if kg > 0.0 && !at.is_empty() {
                out.entry(date).or_default().push(Bite { kg, at });
            }
        }
    }
    // The order cells are eaten in must not depend on a hash map's.
    for b in out.values_mut().flatten() {
        b.at.sort_unstable_by_key(|a| a.0);
    }
    Ok(out)
}

/// A fix's cell and, when cells are about as fine as a fix is good, a little of each around it.
fn around(g: &Grid, cell: Option<usize>) -> Vec<(Option<usize>, f64)> {
    let Some(c) = cell else { return vec![(None, 1.0)] };
    if g.cell_m > 10.0 {
        return vec![(Some(c), 1.0)];
    }
    let (x, y) = ((c % g.nx) as i64, (c / g.nx) as i64);
    (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| {
            let (x, y) = (x + dx, y + dy);
            let on = x >= 0 && y >= 0 && x < g.nx as i64 && y < g.ny as i64;
            (on.then(|| y as usize * g.nx + x as usize), if (dx, dy) == (0, 0) { 0.5 } else { 0.0625 })
        })
        .collect()
}

/// A day's `grass` (standing at its end, kg/ha) or `grass_green` (the green share of it);
/// NaN off the farm's own ground.
pub(super) async fn frame(ctx: &Ctx, g: &Grid, name: &str, date: &str) -> anyhow::Result<Option<Vec<f32>>> {
    let (column, step) = if name == "grass_green" { ("green", 1.0 / GREEN_STEPS) } else { ("data", STEP) };
    let data: Option<Option<Vec<u8>>> =
        sqlx::query_scalar(&format!("SELECT {column} FROM land_grass WHERE date = ?")).bind(date).fetch_optional(ctx.db()).await?;
    let Some(Some(data)) = data else { return Ok(None) };
    anyhow::ensure!(data.len() == g.len(), "{name} of {date} has {} values for {} cells", data.len(), g.len());
    Ok(Some(data.into_iter().map(|v| if v == UNKNOWN { f32::NAN } else { f32::from(v) * step }).collect()))
}

pub(super) async fn frame_dates(ctx: &Ctx) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT date FROM land_grass ORDER BY date").fetch_all(ctx.db()).await?)
}

/// The run's facts for a reader: its day, how it was last corrected and how far off it runs.
pub(super) async fn about(ctx: &Ctx) -> anyhow::Result<Option<Value>> {
    let meta: Option<String> = sqlx::query_scalar("SELECT meta FROM land_layers WHERE name = 'grass'").fetch_optional(ctx.db()).await?;
    let Some(meta) = meta else { return Ok(None) };
    let mut v: Value = serde_json::from_str(&meta)?;
    if let Some(m) = v.as_object_mut() {
        m.remove("made_from");
        m.retain(|_, x| !x.is_null());
    }
    Ok(Some(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_without_weather_is_the_day_before_dry() {
        let first = NaiveDate::from_ymd_opt(2001, 2, 27).unwrap();
        let day = |i: i64, t: f64| Day { date: first + Duration::days(i), temp_min_c: t, temp_max_c: t, rain_mm: 9.0, sun_mj_m2: 9.0, et0_mm: 1.0 };
        let v = fill(&[day(0, 1.0), day(1, 2.0), day(4, 5.0)], first + Duration::days(1), first + Duration::days(4));
        assert_eq!(v.iter().map(|d| (d.temp_min_c, d.rain_mm)).collect::<Vec<_>>(), [(2.0, 9.0), (2.0, 0.0), (2.0, 0.0), (5.0, 9.0)]);
        assert!(v.windows(2).all(|w| w[1].date - w[0].date == Duration::days(1)));
        assert!(span(&[day(0, 1.0)], first + Duration::days(1)).is_none(), "nothing known of today");
    }
}
