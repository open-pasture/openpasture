//! What the land data says about a piece of ground: a paddock, or any shape.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use op_core::{Ctx, Polygon};
use serde::Serialize;

use super::grid::Grid;
use super::sources::{FloodZone, SoilUnit, no_grass};
use super::{FloodMeta, HISTORY_YEARS, SoilMeta, grass, layer, load_grid, scene};
use crate::calc;

/// Steeper than this (percent): cattle graze it less and water runs off it.
const STEEP_PCT: f32 = 15.0;
/// A pass counts for an area it saw at least this share of.
const MIN_CLEAR: f64 = 0.5;
/// Recent passes listed.
const RECENT_DAYS: i64 = 90;
/// "This time of year": within this many days of today's date in past years.
const SEASON_DAYS: i64 = 15;

/// How to read the numbers, for an agent.
pub const NOTES: [&str; 10] = [
    "ndvi is how green the ground looked from space (about 0.15 bare or dormant, 0.8 dense growth). It is not grass height or mass. A fresh field note or measured height beats it.",
    "usual_ndvi is the same ground within 15 days of today's date in the last three years. Well under it means behind a normal year.",
    "wet_share is the part in the lowest-lying, most water-gathering tenth of the farm, from the terrain alone. It says where to look after rain, not that it is wet now.",
    "flood lists FEMA's zones by share: high is under water in the flood with a 1 % chance each year (floodway is its current), moderate up to a 0.2 % chance or behind a levee. Empty with flood imported means minimal hazard. Small creeks are often not mapped; soils' flooding says more there.",
    "soils' production_kg_ha_yr is USDA's estimate of rangeland's whole growth in a normal year, and pasture_kg_ha_yr of what a pasture or hay field here yields in one. Neither is standing grass.",
    "grass is a model's estimate of standing dry matter (kg/ha, green and dead together), made from weather, soil, where the collars were, logged hay, and what each satellite pass saw: greenness, and in infrared all that stands, so grazing nobody recorded still shows. What really stands is between likely_low_kg_ha and likely_high_kg_ha four times in five, by plots measured in Colorado; no humid pasture was there to check. Plan on the low end when running short would hurt. A measured height beats it and narrows the range.",
    "grass is per hectare of open ground only. Multiply by grass.open_share of the paddock's area for what there is in all: the rest is trees, buildings or water on a 2021 map, and grass under open woods isn't counted.",
    "grass.above_residual_kg_ha is what stands over a 3 inch residual. grass.in_a_week_kg_ha is with the forecast weather and nothing grazing. When grass_model.check.beats_no_change is false, its growth and that week ahead are no better than assuming no change. p10 is where the poorest tenth starts: grazed-down patches show there first.",
    "The model can't see: what was grazed, cut or burned since the last clear pass, unless it is on record; rain that fell on one side of the farm only, weeds or brush (they count as grass). Wet ground reads somewhat high.",
    "A missing section means that data isn't imported or doesn't cover the ground.",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AreaLand {
    /// Share of the area the grid covers.
    pub covered: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terrain: Option<AreaTerrain>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub soils: Vec<AreaSoil>,
    /// FEMA's zones, worst first; empty where the hazard is minimal, `None` before the map is imported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flood: Option<Vec<AreaFlood>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub greenness: Option<Greenness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grass: Option<AreaGrass>,
}

/// Standing grass by the model ([`grass`]), kg of dry matter a hectare.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AreaGrass {
    pub date: String,
    /// Share of the area that can grow it: the rest is trees, buildings or
    /// water, and every other number here is a hectare of the open ground.
    pub open_share: f64,
    pub standing_kg_ha: f64,
    /// Four times in five what really stands is between these.
    pub likely_low_kg_ha: f64,
    pub likely_high_kg_ha: f64,
    pub p10: f64,
    pub p90: f64,
    /// Over the residual the grazing signals leave standing.
    pub above_residual_kg_ha: f64,
    pub green_share: f64,
    /// A day, over the last week.
    pub growth_kg_ha_day: f64,
    /// Over the last week.
    pub eaten_kg_ha_week: f64,
    /// Share of the water the soil can hold.
    pub soil_water_share: f64,
    /// `cold`, `heat` or `dry soil`, when one keeps it from growing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_a_week_kg_ha: Option<f64>,
    /// `[date, standing]`, oldest first, into the forecast.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<(String, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AreaTerrain {
    pub elevation_min_m: f64,
    pub elevation_max_m: f64,
    pub slope_mean_pct: f64,
    /// Share steeper than 15 %.
    pub steep_share: f64,
    /// Share facing each way; the rest of 1 is `flat`.
    pub faces: BTreeMap<&'static str, f64>,
    pub wet_share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AreaSoil {
    pub share: f64,
    #[serde(flatten)]
    pub unit: SoilUnit,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AreaFlood {
    pub share: f64,
    #[serde(flatten)]
    pub zone: FloodZone,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Greenness {
    /// The latest pass that saw at least half of the area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<Seen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_ndvi: Option<f64>,
    /// Passes `usual_ndvi` is the mean of.
    pub usual_passes: usize,
    /// The last 90 days, newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<Seen>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Seen {
    pub date: String,
    pub ndvi: f64,
    /// The poorest and best tenth of the area start here: how uneven it is.
    pub p10: f64,
    pub p90: f64,
    /// Share of the area seen clear.
    pub clear: f64,
}

fn round(v: f64, digits: usize) -> f64 {
    crate::calc::round(v, digits)
}

fn known(layer: &[f32], cells: &[usize]) -> Vec<f64> {
    cells.iter().map(|c| f64::from(layer[*c])).filter(|v| !v.is_nan()).collect()
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

fn seen(date: &str, ndvi: &[f32], cells: &[usize]) -> Option<Seen> {
    let mut v = known(ndvi, cells);
    let clear = v.len() as f64 / cells.len() as f64;
    if v.is_empty() || clear < MIN_CLEAR {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| round(v[((v.len() - 1) as f64 * q).round() as usize], 2);
    Some(Seen { date: date.to_owned(), ndvi: round(mean(&v), 3), p10: at(0.1), p90: at(0.9), clear: round(clear, 2) })
}

/// Whether `date` falls near today's date in an earlier year.
fn same_season(date: NaiveDate, today: NaiveDate) -> bool {
    (1..=HISTORY_YEARS as u32).filter_map(|y| today.checked_sub_months(chrono::Months::new(12 * y))).any(|then| (date - then).num_days().abs() <= SEASON_DAYS)
}

/// Each area by its id; areas off the grid are left out, and all are before
/// anything is imported. `recent` lists the season's passes, not just the latest.
pub async fn describe(ctx: &Ctx, areas: &[(String, Polygon)], now: DateTime<Utc>, recent: bool) -> anyhow::Result<BTreeMap<String, AreaLand>> {
    let Some(g) = load_grid(ctx).await? else { return Ok(BTreeMap::new()) };
    let cells: Vec<(&str, Vec<usize>, f64)> = areas
        .iter()
        .map(|(id, p)| {
            let c = g.cells_of(p);
            let covered = (c.len() as f64 * g.cell_m * g.cell_m / 10_000.0 / p.area_ha().max(1e-9)).min(1.0);
            // A cell's worth of rounding at the edges isn't missing ground.
            (id.as_str(), c, if g.covers(p, 0.0) { 1.0 } else { round(covered, 2) })
        })
        .filter(|(_, c, _)| !c.is_empty())
        .collect();
    let mut out: BTreeMap<String, AreaLand> = cells
        .iter()
        .map(|(id, _, covered)| ((*id).to_owned(), AreaLand { covered: *covered, terrain: None, soils: vec![], flood: None, greenness: None, grass: None }))
        .collect();

    let terrain = (layer(ctx, &g, "elevation").await?, layer(ctx, &g, "slope").await?, layer(ctx, &g, "aspect").await?, layer(ctx, &g, "wetness").await?);
    if let (Some((z, _)), Some((slope, _)), Some((aspect, _)), Some((wet, meta))) = terrain {
        let wet_from = meta["wet_from"].as_f64().unwrap_or(f64::INFINITY);
        for (id, c, _) in &cells {
            out.entry((*id).to_owned()).and_modify(|a| a.terrain = area_terrain(&z, &slope, &aspect, &wet, wet_from, c));
        }
    }
    if let Some((soil, meta)) = layer(ctx, &g, "soil").await? {
        let units = serde_json::from_value::<SoilMeta>(meta)?.units;
        for (id, c, _) in &cells {
            out.entry((*id).to_owned()).and_modify(|a| a.soils = area_soils(&soil, &units, c));
        }
    }
    if let Some((flood, meta)) = layer(ctx, &g, "flood").await? {
        let zones = serde_json::from_value::<FloodMeta>(meta)?.zones;
        for (id, c, _) in &cells {
            out.entry((*id).to_owned()).and_modify(|a| a.flood = Some(area_flood(&flood, &zones, c)));
        }
    }
    for (id, greenness) in greenness(ctx, &g, &cells, now, recent).await? {
        out.entry(id).and_modify(|a| a.greenness = Some(greenness));
    }
    for (id, grass) in area_grass(ctx, &g, &cells, recent).await? {
        out.entry(id).and_modify(|a| a.grass = Some(grass));
    }
    Ok(out)
}

fn area_terrain(z: &[f32], slope: &[f32], aspect: &[f32], wet: &[f32], wet_from: f64, cells: &[usize]) -> Option<AreaTerrain> {
    let (heights, slopes) = (known(z, cells), known(slope, cells));
    if heights.is_empty() || slopes.is_empty() {
        return None;
    }
    let n = slopes.len() as f64;
    let mut faces: BTreeMap<&'static str, f64> = BTreeMap::new();
    for deg in known(aspect, cells) {
        *faces.entry(["north", "east", "south", "west"][((deg + 45.0) / 90.0) as usize % 4]).or_default() += 1.0 / n;
    }
    let flat = (1.0 - faces.values().sum::<f64>()).max(0.0);
    faces.insert("flat", flat);
    faces.retain(|_, v| {
        *v = round(*v, 2);
        *v > 0.0
    });
    let share = |v: Vec<f64>, f: &dyn Fn(f64) -> bool| round(v.iter().filter(|x| f(**x)).count() as f64 / v.len().max(1) as f64, 2);
    Some(AreaTerrain {
        elevation_min_m: round(heights.iter().copied().fold(f64::INFINITY, f64::min), 1),
        elevation_max_m: round(heights.iter().copied().fold(f64::NEG_INFINITY, f64::max), 1),
        slope_mean_pct: round(mean(&slopes), 1),
        steep_share: share(slopes, &|v| v > f64::from(STEEP_PCT)),
        faces,
        wet_share: share(known(wet, cells), &|v| v >= wet_from),
    })
}

/// The share of the area each index of a list layer has; slivers under 1 % left out.
fn shares(layer: &[f32], cells: &[usize]) -> Vec<(usize, f64)> {
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    for v in known(layer, cells) {
        *counts.entry(v as usize).or_default() += 1;
    }
    counts.into_iter().map(|(i, n)| (i, round(n as f64 / cells.len() as f64, 2))).filter(|(_, share)| *share >= 0.01).collect()
}

/// Zones by how bad they are, worst first.
fn area_flood(flood: &[f32], zones: &[FloodZone], cells: &[usize]) -> Vec<AreaFlood> {
    let mut out: Vec<AreaFlood> = shares(flood, cells).into_iter().filter_map(|(i, share)| Some(AreaFlood { share, zone: zones.get(i)?.clone() })).collect();
    out.sort_by(|a, b| b.zone.cmp(&a.zone));
    out
}

/// Soils by share of the area, largest first.
fn area_soils(soil: &[f32], units: &[SoilUnit], cells: &[usize]) -> Vec<AreaSoil> {
    let mut out: Vec<AreaSoil> = shares(soil, cells).into_iter().filter_map(|(u, share)| Some(AreaSoil { share, unit: units.get(u)?.clone() })).collect();
    out.sort_by(|a, b| b.share.total_cmp(&a.share));
    out
}

/// Water left under this share holds growth back by half or more.
const DRY: f64 = 0.25;

async fn area_grass(ctx: &Ctx, g: &Grid, cells: &[(&str, Vec<usize>, f64)], list: bool) -> anyhow::Result<BTreeMap<String, AreaGrass>> {
    let mut today = Vec::new();
    for name in grass::TODAY {
        let Some(l) = layer(ctx, g, name).await? else { return Ok(BTreeMap::new()) };
        today.push(l);
    }
    let meta = today[0].1.clone();
    let cover = layer(ctx, g, "cover").await?.map(|l| l.0);
    let date = meta["date"].as_str().unwrap_or_default().to_owned();
    let mut out = BTreeMap::new();
    for (id, c, _) in cells {
        let mut standing = known(&today[0].0, c);
        // Ground past the fence has no grass of ours to speak of.
        let shut = cover.as_ref().map_or(0, |v| c.iter().filter(|x| no_grass(v[**x])).count());
        if (standing.len() + shut) * 2 < c.len() || standing.is_empty() {
            continue;
        }
        standing.sort_by(f64::total_cmp);
        let at = |q: f64| round(standing[((standing.len() - 1) as f64 * q).round() as usize], 0);
        let of = |i: usize, digits: usize| round(mean(&known(&today[i].0, c)), digits);
        let water = of(4, 2);
        let residual = calc::DEFAULT_RESIDUAL_INCHES * calc::KG_DM_PER_HA_PER_INCH;
        let over: Vec<f64> = standing.iter().map(|v| (v - residual).max(0.0)).collect();
        // Cells are off together, not each its own way: the mean is no surer than they are.
        let doubted = |by: f64| {
            let v: Vec<f64> = c.iter().map(|x| f64::from(today[0].0[*x]) * (1.0 + by * f64::from(today[5].0[*x]))).filter(|v| !v.is_nan()).collect();
            round(mean(&v), 0)
        };
        let green: f64 = c.iter().map(|x| f64::from(today[0].0[*x] * today[1].0[*x])).filter(|v| !v.is_nan()).sum();
        let grass = AreaGrass {
            date: date.clone(),
            open_share: round(1.0 - shut as f64 / c.len() as f64, 2),
            standing_kg_ha: round(mean(&standing), 0),
            likely_low_kg_ha: doubted(grass::model::LOW - 1.0),
            likely_high_kg_ha: doubted(grass::model::HIGH - 1.0),
            p10: at(0.1),
            p90: at(0.9),
            above_residual_kg_ha: round(mean(&over), 0),
            green_share: round(green / standing.iter().sum::<f64>().max(1.0), 2),
            growth_kg_ha_day: of(2, 1),
            eaten_kg_ha_week: of(3, 0),
            soil_water_share: water,
            held_by: meta["weather_holds"].as_str().or((water < DRY).then_some("dry soil")).map(str::to_owned),
            in_a_week_kg_ha: None,
            days: vec![],
        };
        out.insert((*id).to_owned(), grass);
    }
    let dates = grass::frame_dates(ctx).await?;
    let ahead = dates.last().filter(|d| **d > date).cloned();
    for day in if list { dates } else { ahead.iter().cloned().collect() } {
        let Some(v) = grass::frame(ctx, g, "grass", &day).await? else { continue };
        for (id, c, _) in cells {
            let Some(a) = out.get_mut(*id) else { continue };
            let kg = round(mean(&known(&v, c)), 0);
            if Some(&day) == ahead.as_ref() {
                a.in_a_week_kg_ha = Some(kg);
            }
            if list {
                a.days.push((day.clone(), kg));
            }
        }
    }
    Ok(out)
}

/// One pass in memory at a time: a big farm's history is hundreds of megabytes.
async fn greenness(ctx: &Ctx, g: &Grid, cells: &[(&str, Vec<usize>, f64)], now: DateTime<Utc>, recent: bool) -> anyhow::Result<BTreeMap<String, Greenness>> {
    let today = now.date_naive();
    let since = today - Duration::days(RECENT_DAYS);
    let dates: Vec<String> = sqlx::query_scalar("SELECT date FROM land_scenes WHERE clear > 0 ORDER BY date DESC").fetch_all(ctx.db()).await?;
    let mut found: BTreeMap<String, (Vec<Seen>, Vec<f64>)> = BTreeMap::new();
    for date in dates {
        let day: NaiveDate = date.parse()?;
        let is_recent = day >= since;
        // Without the list, passes older than each area's latest aren't needed.
        let need_recent = is_recent && (recent || cells.iter().any(|(id, ..)| found.get(*id).is_none_or(|f| f.0.is_empty())));
        let season = same_season(day, today);
        if !need_recent && !season {
            continue;
        }
        let Some(ndvi) = scene(ctx, g, &date).await? else { continue };
        for (id, c, _) in cells {
            let Some(s) = seen(&date, &ndvi, c) else { continue };
            let f = found.entry((*id).to_owned()).or_default();
            if season {
                f.1.push(s.ndvi);
            }
            if is_recent && (recent || f.0.is_empty()) {
                f.0.push(s);
            }
        }
    }
    Ok(found
        .into_iter()
        .map(|(id, (seen, usual))| {
            let g = Greenness {
                latest: seen.first().cloned(),
                usual_ndvi: (!usual.is_empty()).then(|| round(mean(&usual), 3)),
                usual_passes: usual.len(),
                recent: if recent { seen } else { vec![] },
            };
            (id, g)
        })
        .collect())
}

/// A satellite pass further than this from the day asked about says nothing of it.
const NEAR_DAYS: i64 = 30;

/// What the farm's own data says of an area on one day.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AreaDay {
    /// The nearest pass that saw at least half of it, and how many days after (or before, negative) the day it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_days_away: Option<i64>,
    /// The grass model's estimate for that day, kg of dry matter a hectare.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing_kg_ha: Option<f64>,
    /// The farm's weather that day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<DayWeather>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayWeather {
    pub temp_min_c: f64,
    pub temp_max_c: f64,
    pub rain_mm: f64,
    /// That day and the 29 before it.
    pub rain_30_days_mm: f64,
}

impl DayWeather {
    /// From `(date, low, high, rain)`, newest first, starting on `day`. Only
    /// over a whole month of days: a sum of half of them would read as a dry spell.
    pub fn of(day: NaiveDate, days: &[(String, f64, f64, f64)]) -> Option<Self> {
        let (date, temp_min_c, temp_max_c, rain_mm) = days.first()?;
        (*date == day.to_string() && days.len() == WEATHER_DAYS as usize).then(|| Self {
            temp_min_c: round(*temp_min_c, 1),
            temp_max_c: round(*temp_max_c, 1),
            rain_mm: round(*rain_mm, 1),
            rain_30_days_mm: round(days.iter().map(|d| d.3).sum(), 1),
        })
    }
}

const WEATHER_DAYS: i64 = 30;

/// A day's weather from the farm's own import, which goes back [`super::HISTORY_YEARS`].
pub async fn day_weather(ctx: &Ctx, day: NaiveDate) -> anyhow::Result<Option<DayWeather>> {
    let days: Vec<(String, f64, f64, f64)> =
        sqlx::query_as("SELECT date, temp_min_c, temp_max_c, rain_mm FROM land_weather WHERE date BETWEEN ? AND ? ORDER BY date DESC")
            .bind((day - Duration::days(WEATHER_DAYS - 1)).to_string())
            .bind(day.to_string())
            .fetch_all(ctx.db())
            .await?;
    Ok(DayWeather::of(day, &days))
}

pub async fn on_day(ctx: &Ctx, area: &Polygon, day: NaiveDate) -> anyhow::Result<AreaDay> {
    let mut out = AreaDay::default();
    let Some(g) = load_grid(ctx).await? else { return Ok(out) };
    let cells = g.cells_of(area);
    if cells.is_empty() {
        return Ok(out);
    }
    let passes: Vec<String> = sqlx::query_scalar("SELECT date FROM land_scenes WHERE clear > 0 AND date BETWEEN ? AND ?")
        .bind((day - Duration::days(NEAR_DAYS)).to_string())
        .bind((day + Duration::days(NEAR_DAYS)).to_string())
        .fetch_all(ctx.db())
        .await?;
    let mut near: Vec<(i64, String)> = passes.into_iter().filter_map(|d| Some(((d.parse::<NaiveDate>().ok()? - day).num_days(), d))).collect();
    near.sort_by_key(|(away, _)| away.abs());
    for (away, date) in near {
        let Some(ndvi) = scene(ctx, &g, &date).await? else { continue };
        if let Some(s) = seen(&date, &ndvi, &cells) {
            (out.seen, out.seen_days_away) = (Some(s), Some(away));
            break;
        }
    }
    if let Some(v) = grass::frame(ctx, &g, "grass", &day.to_string()).await? {
        let kg = known(&v, &cells);
        out.standing_kg_ha = (!kg.is_empty()).then(|| round(mean(&kg), 0));
    }
    out.weather = day_weather(ctx, day).await?;
    Ok(out)
}

/// FEMA's flood zones in each area; empty before the map is imported or where it has none.
pub async fn flood(ctx: &Ctx, areas: &[(String, Polygon)]) -> anyhow::Result<BTreeMap<String, Vec<AreaFlood>>> {
    let Some(g) = load_grid(ctx).await? else { return Ok(BTreeMap::new()) };
    let Some((flood, meta)) = layer(ctx, &g, "flood").await? else { return Ok(BTreeMap::new()) };
    let zones = serde_json::from_value::<FloodMeta>(meta)?.zones;
    Ok(areas
        .iter()
        .filter_map(|(id, p)| {
            let cells = g.cells_of(p);
            (!cells.is_empty()).then(|| (id.clone(), area_flood(&flood, &zones, &cells)))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_cross_the_new_year() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        // fixed-date: pure calendar math, never meets the clock
        let today = d("2020-01-05");
        assert!(same_season(d("2018-12-28"), today));
        assert!(same_season(d("2018-01-15"), today));
        assert!(!same_season(d("2019-12-28"), today), "this winter isn't a past year");
        assert!(!same_season(d("2019-07-01"), today));
    }

    #[test]
    fn a_pass_that_saw_little_of_the_area_says_nothing() {
        let n = f32::NAN;
        assert!(seen("x", &[0.5, n, n, n], &[0, 1, 2, 3]).is_none());
        let s = seen("x", &[0.5, 0.7, n, 0.6], &[0, 1, 2, 3]).unwrap();
        assert_eq!((s.ndvi, s.clear), (0.6, 0.75));
    }
}
