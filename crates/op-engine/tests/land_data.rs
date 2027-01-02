//! Land data end to end against a local stand-in for the outside
//! services, which answers in their own formats: what is imported when the farm
//! boundary is drawn, moved, or a service is down, and what agents then read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use op_core::features::{FeatureGeometry, FeatureKind, NewFeature, insert_feature};
use op_core::{Ctx, Identity, Via, time};
use op_engine::land_data::sources::Services;
use op_engine::land_data::{Status, load_grid, reconcile, refresh, states};
use serde_json::{Value, json};
use tower::ServiceExt;

/// A pond in the farm's north-west corner: water in every pass, when there is one.
const POND: usize = 60;

/// What the stand-in answers and what it was asked.
#[derive(Default)]
struct World {
    /// `(id, days ago, near infrared, scene class)`; red is always 2000, and the
    /// shortwave infrared 3500 and `swir2`.
    passes: Vec<(&'static str, i64, u16, u16)>,
    swir2: Option<u16>,
    soil_down: bool,
    weather_down: bool,
    abroad: bool,
    pond: bool,
    /// The west half of the farm is woods on the land cover map.
    woods: bool,
    cover_down: bool,
    /// Nobody mapped trees here.
    no_tree_map: bool,
    moves_the_box: bool,
    asked: Vec<&'static str>,
}
type W = Arc<Mutex<World>>;

/// The 3DEP service's TIFF: ground rising 1 m per 10 m to the north. Tiled, one tile.
async fn elevation(State(w): State<W>, Query(q): Query<HashMap<String, String>>) -> impl IntoResponse {
    let mut w = w.lock().unwrap();
    w.asked.push("elevation");
    let (nx, ny) = q["size"].split_once(',').map(|(a, b)| (a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap())).unwrap();
    // Like the real service: a box whose pixels aren't square in degrees is widened unless told not to.
    let bbox: Vec<f64> = q["bbox"].split(',').map(|v| v.parse().unwrap()).collect();
    let (dx, mut dy, mut north) = ((bbox[2] - bbox[0]) / f64::from(nx), (bbox[3] - bbox[1]) / f64::from(ny), bbox[3]);
    if w.moves_the_box || q.get("adjustAspectRatio").is_none_or(|v| v != "false") {
        north += (dx - dy) * f64::from(ny) / 2.0;
        dy = dx;
    }
    let tags: [(u16, u32); 9] =
        [(256, nx), (257, ny), (258, 32), (259, 1), (277, 1), (322, nx), (323, ny), (324, 300), (325, if w.abroad { 0 } else { nx * ny * 4 })];
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend((tags.len() as u16 + 3).to_le_bytes());
    for (tag, v) in tags.into_iter().chain([(339, 3)]) {
        b.extend(tag.to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    for (tag, count, at) in [(33550u16, 3u32, 200u32), (33922, 6, 224)] {
        b.extend(tag.to_le_bytes());
        b.extend(12u16.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(at.to_le_bytes());
    }
    b.resize(200, 0);
    b.extend([dx, dy, 0.0, 0.0, 0.0, 0.0, bbox[0], north, 0.0].iter().flat_map(|v| v.to_le_bytes()));
    b.resize(300, 0);
    for y in 0..ny {
        // Samples are 2 m apart.
        b.extend((0..nx).flat_map(|_| (400.0 - y as f32 * 0.2).to_le_bytes()));
    }
    b
}

async fn soil(State(w): State<W>, body: String) -> impl IntoResponse {
    let mut w = w.lock().unwrap();
    w.asked.push("soil");
    if w.soil_down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    if w.abroad {
        return Json(json!({})).into_response();
    }
    if body.contains("GetClippedMapunits") {
        // Everything west of the farm's middle is one soil, everything east another.
        let half = |a: f64, b: f64| format!("POLYGON (({a} 38, {b} 38, {b} 39, {a} 39, {a} 38))");
        return Json(json!({ "Table": [["id", "wkt"], ["11", half(-97.0, -96.475)], ["22", half(-96.475, -96.0)]] })).into_response();
    }
    Json(json!({ "Table": [
        ["mukey", "muname", "drclassdcd", "flodfreqdcd", "aws0100wta", "rsprod", "pasture_aum", "hay_tons", "ecosite"],
        ["11", "Ivan silt loam", "Well drained", "Frequent", "20.91", "7935", null, null, "Loamy Lowland"],
        ["22", "Clime-Sogn complex", null, "None", "9.45", null, "5.5", "3.5", null],
    ] }))
    .into_response()
}

/// FEMA's map: a flood zone over the west half of the west paddock, and on a
/// second page a milder one across all of it.
async fn flood(State(w): State<W>, headers: axum::http::HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    // As FEMA does to a request without a name.
    if !headers.contains_key("user-agent") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut w = w.lock().unwrap();
    if q.contains_key("returnCountOnly") {
        w.asked.push("flood");
        return Json(json!({ "count": if w.abroad { 0 } else { 3 } })).into_response();
    }
    assert!(q["where"].contains("MINIMAL"), "the biggest shapes are left out: {q:?}");
    let zone = |zone: &str, sub: &str, sfha: &str, e: f64| json!({ "type": "Feature", "properties": { "FLD_ZONE": zone, "ZONE_SUBTY": sub, "SFHA_TF": sfha }, "geometry": { "type": "Polygon", "coordinates": rect(-96.49, 38.5, e, 38.7) } });
    Json(if q["resultOffset"] == "0" {
        json!({ "type": "FeatureCollection", "exceededTransferLimit": true, "features": [zone("AE", "", "T", -96.4775)] })
    } else {
        json!({ "type": "FeatureCollection", "features": [zone("X", "0.2 PCT ANNUAL CHANCE FLOOD HAZARD", "F", -96.4)] })
    })
    .into_response()
}

/// Warm, sunny and wet enough every day; the past service hasn't finished yesterday.
async fn weather(State(w): State<W>, Query(q): Query<HashMap<String, String>>) -> impl IntoResponse {
    let mut w = w.lock().unwrap();
    let past = q.contains_key("start_date");
    w.asked.push(if past { "weather past" } else { "weather" });
    if w.weather_down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    assert!(q["latitude"].len() <= 6 && q["longitude"].len() <= 6, "no finer than a kilometre: {q:?}");
    let today = time::now().date_naive();
    let ahead = |k: &str| today + chrono::Duration::days(q[k].parse::<i64>().unwrap());
    let (from, to) = if past {
        (q["start_date"].parse().unwrap(), q["end_date"].parse::<chrono::NaiveDate>().unwrap())
    } else {
        (today - (ahead("past_days") - today), ahead("forecast_days") - chrono::Duration::days(1))
    };
    let days: Vec<_> = from.iter_days().take_while(|d| *d <= to).collect();
    let all = |v: f64| days.iter().map(|d| (!past || *d < to).then_some(v)).collect::<Vec<_>>();
    Json(json!({ "daily": {
        "time": days, "temperature_2m_min": all(17.0), "temperature_2m_max": all(27.0),
        "precipitation_sum": all(4.0), "shortwave_radiation_sum": all(20.0), "et0_fao_evapotranspiration": all(5.0),
    } }))
    .into_response()
}

async fn search(State(w): State<W>, Json(q): Json<Value>) -> axum::response::Response {
    let mut w = w.lock().unwrap();
    if q["collections"][0] == "esa-worldcover" {
        w.asked.push("cover");
        if w.cover_down {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        let maps = ["ESA_WorldCover_10m_2021_v200_N36W099", "ESA_WorldCover_10m_2020_v100_N36W099"];
        return Json(json!({ "features": maps.map(|id| json!({ "id": id })) })).into_response();
    }
    w.asked.push("passes");
    let (from, to) = q["datetime"].as_str().unwrap().split_once('/').unwrap();
    let at = |d: i64| (time::now() - chrono::Duration::days(d)).format("%Y-%m-%dT17:17:29.024000Z").to_string();
    let found = w.passes.iter().filter(|p| at(p.1).as_str() >= from && at(p.1).as_str() <= to);
    Json(json!({ "features": found
        .map(|p| json!({ "id": p.0, "properties": { "datetime": at(p.1), "s2:processing_baseline": "05.13" } }))
        .collect::<Vec<_>>() }))
    .into_response()
}

/// Grass (30), or trees (10) up to the farm's middle.
fn cover_map(nx: usize, ny: usize, woods: bool) -> Vec<u8> {
    let header = format!("{{'descr': '|u1', 'fortran_order': False, 'shape': (2, {ny}, {nx}), }}\n");
    let mut b = b"\x93NUMPY\x01\0".to_vec();
    b.extend((header.len() as u16).to_le_bytes());
    b.extend(header.bytes());
    b.extend((0..nx * ny).map(|i| if woods && i % nx < nx / 2 { 10u8 } else { 30 }));
    b.extend(vec![255u8; nx * ny]);
    b
}

async fn crop(State(w): State<W>, Path((_, size)): Path<(String, String)>, Query(q): Query<Vec<(String, String)>>) -> Vec<u8> {
    let mut w = w.lock().unwrap();
    let item = &q.iter().find(|(k, _)| k == "item").unwrap().1;
    let (nx, ny) = size.trim_end_matches(".npy").split_once('x').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    if item.starts_with("ESA") {
        assert!(item.contains("2021"), "only the newer map");
        return cover_map(nx, ny, w.woods);
    }
    w.asked.push("crop");
    let (_, _, nir, class) = *w.passes.iter().find(|p| p.0 == item).unwrap();
    let header = format!("{{'descr': '<u2', 'fortran_order': False, 'shape': (6, {ny}, {nx}), }}\n");
    let mut b = b"\x93NUMPY\x01\0".to_vec();
    b.extend((header.len() as u16).to_le_bytes());
    b.extend(header.bytes());
    // Class 6 is water.
    let class = |i: usize| if w.pond && i / nx < POND && i % nx < POND { 6 } else { class };
    assert_eq!(q.iter().filter(|(k, _)| k == "assets").map(|a| a.1.as_str()).collect::<Vec<_>>(), ["B04", "B08", "B11", "B12", "SCL"]);
    b.extend([2000, nir, 3500, w.swir2.unwrap_or(2500)].iter().flat_map(|v: &u16| v.to_le_bytes().repeat(nx * ny)));
    b.extend((0..nx * ny).flat_map(|i| class(i).to_le_bytes()));
    b.extend(255u16.to_le_bytes().repeat(nx * ny));
    b
}

/// One file of the tree map: 32,768 pixels a side in squares of 512, each with one tree in its
/// middle, 20 m high and 6 pixels in radius, over grass. Only the pieces asked for are made.
async fn tree_map(State(w): State<W>, Path(file): Path<String>, headers: axum::http::HeaderMap) -> axum::response::Response {
    use std::io::Write as _;
    const SIDE: u32 = 32_768 / 512;
    let mut w = w.lock().unwrap();
    assert_eq!(file.len(), "0231301203.tif".len(), "{file}");
    if w.no_tree_map {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut square = vec![0u8; 512 * 512];
    for (i, h) in square.iter_mut().enumerate() {
        let d = ((i % 512) as f64 - 256.0).hypot((i / 512) as f64 - 256.0);
        *h = if d < 6.0 { (20.0 - d) as u8 } else { 0 };
    }
    let mut packed = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
    packed.write_all(&square).unwrap();
    let packed = packed.finish().unwrap();
    // Directory, then where each square is, then how long: all in the same place.
    let (offsets, counts) = (200u32, 200 + SIDE * SIDE * 4);
    let data = counts + SIDE * SIDE * 4;
    let tags: [(u16, u32, u32); 9] = [
        (256, 1, 32_768),
        (257, 1, 32_768),
        (258, 1, 8),
        (259, 1, 8),
        (277, 1, 1),
        (322, 1, 512),
        (323, 1, 512),
        (324, SIDE * SIDE, offsets),
        (325, SIDE * SIDE, counts),
    ];
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend((tags.len() as u16).to_le_bytes());
    for (tag, count, v) in tags {
        b.extend(tag.to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend([count, v].iter().flat_map(|v| v.to_le_bytes()));
    }
    b.resize(offsets as usize, 0);
    b.extend(data.to_le_bytes().repeat((SIDE * SIDE) as usize));
    b.extend((packed.len() as u32).to_le_bytes().repeat((SIDE * SIDE) as usize));
    b.extend(packed);
    let range = headers["range"].to_str().unwrap().strip_prefix("bytes=").unwrap();
    let (from, to) = range.split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    assert!(to - from < 200_000, "never the whole file");
    if from == 0 {
        w.asked.push("trees");
    }
    (StatusCode::PARTIAL_CONTENT, b[from..(to + 1).min(b.len())].to_vec()).into_response()
}

struct T {
    _dir: tempfile::TempDir,
    ctx: Ctx,
    world: W,
    services: Services,
}

async fn setup(world: World) -> T {
    let world = Arc::new(Mutex::new(world));
    let app = Router::new()
        .route("/dem", get(elevation))
        .route("/soil", post(soil))
        .route("/flood", get(flood))
        .route("/weather", get(weather))
        .route("/search", post(search))
        .route("/crop/{bbox}/{size}", get(crop))
        .route("/trees/{file}", get(tree_map))
        .with_state(world.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let ctx = Ctx::open(dir.path()).await.unwrap();
    op_engine::register_tools(&ctx);
    let services = Services {
        elevation: format!("{at}/dem"),
        soil: format!("{at}/soil"),
        flood: format!("{at}/flood"),
        passes: format!("{at}/search"),
        crop: format!("{at}/crop"),
        weather_past: format!("{at}/weather"),
        weather_ahead: format!("{at}/weather"),
        trees: format!("{at}/trees"),
        retry: Duration::from_millis(1),
    };
    T { _dir: dir, ctx, world, services }
}

fn rect(w: f64, s: f64, e: f64, n: f64) -> Vec<Vec<[f64; 2]>> {
    vec![vec![[w, s], [e, s], [e, n], [w, n], [w, s]]]
}

fn west() -> Value {
    json!({ "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) })
}

impl T {
    async fn feature(&self, kind: FeatureKind, geometry: FeatureGeometry) -> String {
        let f = NewFeature { kind, name: None, geometry, paddock_id: None, notes: None, props: Value::Null, active_from: None, active_until: None };
        insert_feature(&self.ctx, f).await.unwrap().id
    }

    async fn draw_boundary(&self) -> String {
        self.feature(FeatureKind::FarmBoundary, FeatureGeometry::Polygon(rect(-96.48, 38.585, -96.47, 38.595))).await
    }

    /// Past the wait for a boundary still being drawn.
    fn soon(&self) -> DateTime<Utc> {
        time::now() + chrono::Duration::seconds(10)
    }

    async fn run(&self, at: DateTime<Utc>) {
        reconcile(&self.ctx, &self.services, at).await.unwrap();
    }

    /// What was asked since the last look.
    fn asked(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.world.lock().unwrap().asked)
    }

    async fn status(&self) -> Vec<Status> {
        states(&self.ctx).await.unwrap().into_iter().map(|s| s.status).collect()
    }

    async fn get(&self, path: &str) -> Value {
        let req = axum::http::Request::get(path).body(axum::body::Body::empty()).unwrap();
        let res = op_engine::land_data::router().with_state(self.ctx.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap()
    }

    /// A paddock over the west half, and 100 cows on it since `days` ago.
    async fn stock(&self, days: i64) -> (String, String) {
        let (paddock, herd) = ("pad_west".to_owned(), "hrd_cows".to_owned());
        let now = time::now();
        let p = json!({ "id": paddock, "name": "West", "geometry": west(), "area_ha": 17.0, "status": "resting", "created_at": now });
        self.ctx.store().insert_paddock(&serde_json::from_value(p).unwrap()).await.unwrap();
        let h = json!({ "id": herd, "name": "Cows", "species": "cattle", "count": 100, "paddock_id": paddock, "timer_minutes": 60, "created_at": now });
        self.ctx.store().insert_herd(&serde_json::from_value(h).unwrap()).await.unwrap();
        sqlx::query("UPDATE herd_history SET at = ? WHERE herd_id = ?")
            .bind(time::to_db(&(time::now() - chrono::Duration::days(days))))
            .bind(&herd)
            .execute(self.ctx.db())
            .await
            .unwrap();
        (paddock, herd)
    }

    async fn describe(&self, args: Value) -> Result<Value, op_core::ApiError> {
        self.ctx.tools().call(&self.ctx, "describe_land", args, None, Identity::owner(Via::Local), &op_core::tools::ToolScope::Full).await
    }
}

const GREEN: (&str, i64, u16, u16) = ("green", 4, 5000, 4);

#[tokio::test]
async fn drawing_the_boundary_imports_the_farms_ground_and_agents_can_read_it() {
    let t = setup(World {
        // This week, a cloudy day after it, and the same week in two past years, less green.
        passes: vec![("cloud", 2, 5000, 9), GREEN, ("a-year-ago", 366, 4000, 4), ("two-years-ago", 731, 4000, 5)],
        ..Default::default()
    })
    .await;
    t.run(t.soon()).await;
    assert!(t.asked().is_empty(), "no boundary: nobody learns where the farm is");

    t.draw_boundary().await;
    t.run(time::now()).await;
    assert!(t.asked().is_empty(), "still being drawn");
    t.run(t.soon()).await;
    assert_eq!(t.status().await, [Status::Ready; 6]);

    let west_half = json!({ "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) });
    let v = t.describe(json!({ "geometry": west_half })).await.unwrap();
    assert_eq!(v["covered"], 1.0);
    // 1 m up per 10 m north: a 10 % slope facing south.
    assert!((v["terrain"]["slope_mean_pct"].as_f64().unwrap() - 10.0).abs() < 0.2, "{v}");
    assert_eq!(v["terrain"]["faces"], json!({ "south": 1.0 }));
    assert_eq!(v["terrain"]["steep_share"], 0.0);
    assert_eq!(v["soils"].as_array().unwrap().len(), 1);
    assert_eq!((v["soils"][0]["name"].as_str(), v["soils"][0]["share"].as_f64()), (Some("Ivan silt loam"), Some(1.0)));
    assert_eq!(v["soils"][0]["production_kg_ha_yr"], 8894.0, "7935 lb an acre");
    let flood = v["flood"].as_array().unwrap();
    assert_eq!((flood.len(), flood[0]["zone"].as_str(), flood[0]["kind"].as_str()), (2, Some("AE"), Some("high")), "the worst first: {v}");
    assert!(
        (flood[0]["share"].as_f64().unwrap() - 0.5).abs() < 0.03 && (flood[1]["share"].as_f64().unwrap() - 0.5).abs() < 0.03,
        "no ground counts twice: {v}"
    );
    let east = json!({ "type": "Polygon", "coordinates": rect(-96.4745, 38.587, -96.471, 38.593) });
    let soil = t.describe(json!({ "geometry": east })).await.unwrap()["soils"][0].clone();
    assert_eq!((soil["pasture_kg_ha_yr"].as_f64(), soil.get("production_kg_ha_yr")), (Some(6904.0), None), "3.5 tons of hay an acre beats 5.5 AUM: {soil}");
    // (5000-1000 - (2000-1000)) / (4000 + 1000); the cloudy pass after it says nothing.
    let g = &v["greenness"];
    assert!((g["latest"]["ndvi"].as_f64().unwrap() - 0.6).abs() < 0.005, "{g}");
    assert!((g["usual_ndvi"].as_f64().unwrap() - 0.5).abs() < 0.005, "{g}");
    assert_eq!(g["usual_passes"], 2);
    assert_eq!(g["recent"].as_array().unwrap().len(), 1);
    let days = t.get("/api/land-data/passes").await;
    let dates: Vec<&str> = days.as_array().unwrap().iter().map(|d| d["date"].as_str().unwrap()).collect();
    assert_eq!(dates.len(), 3, "the cloudy day has nothing to show: {days}");
    assert!(dates.is_sorted() && days[2]["clear"].as_f64().unwrap() > 0.5, "{days}");

    let e = t.describe(json!({ "geometry": { "type": "Polygon", "coordinates": rect(-90.0, 38.0, -89.9, 38.1) } })).await.unwrap_err();
    assert!(e.message.contains("No land data for that ground"), "{}", e.message);
    assert!(t.describe(json!({})).await.is_err());
}

#[tokio::test]
async fn what_is_stored_is_not_fetched_again_but_new_passes_are() {
    let t = setup(World { passes: vec![GREEN], ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    t.asked();
    t.run(t.soon()).await;
    assert!(t.asked().is_empty());

    t.world.lock().unwrap().passes.push(("newer", 1, 3000, 4));
    t.run(t.soon() + chrono::Duration::hours(13)).await;
    let asked = t.asked();
    assert!(!asked.contains(&"elevation") && !asked.contains(&"soil"));
    assert_eq!(asked.iter().filter(|a| **a == "crop").count(), 1, "only the new pass");

    refresh(&t.ctx).await.unwrap();
    t.run(t.soon()).await;
    let asked = t.asked();
    assert!(asked.contains(&"elevation") && asked.contains(&"soil") && asked.contains(&"passes"), "{asked:?}");
}

#[tokio::test]
async fn a_service_that_is_down_holds_up_nothing_else_and_is_tried_again() {
    let t = setup(World { passes: vec![GREEN], soil_down: true, ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    assert_eq!(t.status().await, [Status::Ready, Status::Failed, Status::Ready, Status::Ready, Status::Ready, Status::Ready]);
    assert_eq!(t.asked().iter().filter(|a| **a == "soil").count(), 3, "three tries");

    t.world.lock().unwrap().soil_down = false;
    t.run(t.soon()).await;
    assert!(t.asked().is_empty(), "not again at once");
    t.run(t.soon() + chrono::Duration::hours(2)).await;
    assert_eq!(t.status().await[1], Status::Ready);
}

/// The 3DEP service once answered for a box 300 m off on each side, and the heights looked fine.
#[tokio::test]
async fn heights_of_other_ground_are_refused() {
    let t = setup(World { passes: vec![GREEN], moves_the_box: true, ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    let elevation = states(&t.ctx).await.unwrap().remove(0);
    assert_eq!(elevation.status, Status::Failed);
    assert!(elevation.reason.unwrap().contains("not the ground asked for"));
}

#[tokio::test]
async fn ground_the_us_surveys_do_not_cover_still_gets_satellite() {
    let t = setup(World { passes: vec![GREEN], abroad: true, ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    assert_eq!(t.status().await, [Status::Unavailable, Status::Unavailable, Status::Unavailable, Status::Ready, Status::Ready, Status::Ready]);
    let v = t.describe(json!({ "geometry": { "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) } })).await.unwrap();
    assert!(v.get("terrain").is_none() && v.get("soils").is_none() && v.get("flood").is_none() && v["greenness"]["latest"].is_object());
}

#[tokio::test]
async fn a_boundary_nudged_keeps_the_data_and_one_moved_away_starts_over() {
    let t = setup(World { passes: vec![GREEN], ..Default::default() }).await;
    let id = t.draw_boundary().await;
    t.run(t.soon()).await;
    let before = load_grid(&t.ctx).await.unwrap().unwrap();
    t.asked();

    let to = |ring| json!({ "geometry": { "type": "Polygon", "coordinates": ring } });
    op_core::features_api::update_feature(&t.ctx, &id, &to(rect(-96.481, 38.585, -96.47, 38.595))).await.unwrap();
    t.run(t.soon()).await;
    assert!(t.asked().is_empty(), "about 90 m, inside the margin");

    op_core::features_api::update_feature(&t.ctx, &id, &to(rect(-96.52, 38.585, -96.47, 38.595))).await.unwrap();
    t.run(t.soon()).await;
    assert_eq!(t.status().await, [Status::Ready; 6]);
    assert_ne!(load_grid(&t.ctx).await.unwrap().unwrap(), before);
}

#[tokio::test]
async fn the_daily_decision_sees_the_land_and_the_water() {
    let t = setup(World { passes: vec![GREEN], ..Default::default() }).await;
    let post = |path: &'static str, body: Value| {
        use tower::ServiceExt;
        let app =
            op_core::with_identity(Router::new().merge(op_core::router()).merge(op_engine::router()).with_state(t.ctx.clone()), Identity::owner(Via::Local));
        async move {
            let req = axum::http::Request::post(path)
                .header("host", "127.0.0.1")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .unwrap();
            let res = app.oneshot(req).await.unwrap();
            assert!(res.status().is_success(), "{path}: {}", res.status());
        }
    };
    post("/api/farm", json!({ "name": "Test farm", "timezone": "America/Chicago", "center": [-96.475, 38.59] })).await;
    post("/api/paddocks", json!({ "name": "West", "geometry": { "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) } })).await;
    post("/api/herds", json!({ "name": "Cows", "species": "cattle", "count": 40 })).await;
    let water = t.feature(FeatureKind::Water, FeatureGeometry::Point([-96.478, 38.59])).await;
    let herd = t.ctx.store().list_herds().await.unwrap().remove(0);
    let paddock = t.ctx.store().list_paddocks().await.unwrap().remove(0).id;

    let before = op_engine::context::assemble(&t.ctx, &herd, false, &|_| {}).await.unwrap().context;
    assert!(before["land"].is_null(), "nothing imported yet");
    assert_eq!(before["map_features"][0]["id"], json!(water));

    t.draw_boundary().await;
    t.run(t.soon()).await;
    let c = op_engine::context::assemble(&t.ctx, &herd, false, &|_| {}).await.unwrap().context;
    let land = &c["land"]["paddocks"][&paddock];
    assert_eq!(land["soils"][0]["name"], "Ivan silt loam");
    assert!(land["greenness"]["latest"]["ndvi"].is_number());
    assert!(land["greenness"].get("recent").is_none(), "the list is describe_land's");
    assert_eq!(c["map_features"].as_array().unwrap().len(), 1, "the farm boundary isn't listed");
}

#[tokio::test]
async fn grass_grows_from_the_weather_and_a_herd_on_record_eats_it() {
    let t = setup(World { passes: vec![GREEN], ..Default::default() }).await;
    let (paddock, _) = t.stock(7).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;

    let grazed = t.describe(json!({ "paddock_id": paddock })).await.unwrap()["grass"].clone();
    let east = json!({ "type": "Polygon", "coordinates": rect(-96.4745, 38.587, -96.471, 38.593) });
    let rested = t.describe(json!({ "geometry": east })).await.unwrap()["grass"].clone();
    // 100 cows at 11.8 kg, six to seven days, over about 17.4 ha.
    let eaten = grazed["eaten_kg_ha_week"].as_f64().unwrap();
    assert!((380.0..490.0).contains(&eaten), "{grazed}");
    assert_eq!(rested["eaten_kg_ha_week"], 0.0);
    assert!(rested["growth_kg_ha_day"].as_f64().unwrap() > 10.0, "{rested}");
    let days = rested["days"].as_array().unwrap();
    assert_eq!(rested["in_a_week_kg_ha"], days[97][1], "left alone in the forecast weather");
    assert!((days[90][1].as_f64().unwrap() - rested["standing_kg_ha"].as_f64().unwrap()).abs() <= 25.0, "{rested}");
    assert!(rested.get("held_by").is_none());

    let about = t.get("/api/land-data/grass").await;
    let days: Vec<&str> = about["days"].as_array().unwrap().iter().map(|d| d.as_str().unwrap()).collect();
    assert_eq!(days.len(), 98, "90 days back, today, a week ahead");
    assert!(days.is_sorted() && days[90] == about["date"] && about.get("made_from").is_none(), "{about}");
    assert_eq!(about["check"]["passes"], 0, "one pass has nothing before it to compare with");
    assert_eq!(t.get("/api/land-data").await["grass"], about["date"]);
    let l = t.get(&format!("/api/land-data/layers/grass?date={}", days[97])).await;
    let v = l["values"].as_array().unwrap();
    let middle = (l["ny"].as_u64().unwrap() / 2 * l["nx"].as_u64().unwrap() + l["nx"].as_u64().unwrap() / 2) as usize;
    assert!(v[0].is_null() && v[middle].as_f64().unwrap() > 0.0, "only the farm's own ground");
}

#[tokio::test]
async fn a_pass_says_how_much_stands_whatever_nobody_wrote_down() {
    const IDS: [&str; 12] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"];
    let stands = async |swir2: u16| {
        let t = setup(World { passes: IDS.iter().zip(0..).map(|(id, d)| (*id, d * 8, 4000, 4)).collect(), swir2: Some(swir2), ..Default::default() }).await;
        t.draw_boundary().await;
        t.run(t.soon()).await;
        t.describe(json!({ "geometry": west() })).await.unwrap()["grass"].clone()
    };
    // The same greenness both times: infrared tells a grazed stand from an old one.
    let (short, old) = (stands(2700).await, stands(2250).await);
    let of = |v: &Value, k: &str| v[k].as_f64().unwrap();
    assert!((1000.0..2000.0).contains(&of(&short, "standing_kg_ha")), "{short}");
    assert!(of(&old, "standing_kg_ha") > 1.5 * of(&short, "standing_kg_ha"), "{old}");
    let (low, high) = (of(&short, "likely_low_kg_ha") / of(&short, "standing_kg_ha"), of(&short, "likely_high_kg_ha") / of(&short, "standing_kg_ha"));
    assert!((low - 0.5).abs() < 0.01 && (high - 1.55).abs() < 0.01, "{short}");
}

/// A farm imported before there was infrared or a pasture yield gets both by itself.
#[tokio::test]
async fn an_older_import_is_brought_up_to_date() {
    let t = setup(World { passes: vec![GREEN, ("cloud", 2, 5000, 9)], ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    sqlx::query("UPDATE land_scenes SET ndti = NULL").execute(t.ctx.db()).await.unwrap();
    let migration = include_str!("../../op-core/migrations/0993_land_ndti.sql");
    for sql in migration.split(';').filter(|s| s.contains("UPDATE ")) {
        sqlx::query(sql).execute(t.ctx.db()).await.unwrap();
    }
    t.asked();
    t.run(t.soon()).await;
    let asked = t.asked();
    assert!(asked.contains(&"soil") && !asked.contains(&"elevation"), "{asked:?}");
    assert_eq!(asked.iter().filter(|a| **a == "crop").count(), 1, "the clear day, not the cloudy one");
    let seen: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM land_scenes WHERE ndti IS NOT NULL").fetch_one(t.ctx.db()).await.unwrap();
    assert_eq!(seen, 1);
    assert_eq!(t.status().await, [Status::Ready; 6]);
}

#[tokio::test]
async fn woods_hold_no_grass_and_cattle_eat_from_the_open_ground() {
    let t = setup(World { passes: vec![GREEN], woods: true, cover_down: true, ..Default::default() }).await;
    t.stock(7).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    assert_eq!(t.status().await, [Status::Ready; 6], "a map that is down holds up nothing");
    // 300 m either side of the farm's middle, and a strip wholly in the woods.
    let (both, wood) = (rect(-96.4785, 38.587, -96.4715, 38.593), rect(-96.479, 38.587, -96.477, 38.593));
    let grass = async |ring: &Vec<Vec<[f64; 2]>>| t.describe(json!({ "geometry": { "type": "Polygon", "coordinates": ring } })).await.unwrap()["grass"].clone();
    assert_eq!(grass(&both).await["open_share"], 1.0, "nobody knows of any trees");
    let open = grass(&both).await["standing_kg_ha"].as_f64().unwrap();

    t.world.lock().unwrap().cover_down = false;
    t.run(t.soon() + chrono::Duration::hours(13)).await;
    let v = grass(&both).await;
    assert!((v["open_share"].as_f64().unwrap() - 0.5).abs() < 0.02, "{v}");
    assert!(v["standing_kg_ha"].as_f64().unwrap() > 0.5 * open, "a hectare of open ground, not of the whole: {v}");
    assert!(grass(&wood).await.is_null(), "all trees");
    t.asked();
    t.run(t.soon() + chrono::Duration::hours(26)).await;
    assert!(!t.asked().contains(&"cover"), "once is enough");
}

#[tokio::test]
async fn a_pond_grows_no_grass() {
    const IDS: [&str; 10] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let t = setup(World { passes: IDS.iter().zip(1..).map(|(id, d)| (*id, d * 5, 5000, 4)).collect(), pond: true, ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    let l = t.get("/api/land-data/layers/grass").await;
    let nx = l["nx"].as_u64().unwrap() as usize;
    // The boundary starts 50 cells in.
    let at = |x: usize, y: usize| l["values"][y * nx + x].clone();
    assert!(at(POND - 2, POND - 2).is_null() && at(POND + 2, POND + 2).as_f64().unwrap() > 0.0);
}

#[tokio::test]
async fn collars_say_which_part_of_a_paddock_was_eaten() {
    let t = setup(World::default()).await;
    let (_, herd) = t.stock(7).await;
    // Every fix of the last three days in one 50 m square of the paddock.
    sqlx::query("INSERT INTO coverage_grid (id, lon0, lat0, created_at) VALUES (1, -96.478, 38.588, '')").execute(t.ctx.db()).await.unwrap();
    for (d, x, y) in (1..4).flat_map(|d| (0..5).flat_map(move |x| (0..5).map(move |y| (d, x, y)))) {
        let date = (time::now() - chrono::Duration::days(d)).date_naive().to_string();
        sqlx::query("INSERT INTO coverage_days (date, herd_id, cx, cy, n, acc_hist, expected, got) VALUES (?, ?, ?, ?, 9, '[]', 9, 9)")
            .bind(date)
            .bind(&herd)
            .bind(x)
            .bind(y)
            .execute(t.ctx.db())
            .await
            .unwrap();
    }
    t.draw_boundary().await;
    t.run(t.soon()).await;
    let at = |w: f64| json!({ "geometry": { "type": "Polygon", "coordinates": rect(w, 38.5881, w + 0.0004, 38.5884) } });
    let there = t.describe(at(-96.4779)).await.unwrap()["grass"].clone();
    let away = t.describe(at(-96.4768)).await.unwrap()["grass"].clone();
    assert!(there["eaten_kg_ha_week"].as_f64().unwrap() > 4.0 * away["eaten_kg_ha_week"].as_f64().unwrap(), "{there} {away}");
    assert!(there["standing_kg_ha"].as_f64().unwrap() < 0.6 * away["standing_kg_ha"].as_f64().unwrap(), "{there} {away}");
}

#[tokio::test]
async fn a_measured_height_or_logged_hay_changes_the_grass() {
    let t = setup(World::default()).await;
    let (paddock, herd) = t.stock(7).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    let grass = async || t.describe(json!({ "paddock_id": paddock })).await.unwrap()["grass"].clone();
    let before = grass().await;

    // From tomorrow back: an hour on from late evening is the next day.
    for d in -1..8 {
        sqlx::query("INSERT INTO feed_log (id, herd_id, date, kg_dm, kind, created_at) VALUES (?, ?, ?, 1180, 'hay', '')")
            .bind(format!("fed_{d}"))
            .bind(&herd)
            .bind((time::now() - chrono::Duration::days(d)).date_naive().to_string())
            .execute(t.ctx.db())
            .await
            .unwrap();
    }
    t.run(t.soon()).await;
    assert_eq!(grass().await, before, "not made again within the hour");
    t.run(t.soon() + chrono::Duration::hours(1)).await;
    let fed = grass().await;
    assert_eq!(fed["eaten_kg_ha_week"], 0.0, "all hay: {fed}");
    assert!(fed["standing_kg_ha"].as_f64() > before["standing_kg_ha"].as_f64());

    let then = t.soon() + chrono::Duration::hours(1);
    sqlx::query("INSERT INTO paddock_heights (id, paddock_id, at, height_cm, by, created_at) VALUES ('hgt_1', ?, ?, 12.7, '{}', ?)")
        .bind(&paddock)
        .bind(time::to_db(&then))
        .bind(time::to_db(&then))
        .execute(t.ctx.db())
        .await
        .unwrap();
    t.run(then).await;
    let v = grass().await;
    assert!((v["standing_kg_ha"].as_f64().unwrap() - 1680.0).abs() < 5.0, "5 inches at 336 kg/ha: {v}");
    let width = |v: &Value| (v["likely_high_kg_ha"].as_f64().unwrap() - v["likely_low_kg_ha"].as_f64().unwrap()) / v["standing_kg_ha"].as_f64().unwrap();
    assert!(width(&v) < 0.35 && width(&fed) > 1.0, "measured is surer than guessed: {v} {fed}");
}

#[tokio::test]
async fn without_weather_there_is_no_grass_and_it_comes_when_the_weather_does() {
    let t = setup(World { passes: vec![GREEN], weather_down: true, ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    assert_eq!(t.status().await, [Status::Ready, Status::Ready, Status::Ready, Status::Failed, Status::Ready, Status::Ready]);
    let v = t.describe(json!({ "geometry": west() })).await.unwrap();
    assert!(v.get("grass").is_none() && v["greenness"].is_object());

    t.world.lock().unwrap().weather_down = false;
    t.run(t.soon() + chrono::Duration::hours(2)).await;
    assert!(t.describe(json!({ "geometry": west() })).await.unwrap()["grass"].is_object());
    // Three years are asked for once; after that only the last days and the forecast.
    t.asked();
    t.run(t.soon() + chrono::Duration::hours(9)).await;
    assert_eq!(t.asked(), ["weather"]);
}

#[tokio::test]
async fn trees_stand_where_the_map_has_them_until_the_satellite_sees_bare_ground() {
    // Two hardly green summers ago, and now: 0.2, then 0.6.
    let t = setup(World { passes: vec![("bare", 20, 2500, 5)], ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    assert!(t.asked().contains(&"trees"));
    let none = t.get("/api/land-data/trees").await;
    assert_eq!(none["trees"], json!([]), "nothing has been green here for a year: they were felled");

    t.world.lock().unwrap().passes.push(GREEN);
    t.run(t.soon() + chrono::Duration::hours(13)).await;
    assert!(!t.asked().contains(&"trees"), "the map doesn't change: it is read once");
    let v = t.get("/api/land-data/trees").await;
    let trees = v["trees"].as_array().unwrap();
    // The grid is about 1,870 by 2,110 m; the squares are 512 pixels of 1.19 m on the web map, 478 m here.
    assert!((12..=20).contains(&trees.len()), "{v}");
    let at = |t: &Value, k: usize| t[k].as_f64().unwrap();
    let mut columns: Vec<f64> = trees.iter().map(|t| at(t, 0)).collect();
    columns.sort_by(f64::total_cmp);
    columns.dedup_by(|a, b| (*a - *b).abs() < 2.0);
    assert!(columns.windows(2).all(|c| (c[1] - c[0] - 478.0).abs() < 3.0), "{columns:?}");
    for tree in trees {
        assert!((at(tree, 2) - 20.0).abs() <= 1.0 && (3.0..8.0).contains(&at(tree, 3)), "{tree}");
        assert!(at(tree, 0) < v["width_m"].as_f64().unwrap() && at(tree, 1) < v["height_m"].as_f64().unwrap());
    }
    // Greenest today: in full leaf. Before that pass: a third of it, and a day long before any pass isn't known.
    let today = time::now().date_naive();
    let leaves = |d: i64| format!("/api/land-data/layers/leaves?date={}", today - chrono::Duration::days(d));
    assert_eq!(t.get(&leaves(0)).await["values"][0], 1.0);
    assert_eq!(t.get(&leaves(200)).await["values"][0], Value::Null);
}

#[tokio::test]
async fn ground_nobody_mapped_trees_on_has_everything_else() {
    let t = setup(World { passes: vec![GREEN], no_tree_map: true, ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    let s = states(&t.ctx).await.unwrap();
    let of = |p: &str| s.iter().find(|s| s.provider.contains(p)).unwrap();
    assert_eq!((of("canopy").status, of("Sentinel-2").status), (Status::Unavailable, Status::Ready));
    assert!(of("canopy").reason.as_ref().unwrap().contains("no map of trees"));
}

#[tokio::test]
async fn each_day_of_grass_says_how_green_it_is() {
    let t = setup(World { passes: vec![GREEN], ..Default::default() }).await;
    t.draw_boundary().await;
    t.run(t.soon()).await;
    let days = t.get("/api/land-data/grass").await;
    assert!((days["kg_ha_per_cm"].as_f64().unwrap() - 132.3).abs() < 0.1, "{days}");
    for day in [days["days"][0].clone(), days["date"].clone()] {
        let of = |name: &str| format!("/api/land-data/layers/{name}?date={}", day.as_str().unwrap());
        let (grass, green) = (t.get(&of("grass")).await, t.get(&of("grass_green")).await);
        let known = |v: &Value| v["values"].as_array().unwrap().iter().filter_map(Value::as_f64).collect::<Vec<_>>();
        assert_eq!(known(&grass).len(), known(&green).len());
        assert!(!known(&green).is_empty() && known(&green).iter().all(|v| (0.05..=1.0).contains(v)), "{day}");
    }
}
