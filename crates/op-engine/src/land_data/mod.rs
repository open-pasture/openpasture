//! Land data: elevation, soil, flood zones, weather, trees and satellite greenness for this farm's ground,
//! imported onto one grid ([`grid::Grid`]) and kept here, so agents and the app
//! read the farm's own copy and never wait on an outside service.
//!
//! One background task ([`spawn`]) compares what is stored with what the farm
//! boundary needs and closes the gap ([`reconcile`]). Drawing the boundary, a
//! restart half way, a service that was down and a new satellite pass are all
//! the same case: something is missing, so it is fetched.

mod area;
pub mod grass;
pub mod grid;
mod routes;
pub mod sources;
pub mod terrain;
pub mod trees;

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use chrono::{DateTime, Utc};
use op_core::features::{FeatureKind, MapFeature, list_features};
use op_core::{Ctx, DbEnum, Polygon, time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;

pub use area::{AreaFlood, AreaLand, DayWeather, NOTES, day_weather, describe, flood, on_day};
use grass::model::Look;
use grid::Grid;
pub use routes::{router, tool};
use sources::{FloodZone, Pass, Services, SoilUnit};

/// Set to `off` and this server never asks the land services for anything.
pub const ENV: &str = "OPENPASTURE_LAND_DATA";
const TASK: &str = "engine.land_data";
const TICK: Duration = Duration::from_secs(10);
/// A boundary still being drawn: wait until it has rested this long.
const SETTLE_S: i64 = 5;
/// A source that failed is tried again after this.
const RETRY_MIN: i64 = 60;
/// How often to look for new satellite passes.
const PASSES_EVERY_H: i64 = 12;
/// How often to ask for the weather again.
const WEATHER_EVERY_H: i64 = 6;
/// Satellite and weather history kept, years.
pub const HISTORY_YEARS: i32 = 3;
/// Satellite days fetched at once.
const AT_ONCE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Elevation,
    Soil,
    Weather,
    Trees,
    Satellite,
    Flood,
}

impl DbEnum for Source {}

impl Source {
    /// In the order they are imported: the satellite's three years take longest.
    pub const ALL: [Source; 6] = [Source::Elevation, Source::Soil, Source::Flood, Source::Weather, Source::Trees, Source::Satellite];

    /// Who to credit, and where it came from.
    pub fn provider(self) -> &'static str {
        match self {
            Source::Elevation => "USGS 3D Elevation Program",
            Source::Soil => "USDA NRCS soil survey (SSURGO)",
            Source::Flood => "FEMA National Flood Hazard Layer",
            Source::Weather => "Open-Meteo",
            Source::Trees => "Meta and World Resources Institute canopy height v2 (CC BY 4.0)",
            Source::Satellite => "Copernicus Sentinel-2 and ESA WorldCover 2021, through Microsoft Planetary Computer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    Importing,
    Ready,
    /// The source has nothing for this ground; asking again won't help.
    Unavailable,
    /// The last try failed; tried again on its own.
    Failed,
}

impl DbEnum for Status {}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceState {
    pub source: Source,
    pub provider: &'static str,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
}

impl SourceState {
    fn due(&self, now: DateTime<Utc>) -> bool {
        let older = |d: chrono::Duration| self.checked_at.is_none_or(|t| now - t >= d);
        match self.status {
            // Importing: the server stopped part way (only one task imports).
            Status::Pending | Status::Importing => true,
            Status::Failed => older(chrono::Duration::minutes(RETRY_MIN)),
            Status::Ready => match self.source {
                Source::Satellite => older(chrono::Duration::hours(PASSES_EVERY_H)),
                Source::Weather => older(chrono::Duration::hours(WEATHER_EVERY_H)),
                Source::Elevation | Source::Soil | Source::Flood | Source::Trees => false,
            },
            Status::Unavailable => false,
        }
    }
}

/// Every source, in [`Source::ALL`] order; one never tried is pending.
pub async fn states(ctx: &Ctx) -> anyhow::Result<Vec<SourceState>> {
    let mut found = HashMap::new();
    for r in sqlx::query("SELECT * FROM land_sources").fetch_all(ctx.db()).await? {
        let source = Source::from_db(&r.try_get::<String, _>("source")?)?;
        found.insert(
            source.as_db(),
            SourceState {
                source,
                provider: source.provider(),
                status: Status::from_db(&r.try_get::<String, _>("status")?)?,
                reason: r.try_get("reason")?,
                done: r.try_get("done")?,
                total: r.try_get("total")?,
                checked_at: time::opt_from_db(r.try_get("checked_at")?)?,
                updated_at: time::opt_from_db(r.try_get("updated_at")?)?,
            },
        );
    }
    Ok(Source::ALL
        .into_iter()
        .map(|source| {
            found.remove(&source.as_db()).unwrap_or(SourceState {
                source,
                provider: source.provider(),
                status: Status::Pending,
                reason: None,
                done: None,
                total: None,
                checked_at: None,
                updated_at: None,
            })
        })
        .collect())
}

async fn set_status(ctx: &Ctx, source: Source, status: Status, reason: Option<&str>) -> anyhow::Result<()> {
    let now = time::to_db(&time::now());
    sqlx::query(
        "INSERT INTO land_sources (source, status, reason, checked_at, updated_at) VALUES (?1, ?2, ?3, ?4, CASE WHEN ?2 = 'ready' THEN ?4 END)
         ON CONFLICT (source) DO UPDATE SET status = ?2, reason = ?3, checked_at = ?4, done = NULL, total = NULL,
             updated_at = CASE WHEN ?2 = 'ready' THEN ?4 ELSE updated_at END",
    )
    .bind(source.as_db())
    .bind(status.as_db())
    .bind(reason)
    .bind(now)
    .execute(ctx.db())
    .await?;
    Ok(())
}

/// Ask for every source again. What is stored stays until the new copy is in.
pub async fn refresh(ctx: &Ctx) -> anyhow::Result<()> {
    sqlx::query("UPDATE land_sources SET status = 'pending', reason = NULL WHERE status != 'importing'").execute(ctx.db()).await?;
    Ok(())
}

pub async fn boundary(ctx: &Ctx) -> anyhow::Result<Option<MapFeature>> {
    Ok(list_features(ctx, Some(FeatureKind::FarmBoundary), None, None).await?.into_iter().next())
}

pub async fn load_grid(ctx: &Ctx) -> anyhow::Result<Option<Grid>> {
    let Some(r) = sqlx::query("SELECT * FROM land_grid").fetch_optional(ctx.db()).await? else { return Ok(None) };
    Ok(Some(Grid {
        west: r.try_get("west")?,
        north: r.try_get("north")?,
        dlon: r.try_get("dlon")?,
        dlat: r.try_get("dlat")?,
        cell_m: r.try_get("cell_m")?,
        nx: r.try_get::<i64, _>("nx")? as usize,
        ny: r.try_get::<i64, _>("ny")? as usize,
    }))
}

/// Start over on `grid`: values on the old one say nothing about its cells.
async fn replace_grid(ctx: &Ctx, grid: Option<&Grid>) -> anyhow::Result<()> {
    let mut tx = op_core::store::begin_immediate(ctx.db()).await?;
    for table in ["land_grid", "land_sources", "land_layers", "land_scenes", "land_weather", "land_grass"] {
        sqlx::query(&format!("DELETE FROM {table}")).execute(&mut *tx).await?;
    }
    if let Some(g) = grid {
        sqlx::query("INSERT INTO land_grid (id, west, north, dlon, dlat, cell_m, nx, ny, created_at) VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(g.west)
            .bind(g.north)
            .bind(g.dlon)
            .bind(g.dlat)
            .bind(g.cell_m)
            .bind(g.nx as i64)
            .bind(g.ny as i64)
            .bind(time::to_db(&time::now()))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// This server was told to ask nobody about the farm's land.
pub fn is_off() -> bool {
    std::env::var(ENV).is_ok_and(|v| matches!(v.trim(), "off" | "0" | "false"))
}

pub fn spawn(ctx: &Ctx) {
    if is_off() {
        tracing::info!("land data is off ({ENV})");
        return;
    }
    ctx.supervise(TASK, None, |ctx| async move {
        let services = Services::default();
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = ctx.on_shutdown() => break,
                // Dropped at shutdown wherever it is: what was stored stays, the rest is fetched next time.
                r = async { tick.tick().await; reconcile(&ctx, &services, time::now()).await } => {
                    if let Err(e) = r {
                        tracing::warn!("land data: {e:#}");
                    }
                }
            }
            ctx.beat(TASK);
        }
    });
}

/// Fetch what the farm boundary needs and isn't stored. Without a boundary
/// nothing is asked of anyone, and what is stored stays. Only a database error
/// is an `Err`; a service's goes in its [`SourceState`].
pub async fn reconcile(ctx: &Ctx, services: &Services, now: DateTime<Utc>) -> anyhow::Result<()> {
    let Some(farm) = boundary(ctx).await? else { return Ok(()) };
    let Some(shape) = farm.geometry.polygon() else { return Ok(()) };
    let grid = match load_grid(ctx).await? {
        Some(g) if g.covers(&shape, grid::KEEP_MARGIN_M) => g,
        _ if now - farm.updated_at < chrono::Duration::seconds(SETTLE_S) => return Ok(()),
        _ => match Grid::covering(&shape) {
            Ok(g) => {
                replace_grid(ctx, Some(&g)).await?;
                g
            }
            Err(why) => {
                if states(ctx).await?.iter().any(|s| s.reason.as_deref() != Some(&why)) {
                    replace_grid(ctx, None).await?;
                    for s in Source::ALL {
                        set_status(ctx, s, Status::Unavailable, Some(&why)).await?;
                    }
                }
                return Ok(());
            }
        },
    };
    for state in states(ctx).await?.into_iter().filter(|s| s.due(now)) {
        let source = state.source;
        // A look for new passes or days over a full history isn't an import.
        if state.status != Status::Ready {
            set_status(ctx, source, Status::Importing, None).await?;
        }
        let done = match source {
            Source::Elevation => import_elevation(ctx, services, &grid).await,
            Source::Soil => import_soil(ctx, services, &grid).await,
            Source::Flood => import_flood(ctx, services, &grid).await,
            Source::Weather => import_weather(ctx, services, &grid, now).await,
            Source::Trees => import_trees(ctx, services, &grid).await,
            Source::Satellite => import_satellite(ctx, services, &grid, now).await,
        };
        match done {
            Ok(None) => set_status(ctx, source, Status::Ready, None).await?,
            Ok(Some(why)) => set_status(ctx, source, Status::Unavailable, Some(&why)).await?,
            Err(e) => {
                tracing::warn!("land data: {}: {e:#}", source.as_db());
                set_status(ctx, source, Status::Failed, Some(&format!("{e:#}"))).await?;
            }
        }
    }
    grass::refresh(ctx, &grid, now).await
}

/// `None` when done, or why the source has nothing here.
type Imported = anyhow::Result<Option<String>>;

fn f32_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

async fn put_layers(ctx: &Ctx, layers: Vec<(&str, Vec<u8>, Value)>) -> anyhow::Result<()> {
    let now = time::to_db(&time::now());
    let mut tx = op_core::store::begin_immediate(ctx.db()).await?;
    for (name, data, meta) in layers {
        sqlx::query("INSERT OR REPLACE INTO land_layers (name, data, meta, fetched_at) VALUES (?, ?, ?, ?)")
            .bind(name)
            .bind(data)
            .bind(meta.to_string())
            .bind(&now)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Share of the grid called wet: its cells with the highest wetness index.
const WETTEST: f64 = 0.1;

async fn import_elevation(ctx: &Ctx, services: &Services, g: &Grid) -> Imported {
    let z = sources::elevation(services, g).await?;
    if z.iter().all(|v| v.is_nan()) {
        return Ok(Some("USGS has no elevation for this ground (it covers the United States).".into()));
    }
    let grid = *g;
    let (z, t) = tokio::task::spawn_blocking(move || {
        let t = terrain::terrain(&z, grid.nx, grid.ny, grid.cell_m);
        (z, t)
    })
    .await?;
    let mut wet: Vec<f32> = t.wetness.iter().copied().filter(|v| v.is_finite()).collect();
    wet.sort_by(f32::total_cmp);
    let wet_from = wet[((wet.len() as f64 * (1.0 - WETTEST)) as usize).min(wet.len() - 1)];
    put_layers(
        ctx,
        vec![
            ("elevation", f32_blob(&z), json!({ "unit": "m" })),
            ("slope", f32_blob(&t.slope), json!({ "unit": "%" })),
            ("aspect", f32_blob(&t.aspect), json!({ "unit": "degrees from north the ground faces" })),
            ("wetness", f32_blob(&t.wetness), json!({ "unit": "topographic wetness index", "wet_from": wet_from })),
        ],
    )
    .await?;
    Ok(None)
}

#[derive(Serialize, Deserialize)]
struct SoilMeta {
    units: Vec<SoilUnit>,
}

async fn import_soil(ctx: &Ctx, services: &Services, g: &Grid) -> Imported {
    let Some(soil) = sources::soil(services, g).await? else {
        return Ok(Some("USDA has no soil survey for this ground (it covers the United States).".into()));
    };
    let data = soil.cells.iter().flat_map(|c| c.to_le_bytes()).collect();
    put_layers(ctx, vec![("soil", data, serde_json::to_value(SoilMeta { units: soil.units })?)]).await?;
    Ok(None)
}

#[derive(Serialize, Deserialize)]
struct FloodMeta {
    zones: Vec<FloodZone>,
}

async fn import_flood(ctx: &Ctx, services: &Services, g: &Grid) -> Imported {
    let Some(flood) = sources::flood(services, g).await? else {
        return Ok(Some("FEMA has no digital flood map for this ground.".into()));
    };
    let data = flood.cells.iter().flat_map(|c| c.to_le_bytes()).collect();
    put_layers(ctx, vec![("flood", data, serde_json::to_value(FloodMeta { zones: flood.zones })?)]).await?;
    Ok(None)
}

async fn import_weather(ctx: &Ctx, services: &Services, g: &Grid, now: DateTime<Utc>) -> Imported {
    let today = now.date_naive();
    let first = today - chrono::Months::new(12 * HISTORY_YEARS as u32);
    // From the last past day stored: a day that was still a forecast then is asked again.
    let last: Option<String> =
        sqlx::query_scalar("SELECT MAX(w.date) FROM land_weather w JOIN land_sources s ON s.source = 'weather' WHERE w.date < s.updated_at")
            .fetch_one(ctx.db())
            .await?;
    let from = last.map(|d| d.parse::<chrono::NaiveDate>()).transpose()?.map_or(first, |d| (d - chrono::Duration::days(1)).max(first));
    let days = sources::weather(services, g, from, today).await?;
    let mut tx = op_core::store::begin_immediate(ctx.db()).await?;
    for d in days {
        sqlx::query("INSERT OR REPLACE INTO land_weather (date, temp_min_c, temp_max_c, rain_mm, sun_mj_m2, et0_mm) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(d.date.to_string())
            .bind(d.temp_min_c)
            .bind(d.temp_max_c)
            .bind(d.rain_mm)
            .bind(d.sun_mj_m2)
            .bind(d.et0_mm)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM land_weather WHERE date < ?").bind(first.to_string()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(None)
}

async fn import_trees(ctx: &Ctx, services: &Services, g: &Grid) -> Imported {
    let Some(canopy) = sources::canopy(services, g).await? else {
        return Ok(Some("There is no map of trees for this ground.".into()));
    };
    let grid = *g;
    let found = tokio::task::spawn_blocking(move || trees::find(&canopy, &grid)).await?;
    trees::store(ctx, &found).await?;
    Ok(None)
}

const NO_INDEX: u8 = u8::MAX;

/// NDVI or NDTI as a byte.
fn index_code(v: f32) -> u8 {
    if v.is_nan() { NO_INDEX } else { ((v + 0.2) * 200.0).round().clamp(0.0, 254.0) as u8 }
}

fn index_value(c: u8) -> f32 {
    if c == NO_INDEX { f32::NAN } else { f32::from(c) / 200.0 - 0.2 }
}

async fn import_satellite(ctx: &Ctx, services: &Services, g: &Grid, now: DateTime<Utc>) -> Imported {
    // Once: the map doesn't change. Without it trees count as grass, as where there is no map, and it is asked for next time.
    if layer(ctx, g, "cover").await?.is_none() {
        match sources::cover(services, g).await {
            Ok(c) => put_layers(ctx, vec![("cover", f32_blob(&c), json!({ "unit": "ESA WorldCover 2021 class" }))]).await?,
            Err(e) => tracing::warn!("land data: no map of trees and buildings yet: {e:#}"),
        }
    }
    let today = now.date_naive();
    let first = today - chrono::Months::new(12 * HISTORY_YEARS as u32);
    // Images by day, newest first. A year a request, so no answer is cut off.
    let mut days: BTreeMap<String, Vec<Pass>> = BTreeMap::new();
    let mut to = today;
    while to > first {
        let from = (to - chrono::Months::new(12)).max(first);
        for p in sources::passes(services, g, from, to).await? {
            let day = days.entry(p.date.clone()).or_default();
            if !day.contains(&p) {
                day.push(p);
            }
        }
        to = from;
    }
    let stored: HashMap<String, String> = sqlx::query_as("SELECT date, items FROM land_scenes").fetch_all(ctx.db()).await?.into_iter().collect();
    // A day whose images changed (another tile arrived, or was processed again) is made again.
    let mut wanted: Vec<(String, String, Vec<Pass>)> = Vec::new();
    for (date, mut images) in days.into_iter().rev() {
        images.sort_by(|a, b| a.id.cmp(&b.id));
        let ids = json!(images.iter().map(|p| &p.id).collect::<Vec<_>>()).to_string();
        if stored.get(&date) != Some(&ids) {
            wanted.push((date, ids, images));
        }
    }
    let total = wanted.len();
    let (mut done, mut failed, mut why) = (0, 0, None);
    for batch in wanted.chunks(AT_ONCE) {
        let mut set = tokio::task::JoinSet::new();
        for (date, ids, images) in batch.iter().cloned() {
            let (services, g) = (services.clone(), *g);
            set.spawn(async move { (date, ids, day_look(&services, &g, &images).await) });
        }
        while let Some(res) = set.join_next().await {
            let (date, ids, look) = res?;
            match look {
                Ok(v) => put_scene(ctx, &date, &ids, &v).await?,
                Err(e) => {
                    failed += 1;
                    why = Some(format!("{e:#}"));
                }
            }
            done += 1;
        }
        sqlx::query("UPDATE land_sources SET done = ?, total = ? WHERE source = 'satellite' AND status = 'importing'")
            .bind(done)
            .bind(total as i64)
            .execute(ctx.db())
            .await?;
        ctx.beat(TASK);
        // Hours of passes for ground the farm no longer has help nobody.
        let still = boundary(ctx).await?.and_then(|b| b.geometry.polygon()).is_none_or(|b| g.covers(&b, grid::KEEP_MARGIN_M));
        anyhow::ensure!(still, "the farm boundary changed");
    }
    if let Some(why) = why {
        anyhow::bail!("{failed} of {total} satellite passes didn't come: {why}");
    }
    sqlx::query("DELETE FROM land_scenes WHERE date < ?").bind(first.to_string()).execute(ctx.db()).await?;
    Ok(None)
}

/// What one day's pass saw: each cell from the first image that saw it clear.
async fn day_look(services: &Services, g: &Grid, images: &[Pass]) -> anyhow::Result<Look> {
    let mut out = Look { ndvi: vec![f32::NAN; g.len()], ndti: vec![f32::NAN; g.len()] };
    // Latest processing first.
    for p in images.iter().rev() {
        let l = sources::look(services, g, p).await?;
        for c in 0..g.len() {
            if out.ndvi[c].is_nan() {
                (out.ndvi[c], out.ndti[c]) = (l.ndvi[c], l.ndti[c]);
            }
        }
        if out.ndvi.iter().all(|v| !v.is_nan()) {
            break;
        }
    }
    Ok(out)
}

async fn put_scene(ctx: &Ctx, date: &str, items: &str, look: &Look) -> anyhow::Result<()> {
    let clear = look.ndvi.iter().filter(|v| !v.is_nan()).count() as f64 / look.ndvi.len().max(1) as f64;
    let data = |v: &[f32]| -> Option<Vec<u8>> { (clear > 0.0).then(|| v.iter().map(|v| index_code(*v)).collect()) };
    sqlx::query("INSERT OR REPLACE INTO land_scenes (date, items, clear, ndvi, ndti, fetched_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(date)
        .bind(items)
        .bind(clear)
        .bind(data(&look.ndvi))
        .bind(data(&look.ndti))
        .bind(time::to_db(&time::now()))
        .execute(ctx.db())
        .await?;
    Ok(())
}

/// A stored layer's values and meta. Anything but one value a cell is a fault.
async fn layer(ctx: &Ctx, g: &Grid, name: &str) -> anyhow::Result<Option<(Vec<f32>, Value)>> {
    let Some(r) = sqlx::query("SELECT data, meta FROM land_layers WHERE name = ?").bind(name).fetch_optional(ctx.db()).await? else { return Ok(None) };
    let (data, meta): (Vec<u8>, String) = (r.try_get("data")?, r.try_get("meta")?);
    let values: Vec<f32> = if matches!(name, "soil" | "flood") {
        // Both keep an index into their meta's list, and the same code for none.
        const { assert!(sources::NO_SOIL == sources::NO_ZONE) };
        data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).map(|v| if v == sources::NO_SOIL { f32::NAN } else { f32::from(v) }).collect()
    } else {
        data.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    };
    anyhow::ensure!(values.len() == g.len(), "land layer {name} has {} values for {} cells", values.len(), g.len());
    Ok(Some((values, serde_json::from_str(&meta)?)))
}

/// One day's NDVI.
async fn scene(ctx: &Ctx, g: &Grid, date: &str) -> anyhow::Result<Option<Vec<f32>>> {
    Ok(look(ctx, g, date).await?.map(|l| l.ndvi))
}

/// What the pass of one day saw, or `None` when nothing was clear. A scene
/// still waiting for its NDTI has it unknown.
async fn look(ctx: &Ctx, g: &Grid, date: &str) -> anyhow::Result<Option<Look>> {
    let row: Option<(Option<Vec<u8>>, Option<Vec<u8>>)> =
        sqlx::query_as("SELECT ndvi, ndti FROM land_scenes WHERE date = ?").bind(date).fetch_optional(ctx.db()).await?;
    let Some((Some(ndvi), ndti)) = row else { return Ok(None) };
    let values = |data: Vec<u8>| -> anyhow::Result<Vec<f32>> {
        anyhow::ensure!(data.len() == g.len(), "satellite pass {date} has {} values for {} cells", data.len(), g.len());
        Ok(data.into_iter().map(index_value).collect())
    };
    Ok(Some(Look { ndvi: values(ndvi)?, ndti: ndti.map_or_else(|| Ok(vec![f32::NAN; g.len()]), values)? }))
}

/// The decision context's `land`: what is known of each paddock's ground, or
/// null before anything is imported.
pub async fn for_context(ctx: &Ctx, paddocks: &[op_core::Paddock], now: DateTime<Utc>) -> anyhow::Result<Value> {
    let areas: Vec<(String, Polygon)> = paddocks.iter().map(|p| (p.id.clone(), p.geometry.clone())).collect();
    let found = describe(ctx, &areas, now, false).await?;
    if found.is_empty() {
        return Ok(Value::Null);
    }
    let mut v = json!({ "paddocks": found, "notes": area::NOTES });
    if let Some(about) = grass::about(ctx).await? {
        v["grass_model"] = about;
    }
    Ok(v)
}

/// The decision context's `map_features`: what is drawn on the map and in
/// effect, but no-go zones (in `farm_rules`) and the farm boundary.
pub async fn features_for_context(ctx: &Ctx, now: DateTime<Utc>) -> anyhow::Result<Vec<Value>> {
    Ok(list_features(ctx, None, None, Some(now))
        .await?
        .into_iter()
        .filter(|f| !matches!(f.kind, FeatureKind::NoGo | FeatureKind::FarmBoundary))
        .map(|f| {
            let mut v = json!({ "id": f.id, "kind": f.kind, "geometry": f.geometry });
            for (k, x) in [("name", json!(f.name)), ("paddock_id", json!(f.paddock_id)), ("notes", json!(f.notes))] {
                if !x.is_null() {
                    v[k] = x;
                }
            }
            if f.props.as_object().is_some_and(|p| !p.is_empty()) {
                v["props"] = f.props;
            }
            v
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_survives_storage() {
        for v in [-0.2f32, 0.0, 0.281, 0.85, 1.0] {
            assert!((index_value(index_code(v)) - v).abs() <= 0.0026, "{v}");
        }
        assert!(index_value(index_code(f32::NAN)).is_nan());
        assert_eq!(index_code(-1.0), 0, "never the unknown code");
    }
}
