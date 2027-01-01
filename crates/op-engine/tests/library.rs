//! The land library and Alexandria end to end against a local stand-in for
//! Firecrawl, which answers in its own envelope: what is asked when the farm
//! boundary is drawn, what is never asked twice, what it may cost, and what
//! the farm and its agents read of it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use op_core::features::{FeatureGeometry, FeatureKind, NewFeature, insert_feature};
use op_core::tools::ToolScope;
use op_core::{Ctx, Identity, Polygon, Role, Via, time};
use op_engine::alexandria::{self, Call, Limits, SECRET, Service};
use op_engine::library::{self, Due, Layer, Scope, What};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

const KEY: &str = "fc-test";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUg==";

/// What the stand-in does and what it was asked.
#[derive(Default)]
struct World {
    /// `place/history` is in the catalogue.
    records: bool,
    /// Refuse this provider's terms, as a whole request.
    terms: Option<&'static str>,
    /// Kinds of record whose source doesn't answer.
    down: Vec<&'static str>,
    /// Kinds of record added since, and about what for.
    added: Vec<(&'static str, i64)>,
    /// Who the crops come from, besides the archive.
    crops_from: Vec<&'static str>,
    /// It lists these before the others.
    first: Vec<&'static str>,
    /// It lists no kinds at all.
    blank: bool,
    /// Fail these capabilities.
    broken: Vec<&'static str>,
    /// Answer this many requests with 503 first.
    unresolved: usize,
    /// Answer nothing until this has a permit.
    held: Option<Arc<Semaphore>>,
    /// `provider/capability` and options of every call that ran, free ones aside.
    asked: Vec<(String, Value)>,
    ids: Vec<String>,
}
type W = Arc<Mutex<World>>;

fn months(o: &Value) -> Vec<Value> {
    let (y, m) = o["start"].as_str().unwrap().split_once('-').unwrap();
    let today = time::now().date_naive();
    let last = o["end"].as_str().map_or(format!("{}-{:02}", today.year(), today.month()), str::to_owned);
    let mut at = NaiveDate::from_ymd_opt(y.parse().unwrap(), m.parse().unwrap(), 1).unwrap();
    let mut out = Vec::new();
    while at.format("%Y-%m").to_string() <= last {
        out.push(json!({ "month": at.format("%Y-%m").to_string(), "precip_mm": if at.year() == 2012 { 20.0 } else { 60.0 }, "tavg_c": 12.0 }));
        at = at + chrono::Months::new(1);
    }
    out
}

fn answer(what: &str, o: &Value) -> Value {
    let today = time::now().date_naive();
    let day = |n: i64| (today - chrono::Duration::days(n)).to_string();
    let source = |name: &str| json!([{ "name": name, "url": "https://example.org/" }]);
    match what {
        "rcc-acis-org/weather-history/area_lookup" => {
            json!({ "counties": [{ "id": "20015", "name": "Butler County", "state": "KS" }], "basins": [{ "id": "11030018", "name": "Whitewater" }], "climate_divisions": [], "forecast_offices": [], "sources": source("ACIS") })
        }
        "api-weather-gov/weather/alerts_active" => {
            json!({ "count": 1, "alerts": [{ "event": "Winter Storm Warning", "severity": "Severe", "headline": "Snow", "ends": (time::now() + chrono::Duration::hours(9)).to_rfc3339() }], "sources": source("National Weather Service") })
        }
        "droughtmonitor-unl-edu/drought/drought_current" => {
            json!({ "dominant": "D2", "worst": "D3", "in_drought": true, "map_date": day(3), "categories": [{ "code": "D2", "label": "Severe Drought", "percent": 80 }, { "code": "D3", "label": "Extreme Drought", "percent": 20 }], "sources": source("U.S. Drought Monitor") })
        }
        "droughtmonitor-unl-edu/drought/drought_history" => {
            let year = o["start"].as_str().unwrap()[..4].to_owned();
            json!({ "counties": [{ "name": "Butler County", "weeks": [{ "map_date": format!("{year}-07-10"), "valid_start": format!("{year}-07-10"), "valid_end": format!("{year}-07-16"), "none": 0, "d0": 0, "d1": 0, "d2": 100, "d3": 0, "d4": 0 }] }], "sources": source("U.S. Drought Monitor") })
        }
        "rcc-acis-org/weather-history/monthly_climate_history" => json!({ "months": months(o), "sources": source("NOAA nClimGrid") }),
        "open-meteo-com/weather/historical_daily" => {
            let of = |k: &str| o[k].as_str().unwrap().parse::<NaiveDate>().unwrap();
            let daily: Vec<Value> = of("start_date")
                .iter_days()
                .take_while(|d| *d <= of("end_date"))
                .map(|d| json!({ "date": d, "temperature_min_c": 20.0, "temperature_max_c": 35.0, "precipitation_sum_mm": 2.0 }))
                .collect();
            json!({ "daily": daily, "timezone": o["timezone"] })
        }
        "earth-search-aws-element84-com/satellite-imagery/search_scenes" => {
            let date = o["end"].as_str().map_or(day(5), str::to_owned);
            json!({ "scenes": [{ "id": format!("S2A_{}", date.replace('-', "")), "date": date, "cloud_cover_pct": 3.0, "covers_geometry": true }], "sources": source("Element 84 Earth Search") })
        }
        "earth-search-aws-element84-com/satellite-imagery/render_clip" => {
            let id = o["scene_id"].as_str().unwrap().trim_start_matches("S2A_");
            json!({ "date": format!("{}-{}-{}", &id[..4], &id[4..6], &id[6..]), "width": 90, "height": 220, "epsg": 32614, "pixel_size_m": 10, "image_png_base64": PNG,
                    "bounds_utm": { "xmin": 719_500.0, "ymin": 4_273_000.0, "xmax": 720_400.0, "ymax": 4_275_200.0 }, "sources": source("Element 84 Earth Search") })
        }
        "psu-edu/university/search_extension_guides" => json!({ "items": [{ "name": "Fescue", "summary": "S", "url": "https://extension.psu.edu/fescue" }] }),
        "wisc-edu/university/search_extension" => {
            json!({ "posts": [{ "title": "Clover", "excerpt": "<p>E</p>", "url": "https://extension.wisc.edu/clover" }] })
        }
        "x/dear" => json!({ "rows": [] }),
        other => panic!("nobody has {other}"),
    }
}

/// What `place/history` can look up at the farm, and about what for.
const KINDS: [(&str, i64); 6] = [("biomass_grass", 5), ("crops", 5), ("fire", 5), ("old_maps", 10), ("people", 5), ("soils", 5)];

/// `place/history` by its own rules: what it would refuse is refused here. Free
/// itself, it says what its sources cost.
fn history(w: &World, o: &Value) -> Result<Value, Value> {
    let no = |m: &str| Err(json!({ "code": "invalid_option", "message": m, "status": 400 }));
    let takes = ["lat", "lon", "address", "geometry", "parcel_id", "radius_m", "place_name", "date", "from", "to", "layers", "include_nearby", "max_credits"];
    if let Some(k) = o.as_object().unwrap().keys().find(|k| !takes.contains(&k.as_str())) {
        return no(&format!("place/history does not take {k}."));
    }
    let place = json!({ "lat": o["lat"], "lon": o["lon"], "radius_m": o["radius_m"], "basis": "point sent" });
    if !o["lat"].is_f64() || !o["lon"].is_f64() || o["radius_m"].as_i64().is_none_or(|r| !(50..=5000).contains(&r)) {
        return no("Say where.");
    }
    let Some(layers) = o.get("layers") else {
        let sources = |n: &str| ["The Archive"].into_iter().chain(w.crops_from.iter().copied().filter(|_| n == "crops")).collect::<Vec<_>>();
        let mut list: Vec<Value> = KINDS
            .iter()
            .chain(&w.added)
            .filter(|_| !w.blank)
            .map(|(n, c)| json!({ "name": n, "group": "land", "available": true, "about": "A", "from": "1986-01-01", "to": "today", "sources": sources(n), "credits": c }))
            .collect();
        list.sort_by_key(|k| !w.first.iter().any(|f| k["name"] == *f));
        if w.blank {
            return Ok(json!({ "status": "layers_available", "location": place, "available_layers": list, "providerCredits": 0, "billingComplete": true }));
        }
        list.push(json!({ "name": "deeds", "group": "developer", "available": false, "about": "Sales and deeds", "covers": "Los Angeles County" }));
        return Ok(json!({ "status": "layers_available", "location": place, "available_layers": list, "providerCredits": 0, "billingComplete": true }));
    };
    let day = |k: &str| o[k].as_str().and_then(|d| d.parse::<NaiveDate>().ok()).filter(|d| *d <= time::now().date_naive());
    let window = match (day("date"), day("from"), day("to")) {
        (Some(d), None, None) => [d, d],
        (None, Some(f), Some(t)) if f <= t => [f, t],
        _ => return no("Layers need a time: send date for one day, or from with to."),
    };
    let most = o["max_credits"].as_i64().unwrap_or(100);
    assert!((0..=200).contains(&most));
    let mut spent = 0;
    let mut of = serde_json::Map::new();
    for name in layers.as_array().unwrap().iter().map(|l| l.as_str().unwrap()) {
        let Some((_, cost)) = KINDS.iter().chain(&w.added).find(|k| k.0 == name) else { return no("layers must be a non-empty list.") };
        let source = json!({ "name": "The Archive", "url": "https://example.org/", "license": "CC0 1.0", "provider": "x", "retrieved_at": "today" });
        let year = json!({ "from": "2012-01-01", "to": "2012-12-31", "basis": "calendar year" });
        let hit = window[0].year() <= 2012 && window[1].year() >= 2012;
        let record = json!({ "summary": format!("{name} in 2012"), "data": { "year": 2012 }, "describes": year, "source": source, "match": if hit { "on_date" } else { "before" } });
        of.insert(
            name.into(),
            match name {
                _ if w.down.contains(&name) => json!({ "status": "error", "records": [], "note": "The map server is down." }),
                "fire" => json!({ "status": "empty", "records": [] }),
                _ if hit => json!({ "status": "hit", "records": [record] }),
                _ => json!({ "status": "nearby_only", "records": [], "nearby": [record] }),
            },
        );
        spent += if w.down.contains(&name) { 0 } else { *cost };
    }
    assert!(spent <= most);
    Ok(
        json!({ "status": "hit", "location": place, "window": { "from": window[0], "to": window[1] }, "layers": of, "providerCredits": spent, "maxCredits": most, "billingComplete": true }),
    )
}

/// As the live one answers: a name it doesn't list, or one with its provider in front, fails the search.
fn catalogue(w: &World, o: &Value) -> Result<Value, Value> {
    let all = [("droughtmonitor-unl-edu", "drought/drought_current", 5), ("x", "dear", 500), ("firecrawl", "place/history", 0)];
    let named = |list: &Value, v: &str| list.as_array().is_none_or(|l| l.iter().any(|x| x == v));
    let there = || all.iter().filter(|t| w.records || t.1 != "place/history");
    if let Some(no) = o["capabilities"].as_array().into_iter().flatten().find(|c| !there().any(|t| **c == t.1)) {
        return Err(json!({ "code": "invalid_option", "message": format!("Unknown or unavailable capabilities. Rejected: {no}."), "status": 400 }));
    }
    let items: Vec<Value> = there()
        .filter(|t| named(&o["providers"], t.0) && named(&o["capabilities"], t.1))
        .map(|(p, c, credits)| json!({ "id": format!("{p}/{c}"), "provider": p, "capability": c, "name": c, "description": "D", "creditsCost": credits, "execute": { "provider": p, "capability": c },
            "options": [{ "name": "layers", "type": "string[]", "about": "What to read" }, { "name": "max_credits", "type": "number", "default": if *c == "place/history" { 100 } else { *credits } }] }))
        .collect();
    Ok(json!({ "total": items.len(), "items": items }))
}

async fn scrape(State(w): State<W>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    assert_eq!(headers["authorization"], format!("Bearer {KEY}"));
    let refuse = |status: StatusCode, body: Value| (status, Json(body)).into_response();
    let held = {
        let mut w = w.lock().unwrap();
        w.ids.push(headers["x-request-id"].to_str().unwrap().to_owned());
        w.held.clone()
    };
    if let Some(held) = held {
        held.acquire().await.unwrap().forget();
    }
    let mut w = w.lock().unwrap();
    if w.unresolved > 0 {
        w.unresolved -= 1;
        return refuse(StatusCode::SERVICE_UNAVAILABLE, json!({ "success": false, "code": "request_unresolved", "error": "Try again." }));
    }
    let calls = body["alexandria"].as_array().unwrap();
    assert!(calls.len() <= 10);
    if let Some(p) = w.terms.filter(|p| calls.iter().any(|c| c["provider"] == **p)) {
        let action = json!({ "type": "accept_terms", "url": "https://www.firecrawl.dev/app/terms" });
        return refuse(
            StatusCode::FORBIDDEN,
            json!({ "success": false, "code": "THIRD_PARTY_DATA_TERMS_REQUIRED", "error": format!("{p} has terms."), "requiresAction": action }),
        );
    }
    let results: Vec<Value> = calls
        .iter()
        .map(|c| {
            let what = format!("{}/{}", c["provider"].as_str().unwrap(), c["capability"].as_str().unwrap());
            let of = json!({ "provider": c["provider"], "capability": c["capability"] });
            let with = |more: Value| {
                let mut of = of.clone();
                of.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                of
            };
            if what == "firecrawl/find-tools" {
                return with(match catalogue(&w, &c["options"]) {
                    Ok(data) => json!({ "creditsCost": 0, "data": data }),
                    Err(e) => json!({ "error": e }),
                });
            }
            w.asked.push((what.clone(), c["options"].clone()));
            if w.broken.iter().any(|b| what.contains(b)) {
                return with(json!({ "error": { "code": "upstream_error", "message": "The source is down.", "status": 502 } }));
            }
            if what == "firecrawl/place/history" {
                return with(match history(&w, &c["options"]) {
                    Ok(data) => json!({ "creditsCost": 0, "data": data }),
                    Err(e) => json!({ "error": e }),
                });
            }
            with(json!({ "creditsCost": 5, "data": answer(&what, &c["options"]) }))
        })
        .collect();
    Json(json!({ "success": true, "data": { "alexandria": results } })).into_response()
}

struct T {
    _dir: tempfile::TempDir,
    ctx: Ctx,
    world: W,
    service: Service,
}

fn rect(w: f64, s: f64, e: f64, n: f64) -> Vec<Vec<[f64; 2]>> {
    vec![vec![[w, s], [e, s], [e, n], [w, n], [w, s]]]
}

async fn setup(world: World) -> T {
    let world = Arc::new(Mutex::new(world));
    let app = Router::new().route("/v2/scrape", post(scrape)).with_state(world.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let ctx = Ctx::open(dir.path()).await.unwrap();
    op_engine::register_tools(&ctx);
    T { _dir: dir, ctx, world, service: Service { url, timeout: Duration::from_secs(5), retry: Duration::from_millis(1) } }
}

impl T {
    async fn feature(&self, kind: FeatureKind, ring: Vec<Vec<[f64; 2]>>) -> String {
        let geometry = FeatureGeometry::Polygon(ring);
        let f = NewFeature { kind, name: None, geometry, paddock_id: None, notes: None, props: Value::Null, active_from: None, active_until: None };
        insert_feature(&self.ctx, f).await.unwrap().id
    }

    async fn draw_boundary(&self) -> String {
        self.feature(FeatureKind::FarmBoundary, rect(-96.48, 38.585, -96.47, 38.595)).await
    }

    fn set_key(&self) {
        self.ctx.secrets().set(SECRET, KEY).unwrap();
    }

    /// Past the wait for a boundary still being drawn.
    fn soon(&self) -> DateTime<Utc> {
        time::now() + chrono::Duration::seconds(10)
    }

    /// One look of the task that keeps the library current, just started.
    async fn run(&self) {
        library::keep_current(&self.ctx, &self.service, self.soon(), &mut None).await.unwrap();
    }

    /// What ran since the last look, by capability.
    fn asked(&self) -> Vec<String> {
        let mut v: Vec<String> =
            std::mem::take(&mut self.world.lock().unwrap().asked).into_iter().map(|a| a.0.rsplit('/').next().unwrap().to_owned()).collect();
        v.sort();
        v
    }

    async fn farm(&self) -> Scope {
        Scope::farm(&self.ctx).await.unwrap().unwrap()
    }

    async fn look(&self, day: Option<NaiveDate>) -> Value {
        library::look(&self.ctx, &What::all(self.farm().await, day), true).await.unwrap()
    }

    async fn fetch(&self, scope: &Scope, day: Option<NaiveDate>, due: Due) -> Vec<alexandria::Failure> {
        library::fetch(&self.ctx, &self.service, &Identity::system().actor(), &What::all(scope.clone(), day), due).await.unwrap()
    }

    async fn spent(&self) -> i64 {
        alexandria::spent_today(&self.ctx, time::now()).await.unwrap()
    }

    async fn ask(&self, provider: &str, capability: &str) -> Result<alexandria::Answer, alexandria::Failure> {
        let call = Call::new(provider, capability, json!({ "geometry": { "type": "Point", "coordinates": [-96.5, 38.6] } }));
        alexandria::ask(&self.ctx, &self.service, &Identity::owner(Via::Local).actor(), call, false).await.unwrap()
    }

    async fn tool(&self, name: &str, args: Value, identity: Identity) -> Result<Value, op_core::ApiError> {
        self.ctx.tools().call(&self.ctx, name, args, None, identity, &ToolScope::Full).await
    }
}

/// The farm's first day: everything but the parcel's records, which Alexandria doesn't have yet.
fn first_day() -> Vec<&'static str> {
    let mut v = vec!["alerts_active", "area_lookup", "drought_current", "render_clip", "search_scenes"];
    v.extend(["drought_history"; 5]);
    v.extend(["monthly_climate_history"; 4]);
    v.sort_unstable();
    v
}

#[tokio::test]
async fn drawing_the_boundary_looks_the_farm_up_once() {
    let t = setup(World::default()).await;
    t.draw_boundary().await;
    t.run().await;
    assert!(t.asked().is_empty(), "no key: nobody learns where the farm is");
    assert_eq!(t.look(None).await["needs"], "key");

    t.set_key();
    t.run().await;
    assert_eq!(t.asked(), first_day());
    let v = t.look(None).await;
    let l = &v["layers"];
    for name in ["alerts", "drought", "place", "climate", "photos"] {
        assert_eq!(l[name]["status"], "hit", "{name}: {}", l[name]);
        assert!(l[name]["sources"][0]["name"].is_string() && l[name]["asked_at"].is_string());
    }
    assert_eq!(l["records"]["status"], "not_yet");
    assert_eq!((l["place"]["data"]["county"].as_str(), l["alerts"]["data"]["alerts"][0]["severity"].as_str()), (Some("Butler County"), Some("Severe")));
    assert_eq!(l["drought"]["data"]["now"]["code"], "D2");
    assert_eq!(l["climate"]["data"]["driest"][0]["year"], 2012);
    assert!(v.get("missing").is_none() && v.get("needs").is_none(), "{v}");
    assert_eq!(t.spent().await, 5 * first_day().len() as i64);

    // The picture is behind its id, and is one.
    let photo = &l["photos"]["data"]["photos"][0];
    assert_eq!(photo["corners"].as_array().unwrap().len(), 4);
    let png = library::photo_png(&t.ctx, photo["id"].as_i64().unwrap()).await.unwrap().unwrap();
    assert!(png.starts_with(b"\x89PNG"));

    t.run().await;
    assert!(t.asked().is_empty(), "what is on record isn't bought again");
}

#[tokio::test]
async fn only_a_rounded_box_leaves_the_farm() {
    let t = setup(World::default()).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    let asked = t.world.lock().unwrap().asked.clone();
    assert!(!asked.is_empty());
    for (what, options) in asked {
        let text = options.to_string();
        assert!(!text.contains("38.585") && !text.contains("38.595"), "{what} was told the fence: {text}");
    }
}

#[tokio::test]
async fn asking_again_buys_what_changes_and_never_what_does_not() {
    let t = setup(World::default()).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    t.asked();
    let farm = t.farm().await;
    t.fetch(&farm, None, Due::Failed).await;
    assert!(t.asked().is_empty());
    t.fetch(&farm, None, Due::All).await;
    // This year's drought and the climate up to now; not the years that are over, the county or a pass already here.
    assert_eq!(t.asked(), ["alerts_active", "drought_current", "drought_history", "monthly_climate_history", "search_scenes"]);
    let v = t.look(None).await;
    assert_eq!(v["layers"]["photos"]["data"]["photos"].as_array().unwrap().len(), 1, "one pass, one photo: {v}");
}

#[tokio::test]
async fn a_source_that_is_down_is_named_and_the_rest_still_arrives() {
    let t = setup(World { broken: vec!["area_lookup"], ..Default::default() }).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    let v = t.look(None).await;
    assert_eq!((v["layers"]["place"]["status"].as_str(), v["layers"]["place"]["reason"].as_str()), (Some("error"), Some("The source is down.")));
    assert_eq!(v["layers"]["climate"]["status"], "hit");
    assert_eq!(v["missing"], json!({ "layers": ["place"], "credits": 5 }), "asking would try it again");
    assert_eq!(t.spent().await, 5 * (first_day().len() as i64 - 1), "a failure costs nothing");

    t.world.lock().unwrap().broken.clear();
    t.asked();
    let farm = t.farm().await;
    t.fetch(&farm, None, Due::Waited).await;
    assert!(t.asked().is_empty(), "unasked, not again within the hour");
    t.fetch(&farm, None, Due::Failed).await;
    assert_eq!(t.asked(), ["area_lookup"], "at once when somebody asks");
}

#[tokio::test]
async fn terms_nobody_accepted_hold_up_only_their_own_source() {
    let t = setup(World { terms: Some("droughtmonitor-unl-edu"), ..Default::default() }).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    let v = t.look(None).await;
    let drought = &v["layers"]["drought"];
    assert_eq!((drought["status"].as_str(), drought["action_url"].as_str()), (Some("error"), Some("https://www.firecrawl.dev/app/terms")));
    assert_eq!(v["layers"]["alerts"]["status"], "hit", "it was in the same request");
}

#[tokio::test]
async fn nobody_spends_past_the_daily_limit() {
    let t = setup(World::default()).await;
    t.set_key();
    alexandria::set_limits(&t.ctx, &Limits { daily_credits: 22, automatic: true }).await.unwrap();
    t.draw_boundary().await;
    t.run().await;
    assert_eq!((t.asked().len(), t.spent().await), (4, 20), "what matters soonest, up to the limit");
    let refused = t.fetch(&t.farm().await, None, Due::Failed).await;
    assert_eq!(refused[0].code, "daily_limit");
    // A dear call meets it before it is made: the catalogue has its price.
    alexandria::set_limits(&t.ctx, &Limits { daily_credits: 200, automatic: false }).await.unwrap();
    t.asked();
    let e = t.ask("x", "dear").await.unwrap_err();
    assert!(e.code == "daily_limit" && e.message.contains("500 credits"), "{e:?}");
    t.run().await;
    assert!(t.asked().is_empty(), "not automatic: only when somebody asks");
}

#[tokio::test]
async fn the_same_question_is_paid_for_once() {
    let t = setup(World::default()).await;
    t.set_key();
    let first = t.ask("droughtmonitor-unl-edu", "drought/drought_current").await.unwrap();
    let again = t.ask("droughtmonitor-unl-edu", "drought/drought_current").await.unwrap();
    assert_eq!((first.credits, first.stored, again.credits, again.stored), (5, false, 0, true));
    assert_eq!(first.data, again.data);
    assert_eq!(t.asked().len(), 1);
    let log = alexandria::calls(&t.ctx, 10).await.unwrap();
    assert_eq!(log.len(), 1, "looking through the catalogue isn't listed: {log:?}");
    assert_eq!((log[0]["credits"].as_i64(), log[0]["status"].as_str()), (Some(5), Some("ok")));
    let none = t.ask("droughtmonitor-unl-edu", "nope").await.unwrap_err();
    assert_eq!(none.code, "unknown_capability");
}

#[tokio::test]
async fn a_lost_answer_is_asked_for_by_the_same_name() {
    let t = setup(World { unresolved: 1, ..Default::default() }).await;
    t.set_key();
    let call = Call::new("droughtmonitor-unl-edu", "drought/drought_current", json!({}));
    let want = alexandria::Want { call, fresh_for: None, credits: 5, keep: false };
    let by = Identity::system().actor();
    let got = alexandria::run(&t.ctx, &t.service, &by, std::slice::from_ref(&want), false).await.unwrap().remove(0).unwrap();
    assert_eq!(got.credits, 5);
    let ids = t.world.lock().unwrap().ids.clone();
    assert!(ids.len() == 2 && ids[0] == ids[1], "{ids:?}");

    // When it never comes, what it may have cost counts against the limit.
    t.world.lock().unwrap().unresolved = 9;
    let e = alexandria::run(&t.ctx, &t.service, &by, &[want], true).await.unwrap().remove(0).unwrap_err();
    assert_eq!((e.code.as_str(), t.spent().await), ("request_unresolved", 10));
}

#[tokio::test]
async fn an_answer_is_kept_when_whoever_asked_has_gone() {
    let held = Arc::new(Semaphore::new(0));
    let t = setup(World { held: Some(held.clone()), ..Default::default() }).await;
    t.set_key();
    let call = Call::new("droughtmonitor-unl-edu", "drought/drought_current", json!({}));
    let want = alexandria::Want { call: call.clone(), fresh_for: None, credits: 5, keep: false };
    let by = Identity::system().actor();
    {
        let wants = [want];
        let asker = alexandria::run(&t.ctx, &t.service, &by, &wants, false);
        let sent = async {
            while t.world.lock().unwrap().ids.is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            _ = asker => panic!("nobody has answered"),
            () = sent => {}
        }
    }
    assert!(alexandria::stored(&t.ctx, &call).await.unwrap().running);
    held.add_permits(1);
    for _ in 0..500 {
        if alexandria::stored(&t.ctx, &call).await.unwrap().answer.is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("paid for and lost");
}

#[tokio::test]
async fn a_day_in_the_past_is_its_own_question() {
    let t = setup(World::default()).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    t.asked();
    // fixed-date: long past
    let day: NaiveDate = "2017-07-12".parse().unwrap();
    let before = t.look(Some(day)).await;
    assert_eq!(before["layers"]["climate"]["data"]["month"]["month"], "2017-07", "on record already");
    assert!(before["layers"].get("alerts").is_none(), "nobody keeps old warnings");
    assert_eq!(
        before["missing"],
        json!({ "layers": ["weather", "drought", "photos"], "credits": 16 }),
        "a month of days, a search, a photo and a year of drought: {before}"
    );
    t.fetch(&t.farm().await, Some(day), Due::Failed).await;
    assert_eq!(t.asked(), ["drought_history", "historical_daily", "render_clip", "search_scenes"]);
    let v = t.look(Some(day)).await;
    assert_eq!(v["layers"]["weather"]["data"], json!({ "temp_min_c": 20.0, "temp_max_c": 35.0, "rain_mm": 2.0, "rain_30_days_mm": 60.0 }));
    assert_eq!(v["layers"]["weather"]["sources"][0]["name"], "Open-Meteo, ERA5");
    assert_eq!(v["layers"]["drought"]["data"]["history"]["week"]["class"], "D2");
    assert_eq!(v["layers"]["photos"]["data"]["photos"].as_array().unwrap().len(), 2);
    assert!(v.get("missing").is_none(), "{v}");
    // A day the farm's own weather covers is never bought.
    let own: NaiveDate = "2019-07-12".parse().unwrap(); // fixed-date: long past
    for d in own.iter_days().rev().take(30) {
        sqlx::query("INSERT INTO land_weather VALUES (?, 1, 2, 3, 4, 5)").bind(d.to_string()).execute(t.ctx.db()).await.unwrap();
    }
    let v = t.look(Some(own)).await;
    assert_eq!(v["missing"]["layers"], json!(["drought", "photos"]));
    assert!(v["layers"].get("weather").is_none());
    let now = t.look(None).await;
    let years: Vec<&str> = now["layers"]["drought"]["data"]["history"]["years"].as_array().unwrap().iter().filter_map(|y| y["year"].as_str()).collect();
    assert!(years.contains(&"2017"), "a year looked up stays on the chart: {years:?}");
    // fixed-date: long past
    let old = t.look(Some("1936-07-12".parse().unwrap())).await;
    assert_eq!((old["layers"]["drought"]["status"].as_str(), old["layers"]["photos"]["status"].as_str()), (Some("no_coverage"), Some("no_coverage")));
    assert_eq!(old["layers"]["climate"]["data"]["month"]["month"], "1936-07");
    assert_eq!(old["layers"]["photos"]["data"]["photos"].as_array().unwrap().len(), 2, "still there to look at");
}

/// The kinds of record asked for since the last look, and when they were asked about.
fn kinds_asked(t: &T) -> Vec<String> {
    let asked = std::mem::take(&mut t.world.lock().unwrap().asked);
    let mut v: Vec<String> = asked.iter().filter(|a| a.0.ends_with("place/history")).filter_map(|a| a.1["layers"][0].as_str().map(str::to_owned)).collect();
    v.sort();
    v
}

#[tokio::test]
async fn the_records_of_the_place_come_once_alexandria_has_them() {
    let t = setup(World { records: true, ..Default::default() }).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    assert_eq!(kinds_asked(&t), ["biomass_grass", "crops", "fire", "old_maps"], "what matters to a grazier, not the soils the farm has nor the census");
    let v = t.look(None).await;
    let r = &v["layers"]["records"];
    assert_eq!(r["status"], "hit", "{r}");
    let d = &r["data"];
    let grass = &d["layers"]["biomass_grass"];
    assert_eq!((grass["records"][0]["summary"].as_str(), grass["records"][0]["source"]["license"].as_str()), (Some("biomass_grass in 2012"), Some("CC0 1.0")));
    assert_eq!(d["layers"]["fire"]["status"], "empty");
    assert_eq!((d["more"][0]["name"].as_str(), d["more"][0]["credits"].as_i64(), d["more"].as_array().map(Vec::len)), (Some("people"), Some(5), Some(1)));
    assert_eq!(d["elsewhere"][0]["covers"], "Los Angeles County");
    assert!(v.get("missing").is_none(), "{v}");
    assert_eq!(t.spent().await, 5 * first_day().len() as i64 + 25, "what its sources cost, though the tool itself is free");
    t.run().await;
    assert!(t.asked().is_empty(), "once");

    // A paddock nobody asked about by itself has the farm's; its own point is its own question.
    let shape: Polygon = serde_json::from_value(json!({ "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) })).unwrap();
    let paddock = Scope { kind: "paddock", id: Some("pad_1".into()), name: None, shape };
    let look = async || library::look(&t.ctx, &What::all(paddock.clone(), None), false).await.unwrap();
    let before = look().await;
    assert_eq!((before["layers"]["records"]["of"].as_str(), before.get("missing")), (Some("farm"), None), "nothing it lacks");
    t.fetch(&paddock, None, Due::Failed).await;
    assert_eq!(kinds_asked(&t).len(), 4);
    assert!(look().await["layers"]["records"].get("of").is_none());
}

#[tokio::test]
async fn a_kind_of_record_can_be_asked_for_by_name_and_for_a_day() {
    let t = setup(World { records: true, ..Default::default() }).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    t.asked();
    let farm = t.farm().await;
    let fetch = async |day: Option<NaiveDate>, kinds: &[&str]| {
        let what = What { layers: vec![Layer::Records], kinds: kinds.iter().map(|k| (*k).to_owned()).collect(), ..What::all(farm.clone(), day) };
        library::fetch(&t.ctx, &t.service, &Identity::system().actor(), &what, Due::Failed).await.unwrap()
    };
    assert!(fetch(None, &["people"]).await.is_empty());
    assert_eq!(kinds_asked(&t), ["people"]);
    let d = t.look(None).await["layers"]["records"]["data"].clone();
    assert!(d["layers"]["people"]["status"] == "hit" && d["more"] == json!([]), "{d}");
    let no = fetch(None, &["deeds"]).await;
    assert!(no[0].code == "unknown_kind" && no[0].message.contains("old_maps"), "{no:?}");
    assert!(kinds_asked(&t).is_empty());

    // fixed-date: long past
    let day: NaiveDate = "2017-07-12".parse().unwrap();
    assert!(t.look(Some(day)).await["missing"]["layers"].as_array().unwrap().contains(&json!("records")), "a day is its own question");
    fetch(Some(day), &["crops"]).await;
    assert_eq!(kinds_asked(&t), ["crops"]);
    let crops = t.look(Some(day)).await["layers"]["records"]["data"]["layers"]["crops"].clone();
    assert_eq!(
        (crops["status"].as_str(), crops["records"].as_array().map(Vec::len), crops["nearby"][0]["match"].as_str()),
        (Some("nearby_only"), Some(0), Some("before"))
    );
}

#[tokio::test]
async fn a_record_source_that_is_down_is_not_an_answer() {
    let t = setup(World { records: true, down: vec!["crops"], ..Default::default() }).await;
    t.set_key();
    t.draw_boundary().await;
    let mut last = None;
    library::keep_current(&t.ctx, &t.service, t.soon(), &mut last).await.unwrap();
    let v = t.look(None).await;
    let r = &v["layers"]["records"];
    assert_eq!((r["status"].as_str(), r["data"]["layers"]["crops"]["status"].as_str()), (Some("hit"), Some("error")), "the others still came: {r}");
    let crops = &r["data"]["layers"]["crops"];
    assert_eq!((crops["reason"].as_str(), crops["total"].as_i64()), (Some("The map server is down."), Some(0)));
    assert_eq!(v["missing"], json!({ "layers": ["records"], "credits": 10 }));
    t.world.lock().unwrap().down.clear();
    t.asked();
    t.fetch(&t.farm().await, None, Due::Waited).await;
    assert!(t.asked().is_empty(), "unasked, not again today");
    t.fetch(&t.farm().await, None, Due::Failed).await;
    assert_eq!(kinds_asked(&t), ["crops"], "at once when somebody asks, and only that one");
    assert_eq!(t.look(None).await["layers"]["records"]["data"]["layers"]["crops"]["status"], "hit");
}

/// A farm that has been told there is no such tool starts using it by itself once there is.
#[tokio::test]
async fn a_farm_already_running_notices_when_the_records_arrive() {
    let t = setup(World::default()).await;
    t.set_key();
    t.draw_boundary().await;
    let mut last = None;
    library::keep_current(&t.ctx, &t.service, t.soon(), &mut last).await.unwrap();
    assert_eq!(t.look(None).await["layers"]["records"]["status"], "not_yet");
    t.asked();

    t.world.lock().unwrap().records = true;
    library::keep_current(&t.ctx, &t.service, t.soon() + chrono::Duration::hours(1), &mut last).await.unwrap();
    assert_eq!(t.asked(), ["history"; 5], "what there is and the four that matter; nothing else is asked twice");
    assert_eq!(t.look(None).await["layers"]["records"]["status"], "hit");
}

/// What the daily upkeep does a day or more on: everything on record is that much older.
async fn later(t: &T, days: i64) {
    for (table, when) in [("alexandria_calls", "at"), ("land_kinds", "since")] {
        let rows: Vec<(i64, String)> =
            sqlx::query_as(&format!("SELECT rowid, {when} FROM {table} WHERE {when} IS NOT NULL")).fetch_all(t.ctx.db()).await.unwrap();
        for (id, at) in rows {
            let at = time::to_db(&(time::from_db(&at).unwrap() - chrono::Duration::days(days)));
            sqlx::query(&format!("UPDATE {table} SET {when} = ? WHERE rowid = ?")).bind(at).bind(id).execute(t.ctx.db()).await.unwrap();
        }
    }
    t.asked();
    t.fetch(&t.farm().await, None, Due::Waited).await;
}

async fn with_records() -> T {
    let t = setup(World { records: true, ..Default::default() }).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    t.asked();
    t
}

/// Alexandria gets a licence for something this version has never heard of.
#[tokio::test]
async fn a_new_kind_of_record_is_noticed_looked_up_and_told_to_the_agent() {
    let t = with_records().await;
    let of = async |k: &str| t.look(None).await["layers"]["records"]["data"]["layers"][k].clone();
    assert!(of("crops").await.get("new_since").is_none(), "nothing is new on the first day");
    later(&t, 2).await;
    assert!(kinds_asked(&t).is_empty(), "nothing added, nothing asked");

    t.world.lock().unwrap().added = vec![("grass_quality", 10), ("fence_lines", 400)];
    later(&t, 2).await;
    assert_eq!(kinds_asked(&t), ["grass_quality"], "the one within its cost, by itself");
    let got = of("grass_quality").await;
    assert!(got["status"] == "hit" && got["new_since"].is_string(), "{got}");
    let c = library::for_context(&t.ctx).await.unwrap()["records"].clone();
    assert_eq!(c["looked_up"]["grass_quality"]["newest"][0]["summary"], "grass_quality in 2012");
    let dear = c["more"].as_array().unwrap().iter().find(|k| k["name"] == "fence_lines").unwrap();
    assert!(dear["new_since"].is_string() && dear["about"] == "A", "the agent is told of the other: {dear}");
    assert!(c["more"].as_array().unwrap().iter().any(|k| *k == json!({ "name": "people", "credits": 5 })), "{c}");
    later(&t, 2).await;
    assert!(kinds_asked(&t).is_empty(), "once");
}

#[tokio::test]
async fn a_kind_is_looked_up_again_when_a_source_is_added_to_it() {
    let t = with_records().await;
    t.world.lock().unwrap().crops_from = vec!["The County"];
    later(&t, 2).await;
    assert_eq!(kinds_asked(&t), ["crops"], "and none of the others");
    assert!(t.look(None).await["layers"]["records"]["data"]["layers"]["crops"]["new_since"].is_string());
    later(&t, 2).await;
    assert!(kinds_asked(&t).is_empty());
    // A source that goes and comes back has nothing new to say.
    t.world.lock().unwrap().crops_from.clear();
    later(&t, 2).await;
    t.world.lock().unwrap().crops_from = vec!["The County"];
    later(&t, 2).await;
    assert!(kinds_asked(&t).is_empty());
}

#[tokio::test]
async fn what_had_nothing_is_asked_again_before_what_had_something() {
    let t = with_records().await;
    later(&t, 31).await;
    assert_eq!(kinds_asked(&t), ["fire"]);
    later(&t, 160).await;
    assert_eq!(kinds_asked(&t), ["biomass_grass", "crops", "fire", "old_maps"]);
}

/// What somebody named is kept up too, after what matters most.
#[tokio::test]
async fn the_daily_limit_stops_what_matters_least() {
    let t = with_records().await;
    let of = |kinds: Vec<String>, farm| What { layers: vec![Layer::Records], kinds, ..What::all(farm, None) };
    let by = Identity::system().actor();
    library::fetch(&t.ctx, &t.service, &by, &of(vec!["people".into()], t.farm().await), Due::Failed).await.unwrap();
    t.world.lock().unwrap().first = vec!["people", "old_maps"];
    let long_ago = time::to_db(&(time::now() - chrono::Duration::days(190)));
    sqlx::query("UPDATE alexandria_calls SET at = ?").bind(long_ago).execute(t.ctx.db()).await.unwrap();
    alexandria::set_limits(&t.ctx, &Limits { daily_credits: 30, ..Default::default() }).await.unwrap();
    t.asked();
    let refused = library::fetch(&t.ctx, &t.service, &by, &of(vec![], t.farm().await), Due::Waited).await.unwrap();
    assert_eq!(refused[0].code, "daily_limit");
    assert_eq!(kinds_asked(&t), ["biomass_grass", "crops", "fire"], "not those it lists first");
    alexandria::set_limits(&t.ctx, &Limits::default()).await.unwrap();
    library::fetch(&t.ctx, &t.service, &by, &of(vec![], t.farm().await), Due::Waited).await.unwrap();
    assert_eq!(kinds_asked(&t), ["old_maps", "people"], "the rest once there is room");
}

/// Alexandria having a bad day takes nothing away that the farm already has.
#[tokio::test]
async fn records_on_file_outlive_a_bad_list_and_a_missing_tool() {
    let t = with_records().await;
    let has = async || t.look(None).await["layers"]["records"]["data"]["layers"]["crops"]["status"] == "hit";
    t.world.lock().unwrap().blank = true;
    later(&t, 2).await;
    assert!(has().await, "a list with nothing in it isn't one");
    {
        let mut w = t.world.lock().unwrap();
        (w.blank, w.records) = (false, false);
    }
    later(&t, 2).await;
    assert!(has().await, "the catalogue lost the tool for a while");
    t.world.lock().unwrap().records = true;
    later(&t, 2).await;
    assert!(has().await && kinds_asked(&t).is_empty());
}

/// An agent that leaves the tool's own cap at its default may spend all of it: the limit counts that.
#[tokio::test]
async fn a_tool_that_asks_others_is_held_to_the_daily_limit() {
    let t = setup(World { records: true, ..Default::default() }).await;
    t.set_key();
    alexandria::set_limits(&t.ctx, &Limits { daily_credits: 90, automatic: false }).await.unwrap();
    let ask = async |more: Value| {
        let mut options = json!({ "lat": 38.59, "lon": -96.475, "radius_m": 500, "date": "2012-07-15", "layers": ["crops", "old_maps"] }); // fixed-date: long past
        options.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let call = Call::new("firecrawl", "place/history", options);
        alexandria::ask(&t.ctx, &t.service, &Identity::owner(Via::Local).actor(), call, false).await.unwrap()
    };
    let e = ask(json!({})).await.unwrap_err();
    assert!(e.code == "daily_limit" && e.message.contains("100 credits"), "{e:?}");
    assert_eq!(ask(json!({ "max_credits": 20 })).await.unwrap().credits, 15);
    assert_eq!(t.spent().await, 15);
}

#[tokio::test]
async fn agents_read_for_free_and_spend_only_as_a_manager() {
    let t = setup(World::default()).await;
    t.set_key();
    t.draw_boundary().await;
    t.run().await;
    let as_role = |role| Identity { role, ..Identity::owner(Via::UserToken) };
    let v = t.tool("look_up_land", json!({ "layers": ["drought", "climate"] }), as_role(Role::Viewer)).await.unwrap();
    assert_eq!(v["layers"]["drought"]["data"]["now"]["code"], "D2");
    assert!(v["layers"].get("place").is_none() && v["notes"].is_array(), "{v}");
    assert!(v["layers"]["climate"]["data"].get("years").is_none(), "the long lists are the chart's");
    assert_eq!(v["credits"]["left"], 200 - 5 * first_day().len() as i64);
    for (name, args) in [("fetch_land", json!({})), ("query_data_source", json!({ "provider": "x", "capability": "dear" }))] {
        let e = t.tool(name, args, as_role(Role::Hand)).await.unwrap_err();
        assert_eq!(e.status, StatusCode::FORBIDDEN, "{name}");
    }
    for args in [json!({ "date": "2999-01-01" }), json!({ "date": "soon" }), json!({ "layers": ["gold"] }), json!({ "paddock_id": "pad_no" })] {
        assert!(t.tool("look_up_land", args.clone(), as_role(Role::Owner)).await.is_err(), "{args}");
    }
}

#[tokio::test]
async fn the_daily_decision_and_the_map_see_the_drought() {
    let t = setup(World::default()).await;
    let now = time::now();
    let geometry = json!({ "type": "Polygon", "coordinates": rect(-96.479, 38.587, -96.476, 38.593) });
    let p = json!({ "id": "pad_1", "name": "West", "geometry": geometry, "area_ha": 17.0, "status": "resting", "created_at": now });
    t.ctx.store().insert_paddock(&serde_json::from_value(p).unwrap()).await.unwrap();
    t.set_key();
    t.draw_boundary().await;
    let drought = async || op_engine::layers::paddock_layers(&t.ctx, now).await.unwrap().paddocks.remove(0).drought;
    assert_eq!(drought().await, None);
    assert!(library::for_context(&t.ctx).await.unwrap().is_null());
    t.run().await;
    assert_eq!(drought().await.unwrap().category.as_deref(), Some("D2"));
    let c = library::for_context(&t.ctx).await.unwrap();
    assert_eq!((c["drought"]["now"]["code"].as_str(), c["alerts"]["alerts"][0]["event"].as_str()), (Some("D2"), Some("Winter Storm Warning")));
    assert!(c["drought"]["history"].get("weeks").is_none());
}
