//! What the answers say, in the farm's terms. Nothing here asks anyone.

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use serde_json::{Map, Value, json};

use crate::calc::round;
use crate::land_data::DayWeather;

/// The years a normal is taken over, as the weather services do.
const NORMAL: std::ops::RangeInclusive<i32> = 1991..=2020;
/// A normal of fewer years than this isn't one.
const NORMAL_YEARS: usize = 25;

/// Who the facts come from: `[{ name, url }]`, one line a name.
pub fn sources(data: &Value) -> Value {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for s in data["sources"].as_array().into_iter().flatten() {
        let Some(name) = s["name"].as_str().or(s["publisher"].as_str()) else { continue };
        if !seen.contains(&name) {
            seen.push(name);
            out.push(json!({ "name": name, "url": s["url"].as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://")) }));
        }
    }
    json!(out)
}

pub fn place(v: &Value) -> Value {
    let first = |k: &str| v[k].get(0).cloned().unwrap_or(Value::Null);
    // The farm may lie in two: the source doesn't say which has more of it.
    let all = |k: &str, of: &str| {
        let names: Vec<&str> = v[k].as_array().into_iter().flatten().filter_map(|x| x[of].as_str()).collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let county = first("counties");
    json!({
        "county": county["name"], "fips": county["id"], "state": county["state"],
        "counties": v["counties"].as_array().map_or(0, Vec::len),
        "watershed": all("basins", "name"), "huc8": all("basins", "id"),
        "climate_division": all("climate_divisions", "name"),
        "forecast_office": all("forecast_offices", "name"),
    })
}

/// Alerts not over yet, worst first.
pub fn alerts(v: &Value, now: chrono::DateTime<chrono::Utc>) -> Vec<Value> {
    const WORST: [&str; 4] = ["Extreme", "Severe", "Moderate", "Minor"];
    let over = |a: &Value| {
        let end = a["ends"].as_str().or(a["expires"].as_str()).and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        end.is_some_and(|t| t <= now)
    };
    let mut out: Vec<Value> = v["alerts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| !over(a))
        .map(|a| {
            let keep = ["event", "severity", "headline", "description", "instruction", "onset", "ends", "expires", "sender_name", "area_desc", "url"];
            Value::Object(keep.iter().filter(|k| !a[**k].is_null()).map(|k| ((*k).to_owned(), a[*k].clone())).collect())
        })
        .collect();
    out.sort_by_key(|a| WORST.iter().position(|w| a["severity"] == **w).unwrap_or(WORST.len()));
    out
}

/// A day's weather out of Open-Meteo's daily history, as the farm's own import tells it.
pub fn weather(v: &Value, day: NaiveDate) -> Option<DayWeather> {
    let from = day - chrono::Duration::days(29);
    let mut days: Vec<(String, f64, f64, f64)> = v["daily"]
        .as_array()?
        .iter()
        .filter_map(|d| {
            let date: NaiveDate = d["date"].as_str()?.parse().ok()?;
            let of = |k: &str| d[k].as_f64();
            (from..=day).contains(&date).then_some(())?;
            Some((date.to_string(), of("temperature_min_c")?, of("temperature_max_c")?, of("precipitation_sum_mm")?))
        })
        .collect();
    days.sort_by(|a, b| b.0.cmp(&a.0));
    DayWeather::of(day, &days)
}

// ---- drought ---------------------------------------------------------------

pub const DROUGHT_WORDS: [&str; 5] = ["Abnormally dry", "Moderate drought", "Severe drought", "Extreme drought", "Exceptional drought"];

/// The Drought Monitor's map now: how much of the farm is in each class.
pub fn drought_now(v: &Value) -> Value {
    let classes: Vec<Value> = v["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["percent"].as_f64().unwrap_or(0.0) > 0.0)
        .map(|c| json!({ "code": c["code"], "label": c["label"], "percent": c["percent"] }))
        .collect();
    json!({ "code": v["dominant"], "worst": v["worst"], "in_drought": v["in_drought"], "map_date": v["map_date"], "classes": classes })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Week {
    pub from: String,
    pub to: String,
    /// Percent of the county in D0 to D4, each class by itself.
    pub d: [f64; 5],
}

impl Week {
    /// Percent of the county in this class or worse.
    fn at_least(&self, class: usize) -> f64 {
        self.d[class..].iter().sum()
    }

    /// The class most of the county is in or past; `None` when most of it is in none.
    pub fn class(&self) -> Option<usize> {
        (0..5).rev().find(|c| self.at_least(*c) >= 50.0)
    }

    fn json(&self) -> Value {
        json!({ "from": self.from, "to": self.to, "class": self.class().map(|c| format!("D{c}")), "percent": self.d })
    }
}

/// Weeks of the first county the farm touches, oldest first. The Monitor's
/// record is by county. A year's answer starts with the week its first day is
/// in, which is the last one of the year before's answer too.
pub fn weeks(years: &[Value]) -> Vec<Week> {
    let mut out: Vec<Week> = years
        .iter()
        .flat_map(|v| v["counties"][0]["weeks"].as_array().into_iter().flatten())
        .filter_map(|w| {
            let from = w["valid_start"].as_str().or(w["map_date"].as_str())?.to_owned();
            let d = ["d0", "d1", "d2", "d3", "d4"].map(|k| w[k].as_f64().unwrap_or(0.0));
            Some(Week { to: w["valid_end"].as_str().unwrap_or(&from).to_owned(), from, d })
        })
        .collect();
    out.sort_by(|a, b| a.from.cmp(&b.from));
    out.dedup_by(|a, b| a.from == b.from);
    out
}

/// The county's drought: the week a day falls in, and each year's in a line.
/// `list`: every week too.
pub fn drought_history(weeks: &[Week], day: Option<NaiveDate>, list: bool) -> Value {
    let mut years: BTreeMap<&str, Vec<&Week>> = BTreeMap::new();
    for w in weeks {
        years.entry(&w.from[..4]).or_default().push(w);
    }
    // Only the week that runs into the next year: this one wasn't looked up.
    years.retain(|y, w| w.iter().any(|w| w.to[..4] == **y));
    let whole: Vec<&Week> = years.values().flatten().copied().collect();
    let years: Vec<Value> = years
        .into_iter()
        .map(|(y, w)| {
            let n = |c: usize| w.iter().filter(|w| w.class().is_some_and(|x| x >= c)).count();
            json!({ "year": y, "weeks": w.len(), "weeks_dry": n(0), "weeks_in_drought": n(1), "weeks_severe": n(2),
                    "worst": w.iter().filter_map(|w| w.class()).max().map(|c| format!("D{c}")) })
        })
        .collect();
    let mut v = json!({ "years": years });
    if let Some(day) = day.map(|d| d.to_string()) {
        v["week"] = weeks.iter().find(|w| w.from <= day && day <= w.to).map_or(Value::Null, Week::json);
    }
    if list {
        // [from, class or -1]: a class a week draws the chart.
        v["weeks"] = whole.iter().map(|w| json!([w.from, w.class().map_or(-1, |c| c as i64)])).collect();
    }
    v
}

// ---- climate ---------------------------------------------------------------

/// `(year, month)` to rain (mm) and mean temperature (C).
pub type Months = BTreeMap<(i32, u32), (Option<f64>, Option<f64>)>;

pub fn months(answers: &[Value]) -> Months {
    let mut out = Months::new();
    for m in answers.iter().flat_map(|a| a["months"].as_array().into_iter().flatten()) {
        let Some((y, mo)) = m["month"].as_str().and_then(|t| t.split_once('-')) else { continue };
        if let (Ok(y), Ok(mo)) = (y.parse(), mo.parse()) {
            out.insert((y, mo), (m["precip_mm"].as_f64(), m["tavg_c"].as_f64()));
        }
    }
    out
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// The normal rain and temperature of a calendar month.
fn normal(m: &Months, month: u32) -> (Option<f64>, Option<f64>) {
    let of = |pick: fn(&(Option<f64>, Option<f64>)) -> Option<f64>| {
        let v: Vec<f64> = NORMAL.filter_map(|y| m.get(&(y, month)).and_then(pick)).collect();
        (v.len() >= NORMAL_YEARS).then(|| mean(&v)).flatten()
    };
    (of(|v| v.0), of(|v| v.1))
}

/// Rain over the twelve months ending with this one; `None` when one is missing.
fn twelve(m: &Months, end: (i32, u32)) -> Option<f64> {
    let (mut y, mut mo) = end;
    let mut sum = 0.0;
    for _ in 0..12 {
        sum += m.get(&(y, mo))?.0?;
        (y, mo) = if mo == 1 { (y - 1, 12) } else { (y, mo - 1) };
    }
    Some(sum)
}

/// The long view: the month a day falls in (or the last one on record) beside
/// its normal, the year up to it against every other, and each year since 1895.
pub fn climate(m: &Months, day: Option<NaiveDate>, list: bool) -> Option<Value> {
    let (first, last) = (*m.keys().next()?, *m.keys().next_back()?);
    let at = day.map_or(last, |d| (d.year(), d.month()));
    let r = |v: Option<f64>, d: usize| v.map(|v| round(v, d));
    let month_json = |y: i32, mo: u32| {
        let ((rain, temp), (usual_rain, usual_temp)) = (m.get(&(y, mo)).copied().unwrap_or_default(), normal(m, mo));
        json!({ "month": format!("{y}-{mo:02}"), "rain_mm": r(rain, 0), "normal_rain_mm": r(usual_rain, 0), "temp_c": r(temp, 1), "normal_temp_c": r(usual_temp, 1) })
    };
    let year_rain: Vec<f64> = (1..=12).filter_map(|mo| normal(m, mo).0).collect();
    let normal_year = (year_rain.len() == 12).then(|| year_rain.iter().sum::<f64>());
    let mut v = json!({
        "from": format!("{}-{:02}", first.0, first.1), "to": format!("{}-{:02}", last.0, last.1),
        "normal_years": "1991 to 2020", "normal_year_rain_mm": r(normal_year, 0),
    });
    if m.contains_key(&at) {
        v["month"] = month_json(at.0, at.1);
        if let Some(rain) = twelve(m, at) {
            // Every year's same twelve months, driest first.
            let mut all: Vec<f64> = (first.0..=last.0).filter_map(|y| twelve(m, (y, at.1))).collect();
            all.sort_by(f64::total_cmp);
            v["twelve_months"] = json!({
                "to": format!("{}-{:02}", at.0, at.1), "rain_mm": round(rain, 0), "normal_rain_mm": r(normal_year, 0),
                "drier_years": all.iter().filter(|x| **x < rain).count(), "years": all.len(),
            });
        }
    }
    let whole: Vec<(i32, f64, Option<f64>)> = (first.0..=last.0)
        .filter_map(|y| {
            let temps: Vec<f64> = (1..=12).filter_map(|mo| m.get(&(y, mo))?.1).collect();
            Some((y, twelve(m, (y, 12))?, (temps.len() == 12).then(|| mean(&temps)).flatten()))
        })
        .collect();
    let by_rain = |f: fn(&f64, &f64) -> std::cmp::Ordering| {
        let mut w: Vec<&(i32, f64, Option<f64>)> = whole.iter().collect();
        w.sort_by(|a, b| f(&a.1, &b.1));
        w.iter().take(3).map(|(y, rain, _)| json!({ "year": y, "rain_mm": round(*rain, 0) })).collect::<Vec<_>>()
    };
    v["driest"] = json!(by_rain(f64::total_cmp));
    v["wettest"] = json!(by_rain(|a, b| b.total_cmp(a)));
    v["normal_months"] = (1..=12).map(|mo| json!({ "month": mo, "rain_mm": r(normal(m, mo).0, 0), "temp_c": r(normal(m, mo).1, 1) })).collect();
    if list {
        // [year, rain, temperature].
        v["years"] = whole.iter().map(|(y, rain, t)| json!([y, round(*rain, 0), r(*t, 1)])).collect();
        v["year"] = (1..=12).filter(|mo| m.contains_key(&(at.0, *mo))).map(|mo| month_json(at.0, mo)).collect();
    }
    Some(v)
}

// ---- place/history ---------------------------------------------------------

/// Records passed on of one kind: all a source gives at once, or the few an agent reads first.
pub const MOST_RECORDS: usize = 60;
pub const FEW_RECORDS: usize = 8;

/// One kind of record as `firecrawl/place/history` gives it, kept to what is
/// understood: what isn't stays out rather than being guessed at.
pub fn records(l: &Value, day: Option<NaiveDate>, most: usize) -> Value {
    let keep =
        |v: &Value, keys: &[&str]| -> Map<String, Value> { keys.iter().filter(|k| !v[**k].is_null()).map(|k| ((*k).to_owned(), v[*k].clone())).collect() };
    let record = |r: &Value| {
        let mut out = keep(r, &["summary", "data", "describes", "match", "days_away", "evidence"]);
        let source = keep(&r["source"], &["name", "url", "license", "retrieved_at"]);
        if !source.is_empty() {
            out.insert("source".into(), Value::Object(source));
        }
        (!out.is_empty()).then_some(Value::Object(out))
    };
    let all = |k: &str| l[k].as_array().into_iter().flatten().filter_map(record).collect::<Vec<_>>();
    let (mut records, mut nearby) = (all("records"), all("nearby"));
    let total = l["total"].as_u64().unwrap_or(0).max(records.len() as u64);
    if day.is_none() {
        // Every one there is: the newest say most about the ground now.
        let end = |r: &Value| r["describes"]["to"].as_str().or(r["describes"]["from"].as_str()).unwrap_or_default().to_owned();
        records.sort_by_key(|r| std::cmp::Reverse(end(r)));
    }
    records.truncate(most);
    nearby.truncate(most);
    let mut out = keep(l, &["known_dates", "missing_years", "note"]);
    out.extend([
        ("status".to_owned(), json!(l["status"].as_str().unwrap_or("error"))),
        ("total".to_owned(), json!(total)),
        ("records".to_owned(), json!(records)),
        ("nearby".to_owned(), json!(nearby)),
    ]);
    Value::Object(out)
}

/// The records as a decision reads them at a glance: the newest of each kind
/// looked up, and the names of the rest. `data` is the records layer's own.
pub fn records_brief(data: &Value) -> Value {
    const NEWEST: usize = 2;
    let pick =
        |v: &Value, keys: &[&str]| -> Map<String, Value> { keys.iter().filter(|k| !v[**k].is_null()).map(|k| ((*k).to_owned(), v[*k].clone())).collect() };
    let looked_up: Map<String, Value> = data["layers"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, l)| {
            let mut v = pick(l, &["status", "about", "total", "asked_at", "new_since"]);
            let newest: Vec<Value> =
                l["records"].as_array().into_iter().flatten().take(NEWEST).map(|r| Value::Object(pick(r, &["summary", "describes", "match"]))).collect();
            if !newest.is_empty() {
                v.insert("newest".into(), json!(newest));
            }
            (name.clone(), Value::Object(v))
        })
        .collect();
    // What a new one is takes a line; the others' names say enough.
    let more: Vec<Value> = data["more"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|k| Value::Object(pick(k, if k["new_since"].is_null() { &["name", "credits"] } else { &["name", "credits", "about", "new_since"] })))
        .collect();
    json!({ "looked_up": looked_up, "more": more })
}

/// Where the records are of: the lot, when one was found.
pub fn location(v: &Value) -> Value {
    let l = &v["location"];
    json!({ "radius_m": l["radius_m"], "jurisdiction": l["jurisdiction"], "parcel": l["parcel"] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Option<NaiveDate> {
        Some(s.parse().unwrap())
    }

    /// 1895 to June 2020: 50 mm a month, a tenth more each July, and 2012 dry.
    fn long() -> Months {
        let mut m = Months::new();
        for y in 1895..=2020 {
            for mo in 1..=if y == 2020 { 6 } else { 12 } {
                let rain = if y == 2012 {
                    20.0
                } else if mo == 7 {
                    80.0
                } else {
                    50.0
                };
                m.insert((y, mo), (Some(rain), Some(10.0 + f64::from(mo))));
            }
        }
        m
    }

    // fixed-date: made-up history, never meets the clock
    #[test]
    fn a_month_is_read_beside_its_normal_and_a_year_beside_every_other() {
        let v = climate(&long(), d("2012-07-15"), true).unwrap();
        assert_eq!(v["month"]["month"], "2012-07");
        assert_eq!(v["month"]["rain_mm"], 20.0);
        // Thirty Julys, one of them 2012.
        assert_eq!(v["month"]["normal_rain_mm"], 78.0);
        assert_eq!(v["driest"][0]["year"], 2012);
        assert_eq!(v["years"].as_array().unwrap().len(), 125, "2020 isn't whole");
        let t = &v["twelve_months"];
        assert_eq!((t["rain_mm"].as_f64(), t["drier_years"].as_u64()), (Some(20.0 * 7.0 + 50.0 * 5.0), Some(0)));
        let now = climate(&long(), None, false).unwrap();
        assert_eq!(now["month"]["month"], "2020-06");
        assert!(now.get("years").is_none());
        assert!(climate(&long(), d("1890-01-01"), false).unwrap().get("month").is_none(), "before the record");
        assert!(climate(&Months::new(), None, false).is_none());
    }

    #[test]
    fn a_normal_needs_its_years() {
        let short: Months = long().into_iter().filter(|((y, _), _)| *y >= 2000).collect();
        let v = climate(&short, d("2012-07-15"), false).unwrap();
        assert_eq!(v["month"]["rain_mm"], 20.0);
        assert!(v["month"]["normal_rain_mm"].is_null(), "21 years are not thirty: {v}");
    }

    #[test]
    fn a_days_weather_needs_the_month_before_it() {
        // fixed-date: long past
        let daily: Vec<Value> = (0..31).map(|i| json!({ "date": (d("2012-06-14").unwrap() + chrono::Duration::days(i)).to_string(), "temperature_min_c": 21.0, "temperature_max_c": 38.04, "precipitation_sum_mm": 1.0 })).collect();
        let v = json!({ "daily": daily });
        let w = weather(&v, d("2012-07-14").unwrap()).unwrap();
        assert_eq!((w.temp_max_c, w.rain_mm, w.rain_30_days_mm), (38.0, 1.0, 30.0));
        assert!(weather(&v, d("2012-07-12").unwrap()).is_none(), "29 days are not thirty");
        assert!(weather(&json!({}), d("2012-07-12").unwrap()).is_none());
    }

    #[test]
    fn a_week_is_in_the_class_most_of_the_county_is_in() {
        let answer = json!({ "counties": [{ "weeks": [
            { "map_date": "2012-07-10", "valid_start": "2012-07-10", "valid_end": "2012-07-16", "none": 0, "d0": 10, "d1": 30, "d2": 40, "d3": 20, "d4": 0 },
            { "map_date": "2012-07-03", "valid_start": "2012-07-03", "valid_end": "2012-07-09", "none": 60, "d0": 40, "d1": 0, "d2": 0, "d3": 0, "d4": 0 },
        ] }] });
        let w = weeks(&[answer]);
        assert_eq!(w.iter().map(Week::class).collect::<Vec<_>>(), [None, Some(2)], "oldest first");
        let v = drought_history(&w, d("2012-07-12"), false);
        assert_eq!(v["week"]["class"], "D2");
        assert_eq!(v["years"][0]["weeks_severe"], 1);
        assert!(drought_history(&w, d("2012-08-12"), false)["week"].is_null(), "not on record");
        assert_eq!(drought_history(&w, None, true)["weeks"], json!([["2012-07-03", -1], ["2012-07-10", 2]]));
    }

    #[test]
    fn the_week_two_years_share_counts_once() {
        let week = |from: &str, to: &str| json!({ "valid_start": from, "valid_end": to, "none": 0, "d0": 100, "d1": 0, "d2": 0, "d3": 0, "d4": 0 });
        let year = |w: Vec<Value>| json!({ "counties": [{ "weeks": w }] });
        let (shared, next) = (week("2023-12-26", "2024-01-01"), week("2024-01-02", "2024-01-08"));
        let w = weeks(&[year(vec![shared.clone(), next]), year(vec![week("2022-12-27", "2023-01-02"), week("2023-01-03", "2023-01-09"), shared])]);
        let v = drought_history(&w, d("2023-01-01"), true);
        assert_eq!(
            v["years"].as_array().unwrap().iter().map(|y| (y["year"].as_str().unwrap(), y["weeks"].as_u64().unwrap())).collect::<Vec<_>>(),
            [("2023", 2), ("2024", 1)]
        );
        assert_eq!(v["weeks"][0][0], "2023-01-03", "2022 wasn't looked up");
        assert_eq!(v["week"]["from"], "2022-12-27", "still the week of New Year's Day");
    }

    #[test]
    fn ground_in_two_watersheds_names_both() {
        let v = place(
            &json!({ "counties": [{ "id": "20127", "name": "Morris County", "state": "KS" }], "basins": [{ "id": "11070201", "name": "Neosho Headwaters" }, { "id": "11070203", "name": "Lower Cottonwood" }], "forecast_offices": [] }),
        );
        assert_eq!(
            (v["county"].as_str(), v["watershed"].as_str(), v["huc8"].as_str()),
            (Some("Morris County"), Some("Neosho Headwaters, Lower Cottonwood"), Some("11070201, 11070203"))
        );
        assert!(v["forecast_office"].is_null() && v["climate_division"].is_null());
    }

    #[test]
    fn alerts_that_are_over_are_gone_and_the_worst_come_first() {
        let v = json!({ "alerts": [
            { "event": "Wind Advisory", "severity": "Moderate", "ends": "2020-01-02T00:00:00-06:00" },
            { "event": "Blizzard Warning", "severity": "Severe", "ends": null, "expires": "2020-01-02T00:00:00-06:00", "ugc": ["x"] },
            { "event": "Old", "severity": "Extreme", "ends": "2019-12-31T00:00:00-06:00" },
        ] });
        let a = alerts(&v, "2020-01-01T00:00:00Z".parse().unwrap());
        assert_eq!(a.iter().map(|a| a["event"].as_str().unwrap()).collect::<Vec<_>>(), ["Blizzard Warning", "Wind Advisory"]);
        assert!(a[0].get("ugc").is_none());
    }

    #[test]
    fn records_keep_their_dates_and_what_they_are_not() {
        // fixed-date: long past
        let of = |from: &str, to: &str| json!({ "summary": to, "match": "on_date", "describes": { "from": from, "to": to, "basis": "recorded" }, "internal": 1, "source": { "name": "County", "license": "Public", "provider": "x" } });
        let deeds = json!({ "status": "hit", "total": 70, "note": "1 of 3 sources could not be read.", "checked": [], "records": [of("1998-04-02", "1998-04-02"), of("2018-01-25", "2018-01-25"), of("2005-01-01", "2005-12-31")] });
        let now = records(&deeds, None, 2);
        let names = |v: &Value| v["records"].as_array().unwrap().iter().map(|r| r["summary"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(names(&now), ["2018-01-25", "2005-12-31"], "the newest first");
        assert_eq!((now["total"].as_u64(), now["note"].as_str()), (Some(70), Some("1 of 3 sources could not be read.")));
        assert_eq!(now["records"][0]["source"], json!({ "name": "County", "license": "Public" }));
        assert!(now["records"][0].get("internal").is_none());
        let empty = json!({ "status": "empty", "records": [], "nearby": [{ "summary": "File Correction", "match": "before", "data": {} }] });
        let on = records(&empty, d("2012-07-15"), 50);
        assert_eq!(
            (on["status"].as_str(), on["records"].as_array().map(Vec::len), on["nearby"][0]["match"].as_str()),
            (Some("empty"), Some(0), Some("before"))
        );
        assert_eq!(records(&json!({ "status": "no_coverage" }), None, 50)["nearby"], json!([]), "a list it leaves out is empty");
    }
}
