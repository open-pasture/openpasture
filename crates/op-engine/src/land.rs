//! Land reports: what the daily decision reads about a paddock. Ported from
//! the kit's `land/`. Weather comes from Open-Meteo; drought and flood zones
//! are what the farm has on record ([`on_record`]); the rest is unavailable,
//! and says where to look instead. Reports are cached in SQLite
//! (`land_reports`) and reused for six hours.
//!
//! A report is JSON in the kit's contract shape:
//! `{ report_id, paddock_id, source, as_of, geometry, sections: { name: { status: "ok", ...data, sources } | { status: "unavailable", reason } } }`.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use op_core::{Ctx, Paddock, Polygon, time};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sqlx::Row;

pub const MAX_AGE_HOURS: i64 = 6;
const SOURCE: &str = "open_data";
const OPEN_METEO_URL: &str = "https://api.open-meteo.com/v1/forecast";
/// Snow deeper than this hides the grass from imagery: forage only from a measured height.
pub const SNOW_DEPTH_CM: f64 = 2.0;
/// A mean air temperature below this over the last [`DORMANT_DAYS`] days: grass is dormant.
pub const DORMANT_MEAN_C: f64 = 5.0;
pub const DORMANT_DAYS: usize = 7;

/// The sections a decision asks for (kit `DEFAULT_DECISION_SECTIONS`).
pub fn decision_sections() -> Value {
    json!({
        "weather": { "history_days": 30, "forecast_days": 7 },
        "imagery": { "latest": true, "history_days": 90, "products": ["ndvi"] },
        "climate": { "include": ["drought"] },
        "water": { "include": ["floodplain"] },
    })
}

/// Section data when `status` is ok, without status/sources/reason.
pub fn ok_section<'a>(report: &'a Value, name: &str) -> Option<Map<String, Value>> {
    let s = report.get("sections")?.get(name)?.as_object()?;
    if s.get("status").and_then(Value::as_str) != Some("ok") {
        return None;
    }
    Some(s.iter().filter(|(k, _)| !matches!(k.as_str(), "status" | "sources" | "reason")).map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// All ok sections as name -> data (null for unavailable), for `calc::risk_flags`.
pub fn section_data(report: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(sections) = report.get("sections").and_then(Value::as_object) {
        for name in sections.keys() {
            out.insert(name.clone(), ok_section(report, name).map(Value::Object).unwrap_or(Value::Null));
        }
    }
    out
}

fn round6(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => json!(crate::calc::round(n.as_f64().unwrap_or_default(), 6)),
        Value::Array(a) => Value::Array(a.iter().map(round6).collect()),
        other => other.clone(),
    }
}

/// Key over geometry and requested sections (kit `LandReportRequest.cache_key`).
pub fn cache_key(geometry: &Polygon, sections: &Value) -> String {
    let geometry = serde_json::to_value(geometry).unwrap_or_default();
    let geometry = json!({ "type": geometry["type"], "coordinates": round6(&geometry["coordinates"]) });
    let material = json!({ "buffer_meters": null, "geometry": geometry, "sections": sections }).to_string();
    let digest = Sha256::digest(material.as_bytes());
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn unavailable(reason: impl Into<String>) -> Value {
    json!({ "status": "unavailable", "reason": reason.into() })
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(60)).build().unwrap_or_default()
}

/// Latest cached report for the paddock, any age.
pub async fn latest(ctx: &Ctx, paddock_id: &str) -> anyhow::Result<Option<Value>> {
    let row = sqlx::query("SELECT report FROM land_reports WHERE paddock_id = ? ORDER BY as_of DESC LIMIT 1").bind(paddock_id).fetch_optional(ctx.db()).await?;
    Ok(row.map(|r| serde_json::from_str(&r.get::<String, _>(0))).transpose()?)
}

/// The report for a paddock: a cached one within six hours, else a fresh fetch
/// (saved). Returns `(report, from_cache)`. Never fails for provider errors;
/// those come back as unavailable sections.
pub async fn report_for_paddock(ctx: &Ctx, paddock: &Paddock, refresh: bool) -> anyhow::Result<(Value, bool)> {
    let sections = decision_sections();
    let key = cache_key(&paddock.geometry, &sections);
    let now = time::now();
    let own = on_record(ctx, std::slice::from_ref(paddock)).await?.remove(&paddock.id).unwrap_or_default();
    if !refresh {
        let since = time::to_db(&(now - chrono::Duration::hours(MAX_AGE_HOURS)));
        let row = sqlx::query("SELECT report FROM land_reports WHERE cache_key = ? AND as_of >= ? ORDER BY as_of DESC LIMIT 1")
            .bind(&key)
            .bind(since)
            .fetch_optional(ctx.db())
            .await?;
        if let Some(r) = row {
            let mut report: Value = serde_json::from_str(&r.get::<String, _>(0))?;
            report["paddock_id"] = json!(paddock.id);
            fill(&mut report["sections"], own);
            return Ok((report, true));
        }
    }
    let mut report = json!({
        "report_id": op_core::id::new_id("lr"),
        "paddock_id": paddock.id,
        "source": SOURCE,
        "as_of": time::to_db(&now),
        "geometry": paddock.geometry,
        "sections": open_data(&paddock.geometry, &sections).await,
    });
    fill(&mut report["sections"], own);
    save(ctx, &report, Some(&paddock.id), &key, SOURCE, now).await?;
    Ok((report, false))
}

async fn save(ctx: &Ctx, report: &Value, paddock_id: Option<&str>, key: &str, source: &str, as_of: DateTime<Utc>) -> anyhow::Result<()> {
    sqlx::query("INSERT OR REPLACE INTO land_reports (id, paddock_id, cache_key, source, as_of, report, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(report["report_id"].as_str().unwrap_or_default())
        .bind(paddock_id)
        .bind(key)
        .bind(source)
        .bind(time::to_db(&as_of))
        .bind(report.to_string())
        .bind(time::to_db(&time::now()))
        .execute(ctx.db())
        .await?;
    Ok(())
}

/// Ground counts as in a floodplain from this share of the paddock: a corner of it doesn't.
const FLOODPLAIN_SHARE: f64 = 0.1;

/// The sections the farm has on record already, by paddock id: drought from
/// the land library, flood zones from the farm's land data. Asks nobody.
pub async fn on_record(ctx: &Ctx, paddocks: &[Paddock]) -> anyhow::Result<BTreeMap<String, Map<String, Value>>> {
    use crate::land_data::sources::FloodKind;
    let mut out: BTreeMap<String, Map<String, Value>> = paddocks.iter().map(|p| (p.id.clone(), Map::new())).collect();
    if let Some(drought) = crate::library::drought(ctx).await? {
        let source = json!([{ "provider": "droughtmonitor.unl.edu", "retrieved_at": drought["asked_at"], "resolution": "county" }]);
        for s in out.values_mut() {
            s.insert("climate".into(), json!({ "status": "ok", "drought": drought, "sources": source }));
        }
    }
    let areas: Vec<(String, Polygon)> = paddocks.iter().map(|p| (p.id.clone(), p.geometry.clone())).collect();
    for (id, zones) in crate::land_data::flood(ctx, &areas).await? {
        let wet: f64 = zones.iter().filter(|z| z.zone.kind >= FloodKind::High).map(|z| z.share).sum();
        let floodplain = json!({ "in_floodplain": wet >= FLOODPLAIN_SHARE, "share": crate::calc::round(wet, 3), "zone": zones.first().map(|z| &z.zone.zone) });
        if let Some(s) = out.get_mut(&id) {
            s.insert("water".into(), json!({ "status": "ok", "floodplain": floodplain, "sources": [{ "provider": "hazards.fema.gov" }] }));
        }
    }
    Ok(out)
}

/// What is on record now fills the sections a report doesn't have: it may be hours older.
fn fill(sections: &mut Value, own: Map<String, Value>) {
    for (name, section) in own {
        if sections[&name]["status"] != "ok" {
            sections[&name] = section;
        }
    }
}

fn names(sections: &Value) -> impl Iterator<Item = String> + '_ {
    sections.as_object().into_iter().flat_map(|m| m.keys().cloned())
}

// Open data (kit open_data.py + ingestion/weather.py).

async fn open_data(geometry: &Polygon, sections: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for name in names(sections) {
        let section = match name.as_str() {
            "weather" => {
                let opts = &sections["weather"];
                let history = opts["history_days"].as_i64().unwrap_or(30);
                let forecast = opts["forecast_days"].as_i64().unwrap_or(7);
                match geometry.centroid() {
                    Some([lon, lat]) => match open_meteo(lon, lat, history, forecast).await {
                        Ok(v) => v,
                        Err(e) => {
                            tracing::warn!("Open-Meteo weather fallback failed: {e}");
                            unavailable(format!("Weather lookup failed: {e}"))
                        }
                    },
                    None => unavailable("The paddock has no usable geometry."),
                }
            }
            // Not repeated here: a second forage number beside the grass model's would compete with it.
            "imagery" => unavailable(
                "Greenness and standing grass from satellite are in the farm's own land data: `land` in the context, describe_land for any paddock.",
            ),
            "climate" => unavailable("The drought map isn't on record yet. It comes through Alexandria, with the farm's Firecrawl API key."),
            "water" => unavailable("No flood map on record for this ground."),
            _ => unavailable("Not in a land report."),
        };
        out.insert(name, section);
    }
    out
}

fn fraction(v: &Value) -> Value {
    v.as_f64().map(|p| json!(crate::calc::round(p / 100.0, 3))).unwrap_or(Value::Null)
}

async fn open_meteo(lon: f64, lat: f64, history_days: i64, forecast_days: i64) -> anyhow::Result<Value> {
    let resp = http()
        .get(OPEN_METEO_URL)
        .timeout(Duration::from_secs(10))
        .query(&[
            ("latitude", lat.to_string()),
            ("longitude", lon.to_string()),
            ("current", "temperature_2m,precipitation,wind_speed_10m,relative_humidity_2m,snow_depth".into()),
            (
                "daily",
                "temperature_2m_max,temperature_2m_min,temperature_2m_mean,precipitation_sum,precipitation_probability_max,et0_fao_evapotranspiration".into(),
            ),
            ("past_days", history_days.clamp(0, 92).to_string()),
            ("forecast_days", forecast_days.clamp(1, 16).to_string()),
            ("timezone", "UTC".into()),
        ])
        .send()
        .await?
        .error_for_status()?;
    let payload: Value = resp.json().await?;
    Ok(weather_section(&payload, &time::now().format("%Y-%m-%d").to_string()))
}

/// Contract-shaped weather section from an Open-Meteo payload.
pub fn weather_section(payload: &Value, today: &str) -> Value {
    let current = &payload["current"];
    let daily = &payload["daily"];
    let pick = |key: &str, i: usize| daily[key].get(i).cloned().unwrap_or(Value::Null);
    let mut history = Vec::new();
    let mut forecast = Vec::new();
    for (i, day) in daily["time"].as_array().into_iter().flatten().enumerate() {
        let d = day.as_str().unwrap_or_default();
        let mut row = json!({
            "date": d,
            "precip_mm": pick("precipitation_sum", i),
            "temp_max_c": pick("temperature_2m_max", i),
            "temp_min_c": pick("temperature_2m_min", i),
        });
        if d < today {
            row["et0_mm"] = pick("et0_fao_evapotranspiration", i);
            row["temp_mean_c"] = pick("temperature_2m_mean", i);
            history.push(row);
        } else {
            row["precip_probability"] = fraction(&pick("precipitation_probability_max", i));
            forecast.push(row);
        }
    }
    let precip_24h = history.last().map(|r| r["precip_mm"].clone()).unwrap_or_else(|| current["precipitation"].clone());
    json!({
        "status": "ok",
        "current": {
            "air_temp_c": current["temperature_2m"],
            "precip_mm_24h": precip_24h,
            "wind_kph": current["wind_speed_10m"],
            "relative_humidity": fraction(&current["relative_humidity_2m"]),
            // Open-Meteo gives metres.
            "snow_depth_cm": current["snow_depth"].as_f64().map(|m| json!(crate::calc::round(m * 100.0, 1))).unwrap_or(Value::Null),
        },
        "history": history,
        "forecast": forecast,
        "sources": [{ "provider": "open-meteo", "retrieved_at": time::to_db(&time::now()), "resolution": "~11 km", "license": "CC BY 4.0" }],
    })
}

/// Why imagery can't give forage for this report, if it can't: `"snow"` when the
/// current snow depth is over [`SNOW_DEPTH_CM`], `"dormant"` when the mean air
/// temperature of the last [`DORMANT_DAYS`] days is under [`DORMANT_MEAN_C`]. A day's
/// mean is `temp_mean_c`, else the midpoint of its high and low. Fewer than
/// [`DORMANT_DAYS`] days of history never count as dormant.
pub fn forage_withheld(report: &Value) -> Option<&'static str> {
    let w = ok_section(report, "weather")?;
    let snow = w.get("current").and_then(|c| c.get("snow_depth_cm")).and_then(Value::as_f64);
    if snow.is_some_and(|d| d > SNOW_DEPTH_CM) {
        return Some("snow");
    }
    let day_mean =
        |r: &Value| r.get("temp_mean_c").and_then(Value::as_f64).or_else(|| Some((r.get("temp_max_c")?.as_f64()? + r.get("temp_min_c")?.as_f64()?) / 2.0));
    let days: Vec<f64> = w.get("history").and_then(Value::as_array)?.iter().rev().take(DORMANT_DAYS).filter_map(day_mean).collect();
    (days.len() == DORMANT_DAYS && days.iter().sum::<f64>() / (DORMANT_DAYS as f64) < DORMANT_MEAN_C).then_some("dormant")
}

/// One line per section, for the land endpoint and the context.
pub fn summary(report: &Value) -> Value {
    let mut lines = Vec::new();
    if let Some(w) = ok_section(report, "weather") {
        let rain: f64 = w.get("forecast").and_then(Value::as_array).into_iter().flatten().take(3).filter_map(|d| d["precip_mm"].as_f64()).sum();
        let cur = w.get("current").cloned().unwrap_or_default();
        let temp = cur["air_temp_c"].as_f64().map(|t| format!("{t}")).unwrap_or_else(|| "unknown".into());
        let p24 = cur["precip_mm_24h"].as_f64().unwrap_or(0.0);
        lines.push(format!("Weather: {temp}C now, {p24} mm in the last 24h, {} mm forecast over the next 3 days.", crate::calc::round(rain, 1)));
    }
    if let Some(i) = ok_section(report, "imagery") {
        let mean = i.get("ndvi_stats").and_then(|s| s.get("mean")).map(|m| m.to_string()).unwrap_or_else(|| "unknown".into());
        let captured =
            i.get("latest").and_then(|l| l["captured_at"].as_str()).map(|s| s.chars().take(10).collect()).unwrap_or_else(|| "unknown date".to_string());
        lines.push(format!("Imagery {captured}: NDVI mean {mean}."));
    }
    json!(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_record_fills_only_what_a_report_lacks() {
        let mut sections = json!({ "climate": { "status": "ok", "drought": { "category": "D1" } }, "water": { "status": "unavailable", "reason": "x" } });
        let own =
            json!({ "climate": { "status": "ok", "drought": { "category": "D3" } }, "water": { "status": "ok", "floodplain": { "in_floodplain": true } } });
        fill(&mut sections, own.as_object().unwrap().clone());
        assert_eq!(sections["climate"]["drought"]["category"], "D1");
        assert_eq!(sections["water"], own["water"]);
    }

    #[test]
    fn open_meteo_splits_history_and_forecast() {
        let payload = json!({
            "current": { "temperature_2m": 18.2, "precipitation": 0.1, "wind_speed_10m": 9, "relative_humidity_2m": 55 },
            "daily": {
                "time": ["2026-09-24", "2026-09-25", "2026-09-26", "2026-09-27"],
                "precipitation_sum": [1.0, 4.5, 0.0, 12.0],
                "temperature_2m_max": [20, 21, 22, 19], "temperature_2m_min": [8, 9, 10, 7],
                "precipitation_probability_max": [10, 80, 5, 90],
                "et0_fao_evapotranspiration": [3.1, 2.2, 3.3, 1.0]
            }
        });
        let w = weather_section(&payload, "2026-09-26");
        assert_eq!(w["history"].as_array().unwrap().len(), 2);
        assert_eq!(w["forecast"][1]["precip_probability"], 0.9);
        assert_eq!(w["current"]["precip_mm_24h"], 4.5);
        assert_eq!(w["current"]["relative_humidity"], 0.55);
    }

    #[test]
    fn open_meteo_snow_depth_and_daily_means() {
        let payload = json!({
            "current": { "temperature_2m": -3.0, "snow_depth": 0.064 },
            "daily": {
                "time": ["2026-01-09", "2026-01-10", "2026-01-11"],
                "temperature_2m_max": [1, 0, 2], "temperature_2m_min": [-7, -8, -5], "temperature_2m_mean": [-3.1, -4.0, -1.5],
                "precipitation_sum": [0, 0, 1]
            }
        });
        let w = weather_section(&payload, "2026-01-11");
        assert_eq!(w["current"]["snow_depth_cm"], 6.4);
        assert_eq!(w["history"][1]["temp_mean_c"], -4.0);
        assert!(w["forecast"][0].get("temp_mean_c").is_none());
        let report = json!({ "sections": { "weather": w } });
        assert_eq!(forage_withheld(&report), Some("snow"));
        // No snow reported: null, not zero.
        let bare = weather_section(&json!({ "current": { "temperature_2m": 12.0 }, "daily": {} }), "2026-01-11");
        assert!(bare["current"]["snow_depth_cm"].is_null());
    }
}
