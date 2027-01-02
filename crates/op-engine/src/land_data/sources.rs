//! The outside services land data comes from, and the formats they answer in.
//! Each is asked only for the grid's own ground: they learn where the farm is
//! and nothing else about it.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use chrono::NaiveDate;
use op_geo::LonLat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::grass::model::{Day, Look};
use super::grid::Grid;

/// Where each service is. Tests point these at a server of their own.
#[derive(Debug, Clone)]
pub struct Services {
    /// USGS 3DEP image service (`exportImage`).
    pub elevation: String,
    /// USDA Soil Data Access (`post.rest`).
    pub soil: String,
    /// STAC search for Sentinel-2 passes.
    pub passes: String,
    /// Crops of one pass on a bbox (`{bbox}/{nx}x{ny}.npy`).
    pub crop: String,
    /// Open-Meteo's past days (`archive`) and its forecast.
    pub weather_past: String,
    pub weather_ahead: String,
    /// Canopy height maps (`{quadkey}.tif`), read in pieces.
    pub trees: String,
    /// FEMA's flood hazard zones (`query` of the National Flood Hazard Layer).
    pub flood: String,
    /// Wait before the first retry; three times that before the second.
    pub retry: Duration,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            elevation: "https://elevation.nationalmap.gov/arcgis/rest/services/3DEPElevation/ImageServer/exportImage".into(),
            soil: "https://sdmdataaccess.sc.egov.usda.gov/Tabular/post.rest".into(),
            passes: "https://planetarycomputer.microsoft.com/api/stac/v1/search".into(),
            crop: "https://planetarycomputer.microsoft.com/api/data/v1/item/bbox".into(),
            weather_past: "https://archive-api.open-meteo.com/v1/archive".into(),
            weather_ahead: "https://api.open-meteo.com/v1/forecast".into(),
            trees: "https://dataforgood-fb-data.s3.amazonaws.com/forests/v2/global/dinov3_global_chm_v2_ml3/chm".into(),
            flood: "https://hazards.fema.gov/arcgis/rest/services/public/NFHL/MapServer/28/query".into(),
            retry: Duration::from_secs(3),
        }
    }
}

const TIMEOUT: Duration = Duration::from_secs(120);
const ATTEMPTS: u32 = 3;

/// The body of a good answer. These services drop requests now and then: a
/// lost connection, a timeout, a 429 or a 5xx is tried again.
async fn fetch(s: &Services, req: reqwest::RequestBuilder) -> anyhow::Result<Vec<u8>> {
    fetch_some(s, req).await?.context("the service answered 404 Not Found")
}

/// [`fetch`], `None` for a file the service doesn't have.
async fn fetch_some(s: &Services, req: reqwest::RequestBuilder) -> anyhow::Result<Option<Vec<u8>>> {
    let mut attempt = 1;
    loop {
        let sent = req.try_clone().context("request can't be repeated")?.send().await;
        let (error, again) = match sent {
            Ok(r) if r.status().is_success() => match r.bytes().await {
                Ok(b) => return Ok(Some(b.to_vec())),
                Err(e) => (e.to_string(), true),
            },
            Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => return Ok(None),
            Ok(r) => {
                let code = r.status();
                (format!("{} answered {code}", r.url().host_str().unwrap_or("the service")), code.is_server_error() || code.as_u16() == 429)
            }
            // Without the URL: it carries the farm's place.
            Err(e) => (e.without_url().to_string(), true),
        };
        if !again || attempt == ATTEMPTS {
            bail!(error);
        }
        tokio::time::sleep(s.retry * 3u32.pow(attempt - 1)).await;
        attempt += 1;
    }
}

fn client() -> anyhow::Result<reqwest::Client> {
    // FEMA answers 403 to a request that doesn't say what it is.
    Ok(op_core::net::client_builder().user_agent(concat!("openpasture/", env!("CARGO_PKG_VERSION"))).timeout(TIMEOUT).build()?)
}

fn bbox_text(g: &Grid) -> String {
    g.bbox().map(|v| format!("{v:.9}")).join(",")
}

// ---- elevation: USGS 3DEP -------------------------------------------------

/// Finest sampling asked for: this many samples across a cell (2 m at 10 m cells).
const OVERSAMPLE: usize = 5;
/// Samples along the grid's longer side at most; past that, sample coarser.
const MAX_SAMPLES: usize = 2000;

/// Mean bare-earth height of each cell in metres, NaN where USGS has none.
pub async fn elevation(s: &Services, g: &Grid) -> anyhow::Result<Vec<f32>> {
    let f = (MAX_SAMPLES / g.nx.max(g.ny)).clamp(1, OVERSAMPLE);
    let (w, h) = (g.nx * f, g.ny * f);
    let req = client()?.get(&s.elevation).query(&[
        ("bbox", bbox_text(g)),
        ("bboxSR", "4326".into()),
        ("imageSR", "4326".into()),
        ("size", format!("{w},{h}")),
        // Without this the service answers for a taller or wider box, to make its pixels square in degrees.
        ("adjustAspectRatio", "false".into()),
        ("format", "tiff".into()),
        ("pixelType", "F32".into()),
        ("interpolation", "RSP_BilinearInterpolation".into()),
        ("f", "image".into()),
    ]);
    let image = fetch(s, req).await?;
    let fine = tiff_f32(&image, w, h).and_then(|v| in_place(&image, g, w, h).map(|()| v)).context("reading the elevation image")?;
    Ok(block_mean(&fine, g.nx, g.ny, f))
}

/// Mean of each `f` by `f` block; NaN when under half of it is known.
fn block_mean(fine: &[f32], nx: usize, ny: usize, f: usize) -> Vec<f32> {
    (0..nx * ny)
        .map(|i| {
            let (x, y) = (i % nx * f, i / nx * f);
            let (mut sum, mut n) = (0.0f64, 0usize);
            for v in (y..y + f).flat_map(|r| &fine[r * nx * f + x..r * nx * f + x + f]).filter(|v| !v.is_nan()) {
                sum += f64::from(*v);
                n += 1;
            }
            if 2 * n >= f * f { (sum / n as f64) as f32 } else { f32::NAN }
        })
        .collect()
}

fn le<const N: usize>(b: &[u8], at: usize) -> anyhow::Result<[u8; N]> {
    b.get(at..at + N).and_then(|s| s.try_into().ok()).context("the file is cut short")
}

/// A TIFF directory: each tag's value type, count, and where its values are.
type Tags = BTreeMap<u16, (u16, usize, usize)>;

/// The TIFF's first directory.
fn tiff_tags(b: &[u8]) -> anyhow::Result<Tags> {
    ensure!(b.starts_with(b"II*\0"), "not a little-endian TIFF");
    Ok(tiff_dir(b, u32::from_le_bytes(le(b, 4)?) as usize)?.0)
}

/// The directory at `dir`, and where the next one is (0 after the last).
fn tiff_dir(b: &[u8], dir: usize) -> anyhow::Result<(Tags, usize)> {
    let mut tags = BTreeMap::new();
    let entries = u16::from_le_bytes(le(b, dir)?) as usize;
    for i in 0..entries {
        let e = dir + 2 + 12 * i;
        let (tag, kind, count) = (u16::from_le_bytes(le(b, e)?), u16::from_le_bytes(le(b, e + 2)?), u32::from_le_bytes(le(b, e + 4)?) as usize);
        let size = match kind {
            3 => 2,
            4 => 4,
            12 => 8,
            _ => continue,
        };
        ensure!(count <= b.len(), "a tag is longer than the file");
        tags.insert(tag, (kind, count, if count * size <= 4 { e + 8 } else { u32::from_le_bytes(le(b, e + 8)?) as usize }));
    }
    Ok((tags, u32::from_le_bytes(le(b, dir + 2 + 12 * entries)?) as usize))
}

/// The whole-number values of a tag from a place in it on.
fn tiff_value(b: &[u8], tags: &Tags, tag: u16, k: usize) -> anyhow::Result<usize> {
    let (kind, count, at) = *tags.get(&tag).with_context(|| format!("the image has no tag {tag}"))?;
    ensure!(k < count, "tag {tag} is too short");
    Ok(if kind == 3 { u16::from_le_bytes(le(b, at + 2 * k)?) as usize } else { u32::from_le_bytes(le(b, at + 4 * k)?) as usize })
}

/// Whether the image lies where it was asked to, by the place written in it
/// (GeoTIFF pixel size and tie point): heights of the ground next door look
/// just as good as the farm's.
fn in_place(b: &[u8], g: &Grid, width: usize, height: usize) -> anyhow::Result<()> {
    let tags = tiff_tags(b)?;
    let doubles = |tag: u16, n: usize| -> anyhow::Result<Vec<f64>> {
        let (kind, count, at) = *tags.get(&tag).context("the image doesn't say where it is")?;
        ensure!(kind == 12 && count >= n, "the image doesn't say where it is");
        (0..n).map(|k| Ok(f64::from_le_bytes(le(b, at + 8 * k)?))).collect()
    };
    let (scale, tie) = (doubles(33550, 2)?, doubles(33922, 5)?);
    let (west, north) = (tie[3] - tie[0] * scale[0], tie[4] + tie[1] * scale[1]);
    let got = [west, north - scale[1] * height as f64, west + scale[0] * width as f64, north];
    let off = got.iter().zip(g.bbox()).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    ensure!(off < g.dlat.min(g.dlon) / 4.0, "the image covers {got:?}, not the ground asked for");
    Ok(())
}

/// The one TIFF shape the 3DEP service writes: little-endian, uncompressed,
/// one band of f32, in strips or tiles. A tile of no data has no bytes. Heights
/// no ground on Earth has are its "no data" value.
fn tiff_f32(b: &[u8], width: usize, height: usize) -> anyhow::Result<Vec<f32>> {
    let mut tags: BTreeMap<u16, Vec<usize>> = BTreeMap::new();
    for (tag, (kind, count, at)) in tiff_tags(b)? {
        let value =
            |k: usize| anyhow::Ok(if kind == 3 { u16::from_le_bytes(le(b, at + 2 * k)?) as usize } else { u32::from_le_bytes(le(b, at + 4 * k)?) as usize });
        if kind != 12 {
            tags.insert(tag, (0..count).map(value).collect::<anyhow::Result<_>>()?);
        }
    }
    let one = |tag: u16, default: usize| tags.get(&tag).and_then(|v| v.first().copied()).unwrap_or(default);
    ensure!(one(256, 0) == width && one(257, 0) == height, "the image is {}x{}, not {width}x{height}", one(256, 0), one(257, 0));
    ensure!(one(258, 1) == 32 && one(339, 1) == 3 && one(277, 1) == 1, "not one band of 32-bit floats");
    ensure!(one(259, 1) == 1, "the image is compressed");
    // Strips are tiles as wide as the image.
    let (tw, th, offsets, counts) =
        if tags.contains_key(&322) { (one(322, 0), one(323, 0), 324, 325) } else { (width, one(278, height).min(height), 273, 279) };
    let (offsets, counts) = (tags.get(&offsets).context("no image data")?, tags.get(&counts).context("no image data")?);
    ensure!(tw > 0 && th > 0, "empty tiles");
    let across = width.div_ceil(tw);
    ensure!(offsets.len() >= across * height.div_ceil(th) && counts.len() == offsets.len(), "tiles are missing");
    let mut out = vec![f32::NAN; width * height];
    for (y, row) in out.chunks_exact_mut(width).enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let tile = y / th * across + x / tw;
            if counts[tile] == 0 {
                continue;
            }
            let h = f32::from_le_bytes(le(b, offsets[tile] + 4 * (y % th * tw + x % tw))?);
            if (-500.0..9000.0).contains(&h) {
                *v = h;
            }
        }
    }
    Ok(out)
}

// ---- soil: USDA SSURGO ----------------------------------------------------

/// One soil of the survey, as mapped (a "map unit").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoilUnit {
    pub key: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drainage: Option<String>,
    /// How often it floods.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flooding: Option<String>,
    /// Water the top metre can hold for plants, cm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_water_cm: Option<f64>,
    /// USDA's estimate of what rangeland here grows in a normal year, kg of
    /// dry matter per hectare. The whole year's growth, not standing grass.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_kg_ha_yr: Option<f64>,
    /// What USDA rates this soil to yield as pasture or hay in a normal year, kg
    /// of dry matter per hectare: what a well-run farm gets off it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasture_kg_ha_yr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecological_site: Option<String>,
}

pub struct Soil {
    pub units: Vec<SoilUnit>,
    /// Index into `units` per cell, [`NO_SOIL`] where nothing is mapped.
    pub cells: Vec<u16>,
}

pub const NO_SOIL: u16 = u16::MAX;
const KG_HA_PER_LB_ACRE: f64 = 1.12085;
/// USDA's animal unit month is 790 lb of dry forage; its hay tons are 12 % water.
const LB_PER_AUM: f64 = 790.0;
const LB_PER_HAY_TON: f64 = 2000.0 * 0.88;

/// The soil survey on the grid; `None` where there is no survey.
pub async fn soil(s: &Services, g: &Grid) -> anyhow::Result<Option<Soil>> {
    let [w, so, e, n] = g.bbox();
    let area = format!("POLYGON(({w:.7} {so:.7},{e:.7} {so:.7},{e:.7} {n:.7},{w:.7} {n:.7},{w:.7} {so:.7}))");
    let shapes = soil_query(
        s,
        &format!(
            "~DeclareGeometry(@aoi)~ select @aoi = geometry::STPolyFromText('{area}', 4326) \
             ~DeclareIdGeomTable(@g)~ ~GetClippedMapunits(@aoi,polygon,geo,@g)~ select id, geom.STAsText() as wkt from @g"
        ),
    )
    .await?;
    let mut by_key: BTreeMap<String, Vec<Vec<Vec<LonLat>>>> = BTreeMap::new();
    for row in &shapes {
        let (Some(key), Some(wkt)) = (row.get("id").and_then(Value::as_str), row.get("wkt").and_then(Value::as_str)) else { continue };
        // Keys go into the next query: digits only.
        ensure!(!key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()), "odd map unit key");
        by_key.entry(key.to_owned()).or_default().push(wkt_rings(wkt));
    }
    if by_key.is_empty() {
        return Ok(None);
    }
    let keys = by_key.keys().map(String::as_str).collect::<Vec<_>>().join(",");
    // A yield over `most` is a slip in the survey (180 AUM of cantaloupe).
    let yields = |crop: &str, most: u32| {
        format!(
            "(SELECT SUM(c.comppct_r*y.v)/NULLIF(SUM(c.comppct_r),0) FROM component c \
              JOIN (SELECT cokey, AVG(nonirryield_r) AS v FROM cocropyld WHERE {crop} AND nonirryield_r BETWEEN 0.1 AND {most} GROUP BY cokey) y \
              ON y.cokey=c.cokey WHERE c.mukey=mu.mukey)"
        )
    };
    let (pasture, hay) = (yields("yldunits='AUM'", 20), yields("yldunits='Tons' AND cropname LIKE 'Grass%hay'", 12));
    let rows = soil_query(
        s,
        &format!(
            "SELECT mu.mukey, mu.muname, ma.drclassdcd, ma.flodfreqdcd, ma.aws0100wta, \
             (SELECT SUM(c.comppct_r*c.rsprod_r)/NULLIF(SUM(CASE WHEN c.rsprod_r IS NOT NULL THEN c.comppct_r END),0) \
              FROM component c WHERE c.mukey=mu.mukey) AS rsprod, \
             {pasture} AS pasture_aum, {hay} AS hay_tons, \
             (SELECT TOP 1 e.ecoclassname FROM component c JOIN coecoclass e ON e.cokey=c.cokey \
              WHERE c.mukey=mu.mukey AND e.ecoclasstypename LIKE 'NRCS Rangeland%' ORDER BY c.comppct_r DESC) AS ecosite \
             FROM mapunit mu JOIN muaggatt ma ON ma.mukey=mu.mukey WHERE mu.mukey IN ({keys}) ORDER BY mu.mukey"
        ),
    )
    .await?;
    let mut units = Vec::new();
    let mut cells = vec![NO_SOIL; g.len()];
    for row in &rows {
        let text = |k: &str| row.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let num = |k: &str| text(k).and_then(|t| t.parse::<f64>().ok());
        let (Some(key), Some(name)) = (text("mukey"), text("muname")) else { continue };
        for rings in by_key.get(&key).into_iter().flatten() {
            for c in g.cells_in(rings) {
                cells[c] = units.len() as u16;
            }
        }
        units.push(SoilUnit {
            key,
            name,
            drainage: text("drclassdcd"),
            flooding: text("flodfreqdcd"),
            available_water_cm: num("aws0100wta"),
            production_kg_ha_yr: num("rsprod").map(|v| (v * KG_HA_PER_LB_ACRE).round()),
            // Bottomland is often rated low for the one grass it was surveyed under: the better of the two.
            pasture_kg_ha_yr: [num("pasture_aum").map(|v| v * LB_PER_AUM), num("hay_tons").map(|v| v * LB_PER_HAY_TON)]
                .into_iter()
                .flatten()
                .reduce(f64::max)
                .map(|v| (v * KG_HA_PER_LB_ACRE).round()),
            ecological_site: text("ecosite"),
        });
    }
    ensure!(units.len() < NO_SOIL as usize, "too many soils");
    ensure!(!units.is_empty(), "the soil survey named no soils");
    Ok(Some(Soil { units, cells }))
}

/// Soil Data Access answers `{ "Table": [[column, …], [value, …], …] }`, or `{}` for no rows.
async fn soil_query(s: &Services, sql: &str) -> anyhow::Result<Vec<serde_json::Map<String, Value>>> {
    let req = client()?.post(&s.soil).form(&[("format", "JSON+COLUMNNAME"), ("query", sql)]);
    let v: Value = serde_json::from_slice(&fetch(s, req).await?).context("reading the soil survey")?;
    let mut rows = v["Table"].as_array().cloned().unwrap_or_default().into_iter().filter_map(|r| r.as_array().cloned());
    let Some(names) = rows.next() else { return Ok(vec![]) };
    Ok(rows.map(|r| names.iter().filter_map(Value::as_str).map(str::to_owned).zip(r).collect()).collect())
}

/// Every ring of a WKT polygon, multipolygon or collection. Lines and points in a
/// collection (a survey edge that only touches the area) enclose nothing.
fn wkt_rings(wkt: &str) -> Vec<Vec<LonLat>> {
    wkt.split(['(', ')'])
        .map(|part| {
            part.split(',')
                .filter_map(|p| {
                    let mut n = p.split_whitespace().map(str::parse::<f64>);
                    Some([n.next()?.ok()?, n.next()?.ok()?])
                })
                .collect::<Vec<LonLat>>()
        })
        .filter(|ring| ring.len() >= 4 && ring.first() == ring.last())
        .collect()
}

// ---- flood zones: FEMA ----------------------------------------------------

/// What FEMA's map says of a zone, mildest first: where two overlap, the worse one counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloodKind {
    /// Nobody has worked out how it floods (zone D).
    Undetermined,
    /// Between the 1 % and the 0.2 % a year flood, or behind a levee.
    Moderate,
    /// Under water in the 1 % a year flood: a special flood hazard area.
    High,
    /// The part of it that carries the current.
    Floodway,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FloodZone {
    pub kind: FloodKind,
    /// FEMA's own letters: `AE`, `A`, `X`, `D`.
    pub zone: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flood {
    pub zones: Vec<FloodZone>,
    /// Index into `zones` per cell; [`NO_ZONE`] on ground of minimal hazard.
    pub cells: Vec<u16>,
}

pub const NO_ZONE: u16 = u16::MAX;
/// FEMA's name for everywhere else on its map. Its shapes are the biggest by
/// far (a county's worth of corners), so they are never asked for.
const MINIMAL: &str = "AREA OF MINIMAL FLOOD HAZARD";
/// Pages of zones asked for at most.
const FLOOD_PAGES: usize = 20;

/// FEMA's flood zones on the grid; `None` where it has no digital map.
pub async fn flood(s: &Services, g: &Grid) -> anyhow::Result<Option<Flood>> {
    let mapped = flood_query(s, g, &[("returnCountOnly", "true".into()), ("f", "json".into())]).await?;
    match mapped["count"].as_u64() {
        Some(0) => return Ok(None),
        Some(_) => {}
        None => bail!("FEMA's flood map gave no count"),
    }
    let mut found: Vec<(FloodZone, Vec<Vec<LonLat>>)> = Vec::new();
    let mut seen = 0usize;
    for page in 0.. {
        ensure!(page < FLOOD_PAGES, "FEMA's flood map has too many zones here");
        let v = flood_query(
            s,
            g,
            &[
                ("where", format!("ZONE_SUBTY IS NULL OR ZONE_SUBTY <> '{MINIMAL}'")),
                ("outFields", "FLD_ZONE,ZONE_SUBTY,SFHA_TF".into()),
                ("returnGeometry", "true".into()),
                ("geometryPrecision", "6".into()),
                ("outSR", "4326".into()),
                ("orderByFields", "OBJECTID".into()),
                ("resultOffset", seen.to_string()),
                ("f", "geojson".into()),
            ],
        )
        .await?;
        let rows = v["features"].as_array().context("FEMA's flood map answered without zones")?;
        seen += rows.len();
        found.extend(rows.iter().filter_map(|r| Some((flood_zone(&r["properties"])?, geojson_rings(&r["geometry"])))));
        let more = v["exceededTransferLimit"].as_bool().or(v["properties"]["exceededTransferLimit"].as_bool()).unwrap_or(false);
        if !more || rows.is_empty() {
            break;
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let mut zones: Vec<FloodZone> = Vec::new();
    let mut cells = vec![NO_ZONE; g.len()];
    for (zone, rings) in found {
        if zones.last() != Some(&zone) {
            zones.push(zone);
        }
        for c in g.cells_in(&rings) {
            cells[c] = zones.len() as u16 - 1;
        }
    }
    Ok(Some(Flood { zones, cells }))
}

async fn flood_query(s: &Services, g: &Grid, more: &[(&str, String)]) -> anyhow::Result<Value> {
    let req = client()?
        .get(&s.flood)
        .query(&[
            ("geometry", bbox_text(g)),
            ("geometryType", "esriGeometryEnvelope".into()),
            ("inSR", "4326".into()),
            ("spatialRel", "esriSpatialRelIntersects".into()),
        ])
        .query(more);
    let v: Value = serde_json::from_slice(&fetch(s, req).await?).context("reading the flood map")?;
    // An ArcGIS server says "no" with a 200.
    ensure!(v.get("error").is_none(), "FEMA's flood map answered: {}", v["error"]["message"].as_str().unwrap_or("an error"));
    Ok(v)
}

/// `None` for ground whose hazard is minimal, open water and the like.
fn flood_zone(p: &Value) -> Option<FloodZone> {
    let zone = p["FLD_ZONE"].as_str()?.trim().to_owned();
    let sub = p["ZONE_SUBTY"].as_str().unwrap_or_default().to_uppercase();
    let kind = if p["SFHA_TF"].as_str() == Some("T") {
        if sub.contains("FLOODWAY") { FloodKind::Floodway } else { FloodKind::High }
    } else if sub.contains("0.2 PCT") || sub.contains("REDUCED FLOOD") || sub.contains("LEVEE") {
        FloodKind::Moderate
    } else if zone == "D" {
        FloodKind::Undetermined
    } else {
        return None;
    };
    Some(FloodZone { kind, zone })
}

/// Every ring of a GeoJSON polygon or multipolygon.
fn geojson_rings(g: &Value) -> Vec<Vec<LonLat>> {
    let ring = |r: &Value| -> Vec<LonLat> { r.as_array().into_iter().flatten().filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?])).collect() };
    let polygon = |p: &Value| p.as_array().into_iter().flatten().map(ring).filter(|r| r.len() >= 4).collect::<Vec<_>>();
    match g["type"].as_str() {
        Some("Polygon") => polygon(&g["coordinates"]),
        Some("MultiPolygon") => g["coordinates"].as_array().into_iter().flatten().flat_map(polygon).collect(),
        _ => vec![],
    }
}

// ---- weather: Open-Meteo --------------------------------------------------

/// Days the forecast service gives back as well: they fill in what the past
/// service, some days behind, doesn't have yet.
pub const BACK_DAYS: i64 = 10;

/// The daily weather over the farm from `from` to a week past `today`. The
/// farm's middle is sent to a hundredth of a degree: the weather is no finer.
pub async fn weather(s: &Services, g: &Grid, from: NaiveDate, today: NaiveDate) -> anyhow::Result<Vec<Day>> {
    let [w, so, e, n] = g.bbox();
    let ask = |url: &str, more: [(&'static str, String); 2]| -> anyhow::Result<_> {
        Ok(client()?.get(url).query(&[("latitude", format!("{:.2}", (so + n) / 2.0)), ("longitude", format!("{:.2}", (w + e) / 2.0))]).query(&more).query(&[
            ("daily", "temperature_2m_min,temperature_2m_max,precipitation_sum,shortwave_radiation_sum,et0_fao_evapotranspiration"),
            ("timezone", "UTC"),
        ]))
    };
    let mut days = BTreeMap::new();
    if from < today - chrono::Duration::days(BACK_DAYS) {
        let to = today - chrono::Duration::days(1);
        let req = ask(&s.weather_past, [("start_date", from.to_string()), ("end_date", to.to_string())])?;
        days.extend(weather_days(&fetch(s, req).await?)?);
    }
    let ahead = super::grass::model::WEEK + 1;
    let req = ask(&s.weather_ahead, [("past_days", BACK_DAYS.to_string()), ("forecast_days", ahead.to_string())])?;
    days.extend(weather_days(&fetch(s, req).await?)?);
    ensure!(!days.is_empty(), "the weather service had no days");
    Ok(days.into_values().collect())
}

/// The days that are whole: one the service hasn't finished has nulls.
fn weather_days(body: &[u8]) -> anyhow::Result<BTreeMap<NaiveDate, Day>> {
    let v: Value = serde_json::from_slice(body).context("reading the weather")?;
    let d = &v["daily"];
    let mut out = BTreeMap::new();
    for (i, date) in d["time"].as_array().context("the weather has no days")?.iter().enumerate() {
        let date: NaiveDate = date.as_str().unwrap_or_default().parse().context("the weather has an odd date")?;
        let num = |k: &str| d[k][i].as_f64();
        let all =
            (num("temperature_2m_min"), num("temperature_2m_max"), num("precipitation_sum"), num("shortwave_radiation_sum"), num("et0_fao_evapotranspiration"));
        if let (Some(temp_min_c), Some(temp_max_c), Some(rain_mm), Some(sun_mj_m2), Some(et0_mm)) = all {
            out.insert(date, Day { date, temp_min_c, temp_max_c, rain_mm, sun_mj_m2, et0_mm });
        }
    }
    Ok(out)
}

// ---- satellite: Sentinel-2 ------------------------------------------------

/// Passes cloudier than this over the whole image aren't fetched.
const MAX_CLOUD_PCT: f64 = 60.0;

/// One Sentinel-2 image that touches the grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    pub id: String,
    /// `YYYY-MM-DD`, UTC.
    pub date: String,
    /// Added to every reflectance since processing baseline 04.00.
    offset: f32,
}

/// Images between two UTC days, newest first.
pub async fn passes(s: &Services, g: &Grid, from: NaiveDate, to: NaiveDate) -> anyhow::Result<Vec<Pass>> {
    const PAGE: usize = 1000;
    let req = client()?.post(&s.passes).json(&json!({
        "collections": ["sentinel-2-l2a"],
        "bbox": g.bbox(),
        "datetime": format!("{from}T00:00:00Z/{to}T23:59:59Z"),
        "query": { "eo:cloud_cover": { "lt": MAX_CLOUD_PCT } },
        "sortby": [{ "field": "datetime", "direction": "desc" }],
        "limit": PAGE,
        "fields": { "include": ["id", "properties.datetime", "properties.s2:processing_baseline"], "exclude": ["assets", "links", "geometry"] },
    }));
    let v: Value = serde_json::from_slice(&fetch(s, req).await?).context("reading the list of satellite passes")?;
    let found = v["features"].as_array().context("the list of satellite passes has no features")?;
    if found.len() == PAGE {
        tracing::warn!("more satellite images than one page between {from} and {to}; the oldest are left out");
    }
    Ok(found
        .iter()
        .filter_map(|f| {
            let baseline: f64 = f["properties"]["s2:processing_baseline"].as_str()?.parse().ok()?;
            Some(Pass {
                id: f["id"].as_str()?.to_owned(),
                date: f["properties"]["datetime"].as_str()?.get(..10)?.to_owned(),
                offset: if baseline >= 4.0 { 1000.0 } else { 0.0 },
            })
        })
        .collect())
}

/// What one image shows of each cell; NaN under cloud, shadow, snow or water,
/// and past the image's edge.
pub async fn look(s: &Services, g: &Grid, pass: &Pass) -> anyhow::Result<Look> {
    let req = client()?.get(format!("{}/{}/{}x{}.npy", s.crop, bbox_text(g), g.nx, g.ny)).query(&[
        ("collection", "sentinel-2-l2a"),
        ("item", pass.id.as_str()),
        ("assets", "B04"),
        ("assets", "B08"),
        ("assets", "B11"),
        ("assets", "B12"),
        ("assets", "SCL"),
        ("asset_as_band", "true"),
        ("nodata", "0"),
        ("resampling", "nearest"),
    ]);
    let bands = npy_u16(&fetch(s, req).await?, g.nx, g.ny).context("reading a satellite image")?;
    let n = g.len();
    let index = |low: usize, high: usize| (0..n).map(|i| cell_index(bands[low * n + i], bands[high * n + i], bands[4 * n + i], pass.offset)).collect();
    Ok(Look { ndvi: index(0, 1), ndti: index(3, 2) })
}

/// How much brighter `high` is than `low`, for what they add up to. `class` is Sentinel-2's own
/// scene classification: only 4 (plants) and 5 (bare ground) count.
fn cell_index(low: u16, high: u16, class: u16, offset: f32) -> f32 {
    if low == 0 || high == 0 || !matches!(class, 4 | 5) {
        return f32::NAN;
    }
    let (l, h) = ((f32::from(low) - offset).max(0.0), (f32::from(high) - offset).max(0.0));
    if l + h > 0.0 { (h - l) / (h + l) } else { f32::NAN }
}

/// Bands asked for in an image: red, near infrared, the two shortwave infrared, scene class.
const BANDS: usize = 5;

/// What ESA WorldCover (10 m, 2021, from Sentinel-1 and 2) says covers each
/// cell: its class number, NaN where it has none. See [`no_grass`].
pub async fn cover(s: &Services, g: &Grid) -> anyhow::Result<Vec<f32>> {
    let req = client()?.post(&s.passes).json(&json!({
        "collections": ["esa-worldcover"],
        "bbox": g.bbox(),
        "limit": 20,
        "fields": { "include": ["id"], "exclude": ["assets", "links", "geometry"] },
    }));
    let v: Value = serde_json::from_slice(&fetch(s, req).await?).context("reading the list of land cover maps")?;
    let mut out = vec![f32::NAN; g.len()];
    // A farm over the edge of a map has two. The 2020 maps were made another way.
    for id in v["features"].as_array().into_iter().flatten().filter_map(|f| f["id"].as_str()).filter(|id| id.contains("_2021_")) {
        let req = client()?.get(format!("{}/{}/{}x{}.npy", s.crop, bbox_text(g), g.nx, g.ny)).query(&[
            ("collection", "esa-worldcover"),
            ("item", id),
            ("assets", "map"),
            ("asset_as_band", "true"),
            ("nodata", "0"),
            ("resampling", "nearest"),
        ]);
        let b = fetch(s, req).await?;
        let classes = npy(&b, "'|u1'", 1, g.nx, g.ny).context("reading a land cover map")?;
        out.iter_mut().zip(classes).filter(|(_, c)| **c != 0).for_each(|(o, c)| *o = f32::from(*c));
    }
    Ok(out)
}

/// WorldCover's trees, buildings and roads, open water and mangroves: nothing there to graze.
pub fn no_grass(class: f32) -> bool {
    [10.0, 50.0, 80.0, 95.0].contains(&class)
}

/// A NumPy file of little-endian u16, bands first: [`BANDS`], and maybe a mask.
fn npy_u16(b: &[u8], nx: usize, ny: usize) -> anyhow::Result<Vec<u16>> {
    Ok(npy(b, "'<u2'", BANDS, nx, ny)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}

/// The bytes of the first `bands` bands of a NumPy file of `kind` numbers, which has that many or one more, a mask.
fn npy<'a>(b: &'a [u8], kind: &str, bands: usize, nx: usize, ny: usize) -> anyhow::Result<&'a [u8]> {
    ensure!(b.starts_with(b"\x93NUMPY\x01"), "not a NumPy file");
    let head = 10 + u16::from_le_bytes(le(b, 8)?) as usize;
    let header = std::str::from_utf8(b.get(10..head).context("the file is cut short")?)?;
    ensure!(header.contains(kind) && header.contains("'fortran_order': False"), "unexpected number format: {header}");
    let shaped = [bands, bands + 1].iter().any(|k| header.contains(&format!("({k}, {ny}, {nx})")));
    ensure!(shaped, "unexpected shape: {header}");
    let wide = if kind == "'|u1'" { 1 } else { 2 };
    b.get(head..head + bands * nx * ny * wide).context("the file is cut short")
}

// ---- trees: Meta and WRI canopy height ------------------------------------

/// Half the web map's width in its own metres: its coordinates run from minus this to this.
const WEB_EDGE: f64 = 20_037_508.342_789_244;
/// One file is one square of the web map at this zoom, by quadkey.
const TREE_ZOOM: u32 = 10;
/// Pixels read at most: a big farm is read from the file's own coarser copies.
const MAX_CANOPY: usize = 16_000_000;
/// All of a file's directories are inside its first this many bytes.
const TREE_HEAD: usize = 128 * 1024;
/// Side of the squares a file is stored in, pixels.
const BLOCK: usize = 512;
/// Squares fetched at once.
const BLOCKS_AT_ONCE: usize = 8;

/// Height of the canopy over the grid's ground, on the web map's pixels.
pub struct Canopy {
    /// Web map metres of the north-west corner, and a pixel's side.
    west: f64,
    north: f64,
    px: f64,
    pub nx: usize,
    pub ny: usize,
    /// A pixel's side on the ground, m.
    pub cell_m: f64,
    /// Row by row from the north-west, 0 where there is no tree.
    pub metres: Vec<u8>,
}

fn web_x(lon: f64) -> f64 {
    lon / 180.0 * WEB_EDGE
}

fn web_y(lat: f64) -> f64 {
    lat.to_radians().tan().asinh() / std::f64::consts::PI * WEB_EDGE
}

impl Canopy {
    /// No trees yet on `px` wide pixels over the grid.
    pub(super) fn empty(g: &Grid, px: f64) -> Canopy {
        let [w, s, e, n] = g.bbox();
        // On whole pixels of the web map, which is how the files have them.
        let (x0, y0) = (((web_x(w) + WEB_EDGE) / px).floor(), ((WEB_EDGE - web_y(n)) / px).floor());
        let nx = ((web_x(e) + WEB_EDGE) / px - x0).ceil() as usize;
        let ny = ((WEB_EDGE - web_y(s)) / px - y0).ceil() as usize;
        let cell_m = px * ((s + n) / 2.0).to_radians().cos();
        Canopy { west: x0 * px - WEB_EDGE, north: WEB_EDGE - y0 * px, px, nx, ny, cell_m, metres: vec![0; nx * ny] }
    }

    /// Metres east and south of the grid's north-west corner of a pixel's middle.
    pub(super) fn place(&self, x: usize, y: usize, g: &Grid) -> [f64; 2] {
        let lon = (self.west + (x as f64 + 0.5) * self.px) / WEB_EDGE * 180.0;
        let lat = ((self.north - (y as f64 + 0.5) * self.px) / WEB_EDGE * std::f64::consts::PI).sinh().atan().to_degrees();
        [(lon - g.west) / g.dlon * g.cell_m, (g.north - lat) / g.dlat * g.cell_m]
    }
}

fn quadkey(x: u32, y: u32) -> String {
    (0..TREE_ZOOM).rev().map(|i| char::from(b'0' + ((x >> i & 1) + 2 * (y >> i & 1)) as u8)).collect()
}

/// Canopy height over the grid, from Meta and the World Resources Institute's
/// worldwide 1.2 m map, made from satellite photos of 2009 on. `None` where it has nothing.
pub async fn canopy(s: &Services, g: &Grid) -> anyhow::Result<Option<Canopy>> {
    let finest = 2.0 * WEB_EDGE / f64::from(1u32 << TREE_ZOOM) / 32_768.0;
    let (mut level, mut out) = (0, Canopy::empty(g, finest));
    while out.nx * out.ny > MAX_CANOPY {
        level += 1;
        out = Canopy::empty(g, finest * f64::from(1u32 << level));
    }
    let size = 32_768usize >> level;
    let (x0, y0) = (((out.west + WEB_EDGE) / out.px).round() as usize, ((WEB_EDGE - out.north) / out.px).round() as usize);
    let http = client()?;
    let mut any = false;
    for (ty, tx) in (y0 / size..=(y0 + out.ny - 1) / size).flat_map(|ty| (x0 / size..=(x0 + out.nx - 1) / size).map(move |tx| (ty, tx))) {
        let url = format!("{}/{}.tif", s.trees, quadkey(tx as u32, ty as u32));
        let Some(head) = fetch_some(s, http.get(&url).header("Range", format!("bytes=0-{}", TREE_HEAD - 1))).await? else { continue };
        any = true;
        let blocks = tree_blocks(&head, size).context("reading the tree map")?;
        // The part of this file the grid covers, in its own pixels.
        let (px0, px1) = ((tx * size).max(x0) - tx * size, ((tx + 1) * size).min(x0 + out.nx) - tx * size);
        let (py0, py1) = ((ty * size).max(y0) - ty * size, ((ty + 1) * size).min(y0 + out.ny) - ty * size);
        let wanted: Vec<(usize, usize)> = (py0 / BLOCK..=(py1 - 1) / BLOCK).flat_map(|by| (px0 / BLOCK..=(px1 - 1) / BLOCK).map(move |bx| (bx, by))).collect();
        for batch in wanted.chunks(BLOCKS_AT_ONCE) {
            let mut set = tokio::task::JoinSet::new();
            for (bx, by) in batch.iter().copied() {
                let (at, count) = blocks[by * (size / BLOCK) + bx];
                if count == 0 {
                    continue;
                }
                let (s, req) = (s.clone(), http.get(&url).header("Range", format!("bytes={at}-{}", at + count - 1)));
                set.spawn(async move {
                    let body = fetch(&s, req).await?;
                    ensure!(body.len() == count, "a piece of the tree map has {} bytes, not {count}", body.len());
                    let mut heights = vec![0; BLOCK * BLOCK];
                    flate2::read::ZlibDecoder::new(body.as_slice()).read_exact(&mut heights).context("unpacking the tree map")?;
                    anyhow::Ok((bx, by, heights))
                });
            }
            while let Some(done) = set.join_next().await {
                let (bx, by, heights) = done??;
                let (bx, by) = (bx * BLOCK, by * BLOCK);
                let (from, to) = (bx.max(px0), (bx + BLOCK).min(px1));
                for y in by.max(py0)..(by + BLOCK).min(py1) {
                    let at = (ty * size + y - y0) * out.nx + tx * size + from - x0;
                    let row = (y - by) * BLOCK;
                    out.metres[at..at + to - from].copy_from_slice(&heights[row + from - bx..row + to - bx]);
                }
            }
        }
    }
    Ok(any.then_some(out))
}

/// Where each stored square of the copy `size` pixels wide is in the file, and its length.
fn tree_blocks(head: &[u8], size: usize) -> anyhow::Result<Vec<(usize, usize)>> {
    ensure!(head.starts_with(b"II*\0"), "not a little-endian TIFF");
    let mut dir = u32::from_le_bytes(le(head, 4)?) as usize;
    // Each copy comes with a mask of the same size, of single bits.
    while dir != 0 {
        let (tags, next) = tiff_dir(head, dir)?;
        let one = |tag: u16| tiff_value(head, &tags, tag, 0);
        if one(256)? == size && one(258)? == 8 {
            ensure!(one(257)? == size && one(322)? == BLOCK && one(323)? == BLOCK, "stored in another shape");
            ensure!(one(259)? == 8 && one(277)? == 1 && one(317).unwrap_or(1) == 1, "packed in another way");
            return (0..(size / BLOCK).pow(2)).map(|k| Ok((tiff_value(head, &tags, 324, k)?, tiff_value(head, &tags, 325, k)?))).collect();
        }
        dir = next;
    }
    bail!("no copy {size} pixels wide")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflectance_offset_comes_off_before_ndvi() {
        // Bare ratio would say 0.17; the ground is at 0.28.
        assert!((cell_index(2000, 2782, 4, 1000.0) - 0.281).abs() < 0.001);
        assert!((cell_index(1000, 1782, 4, 0.0) - 0.281).abs() < 0.001);
        for class in [0, 1, 2, 3, 6, 7, 8, 9, 10, 11] {
            assert!(cell_index(2000, 3000, class, 1000.0).is_nan(), "class {class}");
        }
        assert!(cell_index(0, 0, 4, 1000.0).is_nan());
    }

    #[test]
    fn rings_of_every_polygon_and_none_of_lines() {
        assert_eq!(wkt_rings("POLYGON ((0 0, 1 0, 1 1, 0 0), (0.2 0.1, 0.3 0.1, 0.3 0.2, 0.2 0.1))").len(), 2);
        assert_eq!(wkt_rings("MULTIPOLYGON (((0 0, 1 0, 1 1, 0 0)), ((5 5, 6 5, 6 6, 5 5)))").len(), 2);
        assert_eq!(wkt_rings("GEOMETRYCOLLECTION (LINESTRING (0 0, 1 1), POLYGON ((0 0, 1 0, 1 1, 0 0)))").len(), 1);
    }

    #[test]
    fn block_means_skip_unknown_samples() {
        let n = f32::NAN;
        let m = block_mean(&[1.0, 3.0, n, n, 1.0, 3.0, n, 4.0], 2, 1, 2);
        assert_eq!(m[0], 2.0);
        assert!(m[1].is_nan());
    }

    #[test]
    fn a_quadkey_names_the_square_of_the_web_map() {
        // Microsoft's own example: tile 3, 5 at zoom 3 is "213".
        assert_eq!(quadkey(3, 5), "0000000213");
    }

    #[test]
    fn a_canopy_pixel_lies_where_the_grid_has_it() {
        let g = Grid { west: -96.48, north: 38.6, dlon: 0.000_115, dlat: 0.000_09, cell_m: 10.0, nx: 100, ny: 100 };
        let c = Canopy::empty(&g, 1.2);
        let ([x0, y0], [x1, y1]) = (c.place(0, 0, &g), c.place(c.nx - 1, c.ny - 1, &g));
        assert!(x0.abs() < 1.5 && y0.abs() < 1.5, "{x0} {y0}");
        assert!((x1 - 1000.0).abs() < 1.5 && (y1 - 1000.0).abs() < 1.5, "{x1} {y1}");
        assert!((c.cell_m - 0.938).abs() < 0.01, "{}", c.cell_m);
    }

    #[test]
    fn broken_files_are_errors_not_panics() {
        assert!(tree_blocks(b"II*\0\x08\0\0\0\x01\0", 512).is_err());
        assert!(tiff_f32(b"<html>502</html>", 1, 1).is_err());
        assert!(tiff_f32(b"II*\0\x08\0\0\0\xff\xff", 1, 1).is_err());
        assert!(npy_u16(b"\x93NUMPY\x01\0\xff\xff", 1, 1).is_err());
    }
}
