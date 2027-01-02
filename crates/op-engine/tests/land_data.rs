//! Land data end to end against a local stand-in for the three outside
//! services, which answers in their own formats: what is imported when the farm
//! boundary is drawn, moved, or a service is down, and what agents then read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use op_core::features::{FeatureGeometry, FeatureKind, NewFeature, insert_feature};
use op_core::{Ctx, Identity, Via, time};
use op_engine::land_data::sources::Services;
use op_engine::land_data::{Status, load_grid, reconcile, refresh, states};
use serde_json::{Value, json};
use tower::ServiceExt;

/// What the stand-in answers and what it was asked.
#[derive(Default)]
struct World {
    /// `(id, days ago, near infrared, scene class)`; red is always 2000.
    passes: Vec<(&'static str, i64, u16, u16)>,
    soil_down: bool,
    abroad: bool,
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
        ["mukey", "muname", "drclassdcd", "flodfreqdcd", "aws0100wta", "rsprod", "ecosite"],
        ["11", "Ivan silt loam", "Well drained", "Frequent", "20.91", "7935", "Loamy Lowland"],
        ["22", "Clime-Sogn complex", null, "None", "9.45", null, null],
    ] }))
    .into_response()
}

async fn search(State(w): State<W>, Json(q): Json<Value>) -> Json<Value> {
    let mut w = w.lock().unwrap();
    w.asked.push("passes");
    let (from, to) = q["datetime"].as_str().unwrap().split_once('/').unwrap();
    let at = |d: i64| (time::now() - chrono::Duration::days(d)).format("%Y-%m-%dT17:17:29.024000Z").to_string();
    let found = w.passes.iter().filter(|p| at(p.1).as_str() >= from && at(p.1).as_str() <= to);
    Json(json!({ "features": found
        .map(|p| json!({ "id": p.0, "properties": { "datetime": at(p.1), "s2:processing_baseline": "05.13" } }))
        .collect::<Vec<_>>() }))
}

async fn crop(State(w): State<W>, Path((_, size)): Path<(String, String)>, Query(q): Query<Vec<(String, String)>>) -> Vec<u8> {
    let mut w = w.lock().unwrap();
    w.asked.push("crop");
    let item = &q.iter().find(|(k, _)| k == "item").unwrap().1;
    let (_, _, nir, class) = *w.passes.iter().find(|p| p.0 == item).unwrap();
    let (nx, ny) = size.trim_end_matches(".npy").split_once('x').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    let header = format!("{{'descr': '<u2', 'fortran_order': False, 'shape': (4, {ny}, {nx}), }}\n");
    let mut b = b"\x93NUMPY\x01\0".to_vec();
    b.extend((header.len() as u16).to_le_bytes());
    b.extend(header.bytes());
    b.extend([2000, nir, class, 255].iter().flat_map(|v: &u16| v.to_le_bytes().repeat(nx * ny)));
    b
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
        .route("/search", post(search))
        .route("/crop/{bbox}/{size}", get(crop))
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
        passes: format!("{at}/search"),
        crop: format!("{at}/crop"),
        retry: Duration::from_millis(1),
    };
    T { _dir: dir, ctx, world, services }
}

fn rect(w: f64, s: f64, e: f64, n: f64) -> Vec<Vec<[f64; 2]>> {
    vec![vec![[w, s], [e, s], [e, n], [w, n], [w, s]]]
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
    assert_eq!(t.status().await, [Status::Ready; 3]);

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
    assert_eq!(t.status().await, [Status::Ready, Status::Failed, Status::Ready]);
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
    assert_eq!(t.status().await, [Status::Unavailable, Status::Unavailable, Status::Ready]);
    let v = t.describe(json!({ "geometry": { "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) } })).await.unwrap();
    assert!(v.get("terrain").is_none() && v.get("soils").is_none() && v["greenness"]["latest"].is_object());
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
    assert_eq!(t.status().await, [Status::Ready; 3]);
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
