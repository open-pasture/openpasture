//! What the land library asks Alexandria for, layer by layer. Questions are
//! worded so the same ground on the same day is the same question: the farm is
//! a box rounded outward to a hundredth of a degree (about a kilometre), so a
//! nudged fence doesn't buy everything again, and history is asked in whole
//! years and whole months.

use chrono::{Datelike, Duration, Months, NaiveDate};
use op_core::Polygon;
use op_geo::projection::distance_m;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::alexandria::{Call, USUAL_CREDITS, Want};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// County, watershed, climate division, forecast office.
    Place,
    /// Weather watches, warnings and advisories in effect.
    Alerts,
    /// A past day's weather, before the farm's own begins.
    Weather,
    /// The U.S. Drought Monitor: now, and week by week since 2000.
    Drought,
    /// Rain and temperature by month since 1895.
    Climate,
    /// Satellite photos.
    Photos,
    /// What else is on record: grass grown by year, deeds, zoning, crops, fires,
    /// old maps and more, from `firecrawl/place/history`.
    Records,
}

impl Layer {
    /// What matters soonest first: the daily limit may stop the rest.
    pub const ALL: [Layer; 7] = [Layer::Alerts, Layer::Weather, Layer::Drought, Layer::Place, Layer::Climate, Layer::Photos, Layer::Records];

    pub fn name(self) -> &'static str {
        match self {
            Layer::Place => "place",
            Layer::Alerts => "alerts",
            Layer::Weather => "weather",
            Layer::Drought => "drought",
            Layer::Climate => "climate",
            Layer::Photos => "photos",
            Layer::Records => "records",
        }
    }

    pub fn parse(s: &str) -> Option<Layer> {
        Layer::ALL.into_iter().find(|l| l.name() == s)
    }
}

/// The farm's ground as Alexandria is told it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ground {
    /// `[west, south, east, north]`, rounded outward to 0.01 degrees.
    pub bbox: [f64; 4],
}

const STEP: f64 = 100.0;

impl Ground {
    pub fn of(farm: &Polygon) -> Option<Ground> {
        let [w, s, e, n] = farm.bbox()?;
        let (lo, hi) = (|v: f64| (v * STEP).floor() / STEP, |v: f64| (v * STEP).ceil() / STEP);
        Some(Ground { bbox: [lo(w), lo(s), hi(e), hi(n)] })
    }

    pub fn shape(&self) -> Value {
        let [w, s, e, n] = self.bbox;
        json!({ "type": "Polygon", "coordinates": [[[w, s], [e, s], [e, n], [w, n], [w, s]]] })
    }

    fn longest_m(&self) -> f64 {
        let [w, s, e, n] = self.bbox;
        distance_m([w, s], [e, s]).max(distance_m([w, s], [w, n]))
    }

    fn middle(&self) -> Value {
        let [w, s, e, n] = self.bbox;
        let round = |v: f64| (v * STEP).round() / STEP;
        json!({ "type": "Point", "coordinates": [round((w + e) / 2.0), round((s + n) / 2.0)] })
    }
}

fn want(provider: &str, capability: &str, options: Value, fresh_for: Option<Duration>) -> Want {
    Want { call: Call::new(provider, capability, options), fresh_for, credits: USUAL_CREDITS, keep: true }
}

pub fn place(g: &Ground) -> Want {
    want("rcc-acis-org", "weather-history/area_lookup", json!({ "geometry": g.shape() }), None)
}

pub fn alerts(g: &Ground) -> Want {
    want("api-weather-gov", "weather/alerts_active", json!({ "geometry": g.shape() }), Some(Duration::hours(12)))
}

/// The first year with weather for every day.
pub const WEATHER_FROM: i32 = 1940;

/// Every day of the month a day is in and the one before it, so the thirty days
/// up to it are there and the rest of the month is the same question.
pub fn weather(g: &Ground, day: NaiveDate, today: NaiveDate, tz: &str) -> Want {
    let first = day.with_day(1).unwrap_or(day);
    let whole = first + Months::new(1) - Duration::days(1);
    let end = whole.min(today - Duration::days(1));
    let at = g.middle();
    let options = json!({ "latitude": at["coordinates"][1], "longitude": at["coordinates"][0], "start_date": (first - Months::new(1)).to_string(), "end_date": end.to_string(), "timezone": tz });
    Want { credits: 1, ..want("open-meteo-com", "weather/historical_daily", options, (end < whole).then(|| Duration::days(1))) }
}

const DROUGHT: &str = "droughtmonitor-unl-edu";
/// The map comes out every Thursday.
pub fn drought_now(g: &Ground) -> Want {
    want(DROUGHT, "drought/drought_current", json!({ "geometry": g.shape() }), Some(Duration::days(4)))
}

/// The first year the Drought Monitor has.
pub const DROUGHT_FROM: i32 = 2000;

/// A year of weekly maps (at most 53, one page).
pub fn drought_year(g: &Ground, year: i32, today: NaiveDate) -> Want {
    let mut options = json!({ "geometry": g.shape(), "start": if year == DROUGHT_FROM { "2000-01-04".to_owned() } else { format!("{year}-01-01") } });
    if year < today.year() {
        options["end"] = json!(format!("{year}-12-31"));
        return want(DROUGHT, "drought/drought_history", options, None);
    }
    want(DROUGHT, "drought/drought_history", options, Some(Duration::days(7)))
}

/// The first year the monthly climate has.
pub const CLIMATE_FROM: i32 = 1895;
/// Years one request covers (480 months).
const CLIMATE_YEARS: i32 = 40;

/// Every month since 1895: whole forties that never change, then up to last month.
pub fn climate(g: &Ground, today: NaiveDate) -> Vec<Want> {
    (0..)
        .map(|i| CLIMATE_FROM + i * CLIMATE_YEARS)
        .take_while(|y| *y <= today.year())
        .map(|from| {
            let to = from + CLIMATE_YEARS - 1;
            let mut options = json!({ "geometry": g.middle(), "start": format!("{from}-01") });
            let whole = to < today.year();
            if whole {
                options["end"] = json!(format!("{to}-12"));
            }
            want("rcc-acis-org", "weather-history/monthly_climate_history", options, (!whole).then(|| Duration::days(20)))
        })
        .collect()
}

const SATELLITE: &str = "earth-search-aws-element84-com";
/// Longest side of a photo, pixels: enough for the satellite's own 10 m on a
/// farm up to 5 km, and up to 10 km. More would only be the same pixels, larger.
const PHOTO_PX: [i64; 2] = [512, 1024];
const PHOTO_SMALL_M: f64 = 5000.0;
/// The first month with satellite photos.
pub const PHOTOS_FROM: (i32, u32) = (2016, 11);

/// Satellite passes around a day (the month before it to the month after), or the last two months'.
pub fn photo_search(g: &Ground, day: Option<NaiveDate>, today: NaiveDate) -> Want {
    let first = |d: NaiveDate| d.with_day(1).unwrap_or(d);
    let start = first(day.unwrap_or(today)) - Months::new(if day.is_some() { 1 } else { 2 });
    let end = day.map(|d| first(d) + Months::new(2) - Duration::days(1)).filter(|e| *e < today);
    let mut options = json!({ "geometry": g.shape(), "start": start.to_string(), "max_cloud_cover_pct": 60, "limit": 50, "collection": "auto" });
    if let Some(end) = end {
        options["end"] = json!(end.to_string());
    }
    want(SATELLITE, "satellite-imagery/search_scenes", options, end.is_none().then(|| Duration::days(6)))
}

pub fn photo(g: &Ground, scene_id: &str) -> Want {
    let px = PHOTO_PX[usize::from(g.longest_m() > PHOTO_SMALL_M)];
    want(PHOTO_CALL.0, PHOTO_CALL.1, json!({ "geometry": g.shape(), "scene_id": scene_id, "layer": "true_colour", "max_px": px }), None)
}

pub const PHOTO_CALL: (&str, &str) = (SATELLITE, "satellite-imagery/render_clip");

pub const RECORDS: (&str, &str) = ("firecrawl", "place/history");
/// The kinds of record a grazier asks of ground first, in this order. What else
/// there is, is there to ask for by name.
const KINDS: [&str; 16] = [
    "biomass_grass",
    "deeds",
    "parcels",
    "zoning",
    "land_grants",
    "tax",
    "crops",
    "fire",
    "farming",
    "old_maps",
    "water",
    "protected_land",
    "permits",
    "habitat",
    "forest_work",
    "mines_energy",
];
/// Kinds known when this was written that matter less to a grazier: there to
/// ask for by name. One in neither list is new, and is tried: see [`is_new`].
const OTHERS: [&str; 17] = [
    "liens",
    "photos",
    "land_cover",
    "species",
    "biomass_forest",
    "forest_change",
    "contamination",
    "hazards",
    "geology",
    "built_land",
    "past_places",
    "heritage",
    "people",
    "ancient_life",
    "research",
    "books",
    "articles",
];
/// The farm has its own of these, for free.
const HAVE: [&str; 2] = ["weather", "soils"];
/// What the kinds asked for without a name may cost together.
pub const RECORD_CREDITS: i64 = 75;
/// And what kinds this version has never heard of may cost, besides.
const NEW_CREDITS: i64 = 25;
/// How long a whole answer is good for, and one that found nothing or couldn't
/// read all its sources.
const WHOLE: Duration = Duration::days(182);
const PART: Duration = Duration::days(30);
/// A kind may have to find the county first, which its price leaves out.
const COUNTY_CREDITS: i64 = 5;
/// The most one call takes as its limit.
const MOST_CREDITS: i64 = 200;
/// The first day it takes.
const RECORDS_FROM: &str = "1600-01-01";

/// One kind of record Alexandria can look up at a place, as its free list says.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Kind {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// About what it costs; not for one it can't look up here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credits: Option<i64>,
    /// Where it has this kind instead, when not here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covers: Option<String>,
    /// Who it comes from here: up to dozens, so a record names its own instead.
    #[serde(skip)]
    pub sources: Vec<String>,
}

impl Kind {
    pub fn is_here(&self) -> bool {
        self.credits.is_some()
    }

    /// What is held back for it, and the limit it is asked with.
    pub fn most(&self) -> i64 {
        (self.credits.unwrap_or(0) + COUNTY_CREDITS).min(MOST_CREDITS)
    }

    /// Whether its record reaches a day. An end it doesn't say as a date is open.
    fn reaches(&self, day: NaiveDate) -> bool {
        let end = |d: &Option<String>| d.as_deref().and_then(|d| d.parse::<NaiveDate>().ok());
        self.from.as_deref() != Some("today") && end(&self.from).is_none_or(|f| f <= day) && end(&self.to).is_none_or(|t| t >= day)
    }
}

/// The kinds in a free list, without those the farm has of its own.
pub fn kinds(listing: &Value) -> Vec<Kind> {
    let kind = |l: &Value| {
        let text = |k: &str| l[k].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let here = l["available"] != false;
        Some(Kind {
            name: text("name")?,
            group: text("group"),
            about: text("about"),
            from: text("from"),
            to: text("to"),
            credits: here.then(|| l["credits"].as_i64().unwrap_or(USUAL_CREDITS).max(0)),
            covers: text("covers").filter(|_| !here),
            sources: l["sources"].as_array().into_iter().flatten().chain([&l["source"]]).filter_map(Value::as_str).map(str::to_owned).collect(),
        })
    };
    listing["available_layers"].as_array().into_iter().flatten().filter_map(kind).filter(|k| !HAVE.contains(&k.name.as_str())).collect()
}

/// A kind Alexandria has added since this was written: nobody has said yet what
/// it is worth to a grazier, so it is looked at once and the agent can judge.
fn is_new(k: &Kind) -> bool {
    !KINDS.contains(&k.name.as_str()) && !OTHERS.contains(&k.name.as_str())
}

/// Those asked for when nobody names any: what matters most on this ground and
/// day, up to [`RECORD_CREDITS`], and now also what is new, up to [`NEW_CREDITS`].
pub fn usual(all: &[Kind], day: Option<NaiveDate>) -> Vec<&Kind> {
    fn within<'a>(kinds: impl Iterator<Item = &'a Kind>, mut left: i64) -> Vec<&'a Kind> {
        let mut fits = |k: &&Kind| {
            let fits = k.most() <= left;
            left -= if fits { k.most() } else { 0 };
            fits
        };
        kinds.filter(|k| fits(k)).collect()
    }
    let here = |k: &&Kind| k.is_here() && day.is_none_or(|d| k.reaches(d));
    let mut out = within(KINDS.iter().filter_map(|n| all.iter().find(|k| k.name == *n)).filter(here), RECORD_CREDITS);
    if day.is_none() {
        out.extend(within(all.iter().filter(|k| is_new(k)).filter(here), NEW_CREDITS));
    }
    out
}

/// Where a piece of ground is asked about: a point inside it, as round as it can
/// be and still be inside, so a nudged fence is the same question and the parcel
/// is the right one; and how far round it to look.
fn spot(shape: &Polygon) -> Option<Value> {
    let at = shape.interior_point()?;
    let round = |steps: f64| at.map(|v| (v * steps).round() / steps);
    let p = [200.0, 1000.0, 10_000.0].map(round).into_iter().find(|p| shape.contains(*p)).unwrap_or_else(|| round(1e5));
    let far = shape.coordinates.iter().flatten().map(|c| distance_m(p, *c)).fold(0.0, f64::max);
    let radius = [250, 500, 1000, 2000].into_iter().find(|r| far <= f64::from(*r)).unwrap_or(5000);
    Some(json!({ "lon": p[0], "lat": p[1], "radius_m": radius }))
}

/// What can be looked up on this ground. Free.
pub fn record_kinds(shape: &Polygon) -> Option<Want> {
    Some(Want { credits: 0, ..want(RECORDS.0, RECORDS.1, spot(shape)?, Some(Duration::days(1))) })
}

/// One kind of record of this ground, on a day or for all time: up to the start
/// of this half year, so the question stays the same until the next. Each kind is
/// a call of its own: a slow source holds up no other, and one is never paid for
/// again for another's sake.
pub fn records(shape: &Polygon, day: Option<NaiveDate>, today: NaiveDate, k: &Kind) -> Option<Want> {
    let mut options = spot(shape)?;
    options["layers"] = json!([k.name]);
    options["max_credits"] = json!(k.most());
    match day {
        Some(d) => options["date"] = json!(d.to_string()),
        None => {
            options["from"] = json!(RECORDS_FROM);
            options["to"] = json!(format!("{}-{}-01", today.year(), if today.month() < 7 { "01" } else { "07" }));
        }
    }
    Some(Want { credits: k.most(), ..want(RECORDS.0, RECORDS.1, options, Some(WHOLE)) })
}

/// The same question as it was asked before: for all time it is a new one each half year.
pub fn records_before(shape: &Polygon, day: Option<NaiveDate>, today: NaiveDate, k: &Kind) -> Vec<Want> {
    if day.is_some() {
        return vec![];
    }
    [6, 12].into_iter().filter_map(|months| records(shape, None, today - Months::new(months), k)).collect()
}

/// How long one kind's answer is good for. What had nothing, or a source that
/// couldn't be read, is the likeliest to have more next time.
pub fn good_for(layer: &Value) -> Duration {
    let any = ["records", "nearby"].iter().any(|k| layer[*k].as_array().is_some_and(|r| !r.is_empty()));
    let unread = layer["checked"].as_array().into_iter().flatten().any(|c| matches!(c["status"].as_str(), Some("error" | "skipped")));
    if any && !unread { WHOLE } else { PART }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn farm(w: f64) -> Polygon {
        Polygon::from_ring(vec![[w, 38.585], [-96.47, 38.585], [-96.47, 38.595], [w, 38.595], [w, 38.585]])
    }

    #[test]
    fn a_nudged_fence_is_the_same_ground() {
        let a = Ground::of(&farm(-96.4781)).unwrap();
        assert_eq!(a.bbox, [-96.48, 38.58, -96.47, 38.6]);
        assert_eq!(a, Ground::of(&farm(-96.4799)).unwrap());
        assert_ne!(a, Ground::of(&farm(-96.4801)).unwrap());
    }

    #[test]
    fn history_is_asked_in_pieces_that_never_change() {
        let g = Ground::of(&farm(-96.4781)).unwrap();
        // fixed-date: pure calendar math, never meets the clock
        let (a, b) = (d("2026-03-01"), d("2026-11-30"));
        let c = climate(&g, a);
        assert_eq!(c, climate(&g, b));
        let spans: Vec<(&str, Option<&str>)> = c.iter().map(|w| (w.call.options["start"].as_str().unwrap(), w.call.options["end"].as_str())).collect();
        assert_eq!(spans, [("1895-01", Some("1934-12")), ("1935-01", Some("1974-12")), ("1975-01", Some("2014-12")), ("2015-01", None)]);
        assert!(c[..3].iter().all(|w| w.fresh_for.is_none()) && c[3].fresh_for.is_some());
        assert_eq!(drought_year(&g, 2012, a), drought_year(&g, 2012, b));
        assert_eq!(drought_year(&g, 2012, a).call.options["end"], "2012-12-31");
        assert!(drought_year(&g, 2026, a).call.options.get("end").is_none(), "this year isn't over");
    }

    #[test]
    fn a_photo_is_looked_for_around_its_month() {
        let g = Ground::of(&farm(-96.4781)).unwrap();
        // fixed-date: pure calendar math, never meets the clock
        let today = d("2026-11-10");
        let span = |day: Option<&str>| {
            let o = photo_search(&g, day.map(d), today).call.options;
            (o["start"].as_str().unwrap().to_owned(), o["end"].as_str().map(str::to_owned))
        };
        assert_eq!(span(Some("2019-01-31")), ("2018-12-01".into(), Some("2019-02-28".into())));
        assert_eq!(span(Some("2019-01-02")), span(Some("2019-01-31")));
        assert_eq!(span(Some("2026-10-20")), ("2026-09-01".into(), None), "the window isn't over");
        assert_eq!(span(None), ("2026-09-01".into(), None));
    }

    fn kind(name: &str, credits: i64, from: &str) -> Value {
        json!({ "name": name, "group": "land", "available": true, "from": from, "to": "today", "credits": credits })
    }

    #[test]
    fn the_kinds_that_matter_come_first_and_within_their_cost() {
        let list = json!({ "available_layers": [
            kind("people", 5, "1790-01-01"), kind("weather", 5, "1981-01-01"), kind("water", 20, "1900-01-01"), kind("crops", 5, "2008-01-01"), kind("fire", 5, "1984-01-01"),
            kind("farming", 60, "1950-01-01"), kind("biomass_grass", 5, "1986-01-01"), { "name": "deeds", "available": false, "covers": "Los Angeles County" } ] });
        let all = kinds(&list);
        assert!(all.iter().all(|k| k.name != "weather"), "the farm has its own");
        assert_eq!(all.iter().find(|k| k.name == "deeds").unwrap().covers.as_deref(), Some("Los Angeles County"));
        let names = |day: Option<&str>| usual(&all, day.map(d)).iter().map(|k| k.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(None), ["biomass_grass", "crops", "fire", "water"], "one that doesn't fit leaves room for the next");
        // fixed-date: made-up history, never meets the clock
        assert_eq!(names(Some("1990-06-01")), ["biomass_grass", "fire", "water"], "crops start in 2008");
    }

    #[test]
    fn a_kind_nobody_has_heard_of_is_tried_within_its_own_cost() {
        let all = kinds(
            &json!({ "available_layers": [kind("virtual_fences", 15, "2020-01-01"), kind("grass_quality", 10, "2020-01-01"), kind("tick_risk", 5, "2020-01-01"),
            kind("people", 5, "1790-01-01"), kind("crops", 5, "2008-01-01")] }),
        );
        let names = |day: Option<&str>| usual(&all, day.map(d)).iter().map(|k| k.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(None), ["crops", "virtual_fences"], "20 of 25 for the first, and the next would pass it");
        // fixed-date: made-up history, never meets the clock
        assert_eq!(names(Some("2022-06-01")), ["crops"], "a day is asked only what matters");
    }

    #[test]
    fn who_a_kind_comes_from_is_read_in_either_form() {
        let all = kinds(&json!({ "available_layers": [{ "name": "a", "sources": ["X", "Y"] }, { "name": "b", "source": "Z" }, { "name": "c" }] }));
        assert_eq!(all.iter().map(|k| k.sources.join("+")).collect::<Vec<_>>(), ["X+Y", "Z", ""]);
    }

    #[test]
    fn an_answer_with_a_gap_is_asked_again_sooner() {
        let r = json!([{ "summary": "x" }]);
        assert_eq!(good_for(&json!({ "status": "hit", "records": r, "checked": [{ "status": "hit" }] })), WHOLE);
        assert_eq!(good_for(&json!({ "status": "hit", "records": r, "checked": [{ "status": "hit" }, { "status": "error" }] })), PART);
        assert_eq!(good_for(&json!({ "status": "empty", "records": [] })), PART);
        assert_eq!(good_for(&json!({ "status": "a word of theirs" })), PART);
    }

    #[test]
    fn records_are_asked_at_a_point_that_stays() {
        let of = |w: f64, day: Option<&str>, today: &str| {
            records(&farm(w), day.map(d), d(today), &kinds(&json!({ "available_layers": [kind("deeds", 10, "1900-01-01")] }))[0]).unwrap()
        };
        // fixed-date: pure calendar math, never meets the clock
        let (a, b) = ("2026-07-02", "2026-12-31");
        let w = of(-96.4781, None, a);
        assert_eq!(w.call, of(-96.4799, None, b).call, "a nudged fence, and the rest of the half year");
        assert_eq!(
            w.call.options,
            json!({ "lon": -96.475, "lat": 38.59, "radius_m": 1000, "layers": ["deeds"], "from": "1600-01-01", "to": "2026-07-01", "max_credits": 15 })
        );
        assert_eq!(w.credits, 15);
        let on = of(-96.4781, Some("2012-07-15"), a).call.options;
        assert!(on["date"] == "2012-07-15" && on.get("from").is_none() && on.get("to").is_none(), "one way to say when: {on}");
        // Too small for a round point: still inside.
        let small = Polygon::from_ring(vec![[-96.4779, 38.5861], [-96.4771, 38.5861], [-96.4771, 38.5869], [-96.4779, 38.5869], [-96.4779, 38.5861]]);
        let o = record_kinds(&small).unwrap().call.options;
        assert!(small.contains([o["lon"].as_f64().unwrap(), o["lat"].as_f64().unwrap()]), "{o}");
        assert!(o.get("layers").is_none() && o["radius_m"] == 250);
    }
}
