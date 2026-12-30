//! What the land library asks Alexandria for, layer by layer. Questions are
//! worded so the same ground on the same day is the same question: the farm is
//! a box rounded outward to a hundredth of a degree (about a kilometre), so a
//! nudged fence doesn't buy everything again, and history is asked in whole
//! years and whole months.

use chrono::{Datelike, Duration, Months, NaiveDate};
use op_core::Polygon;
use op_geo::LonLat;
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
    /// The parcel, its deeds, zoning and old aerial photos: `firecrawl/place/history`.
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
/// The layers it is designed to start with, when its contract doesn't list them.
pub const RECORD_LAYERS: [&str; 4] = ["assessor", "deeds", "zoning", "imagery"];
/// Its own default cap on what one call may spend.
const RECORD_CREDITS: i64 = 75;

/// The records of the parcel at a point, on a day or for all time.
pub fn records(at: LonLat, day: Option<NaiveDate>, layers: &[String]) -> Want {
    let round = |v: f64| (v * 1e5).round() / 1e5;
    let mut options = json!({ "lon": round(at[0]), "lat": round(at[1]), "layers": layers, "limit": 25, "max_credits": RECORD_CREDITS });
    if let Some(d) = day {
        options["date"] = json!(d.to_string());
    }
    Want { credits: RECORD_CREDITS, ..want(RECORDS.0, RECORDS.1, options, day.is_none().then(|| Duration::days(180))) }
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
}
