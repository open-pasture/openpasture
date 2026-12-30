//! Satellite photos of the farm: which pass to take, and where its corners lie.

use std::collections::HashMap;

use chrono::NaiveDate;
use op_geo::LonLat;
use serde_json::Value;

/// Cloudier than this over the whole image is a last resort (percent).
const CLOUDY: f64 = 20.0;
/// The farm's own passes say how much of the farm itself was clear.
const CLEAR: f64 = 0.9;

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub id: String,
    pub date: NaiveDate,
}

/// The clear pass nearest to a day, or the latest; the clearest when none is
/// clear. `clear`: the share of the farm each day's pass saw, where the farm
/// has its own copy: clouds elsewhere in a 100 km image don't matter.
pub fn choose(search: &Value, day: Option<NaiveDate>, clear: &HashMap<String, f64>) -> Option<Scene> {
    let mut found: Vec<(bool, i64, f64, Scene)> = search["scenes"]
        .as_array()?
        .iter()
        .filter(|s| s["covers_geometry"] != false)
        .filter_map(|s| {
            let text = s["date"].as_str()?;
            let date: NaiveDate = text.parse().ok()?;
            let cloud = s["cloud_cover_pct"].as_f64().unwrap_or(100.0);
            let own = clear.get(text);
            let ok = own.map_or(cloud <= CLOUDY, |c| *c >= CLEAR);
            let away = day.map_or(-i64::from(chrono::Datelike::num_days_from_ce(&date)), |d| (date - d).num_days().abs());
            Some((!ok, away, own.map_or(cloud, |c| 100.0 * (1.0 - c)), Scene { id: s["id"].as_str()?.to_owned(), date }))
        })
        .collect();
    let any_clear = found.iter().any(|f| !f.0);
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| if any_clear { a.1.cmp(&b.1) } else { a.2.total_cmp(&b.2) }).then(a.3.id.cmp(&b.3.id)));
    found.into_iter().next().map(|f| f.3)
}

/// The photo's corners, clockwise from the north-west, as the map wants them.
/// The answer gives the shape's own edges in UTM metres; the photo is the
/// whole pixels that touch it.
pub fn corners(clip: &Value) -> Option<[LonLat; 4]> {
    let b = &clip["bounds_utm"];
    let px = clip["pixel_size_m"].as_f64().filter(|p| *p > 0.0)?;
    let epsg = clip["epsg"].as_i64()?;
    let edge = |k: &str| b[k].as_f64();
    let (w, s, e, n) =
        ((edge("xmin")? / px).floor() * px, (edge("ymin")? / px).floor() * px, (edge("xmax")? / px).ceil() * px, (edge("ymax")? / px).ceil() * px);
    let at = |x, y| utm_to_lonlat(epsg, x, y);
    Some([at(w, n)?, at(e, n)?, at(e, s)?, at(w, s)?])
}

/// UTM (EPSG 326xx north, 327xx south) to WGS 84, Krüger's series: good to a millimetre inside a zone.
fn utm_to_lonlat(epsg: i64, easting: f64, northing: f64) -> Option<LonLat> {
    let zone = epsg % 100;
    let false_north = match epsg / 100 {
        326 => 0.0,
        327 => 10_000_000.0,
        _ => return None,
    };
    if !(1..=60).contains(&zone) {
        return None;
    }
    const F: f64 = 1.0 / 298.257_223_563;
    let n = F / (2.0 - F);
    let (n2, n3) = (n * n, n * n * n);
    let radius = 6_378_137.0 / (1.0 + n) * (1.0 + n2 / 4.0 + n2 * n2 / 64.0) * 0.9996;
    let (xi, eta) = ((northing - false_north) / radius, (easting - 500_000.0) / radius);
    let beta = [n / 2.0 - 2.0 * n2 / 3.0 + 37.0 * n3 / 96.0, n2 / 48.0 + n3 / 15.0, 17.0 * n3 / 480.0];
    let (mut x, mut y) = (xi, eta);
    for (j, b) in beta.iter().enumerate() {
        let k = 2.0 * (j as f64 + 1.0);
        x -= b * (k * xi).sin() * (k * eta).cosh();
        y -= b * (k * xi).cos() * (k * eta).sinh();
    }
    let chi = (x.sin() / y.cosh()).asin();
    let delta = [2.0 * n - 2.0 * n2 / 3.0 - 2.0 * n3, 7.0 * n2 / 3.0 - 8.0 * n3 / 5.0, 56.0 * n3 / 15.0];
    let lat = chi + delta.iter().enumerate().map(|(j, d)| d * (2.0 * (j as f64 + 1.0) * chi).sin()).sum::<f64>();
    let lon = (zone as f64 * 6.0 - 183.0) + y.sinh().atan2(x.cos()).to_degrees();
    Some([lon, lat.to_degrees()])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_corners_are_the_ground_the_photo_shows() {
        // Alexandria's own example: this box, drawn as five by five 10 m pixels.
        let clip = json!({ "epsg": 32613, "pixel_size_m": 10, "native_width": 5, "native_height": 5,
            "bounds_utm": { "xmax": 476983.64666648704, "xmin": 476949.40946222196, "ymax": 4429501.405501108, "ymin": 4429468.004886297 } });
        // Its own edges first: they are the box asked for.
        let p = utm_to_lonlat(32613, 476949.40946222196, 4429501.405501108).unwrap();
        assert!((p[0] - -105.2701).abs() < 2e-6 && (p[1] - 40.0154).abs() < 2e-6, "{p:?}");
        let [nw, ne, se, sw] = corners(&clip).unwrap();
        assert!(nw[0] < -105.2701 && nw[1] > 40.0154 && se[0] > -105.2697 && se[1] < 40.0151, "whole pixels reach past it");
        let wide = op_geo::projection::distance_m(nw, ne);
        // A map metre isn't quite a ground metre this far from the zone's middle.
        assert!((wide - 50.0).abs() < 0.3, "{wide}");
        assert!((op_geo::projection::distance_m(nw, sw) - 50.0).abs() < 0.3);
        assert!(corners(&json!({ "epsg": 4326, "pixel_size_m": 10, "bounds_utm": {} })).is_none());
    }

    #[test]
    fn the_nearest_clear_pass_is_taken() {
        // fixed-date: made-up passes, never meets the clock
        let scenes = |v: &[(&str, &str, f64)]| json!({ "scenes": v.iter().map(|(id, date, cloud)| json!({ "id": id, "date": date, "cloud_cover_pct": cloud, "covers_geometry": true })).collect::<Vec<_>>() });
        let s = scenes(&[("new", "2020-06-20", 55.0), ("clear", "2020-06-10", 5.0), ("old", "2020-05-02", 0.0)]);
        let none = HashMap::new();
        let id = |s: &Value, day: Option<&str>, own: &HashMap<String, f64>| choose(s, day.map(|d| d.parse().unwrap()), own).unwrap().id;
        assert_eq!(id(&s, None, &none), "clear");
        assert_eq!(id(&s, Some("2020-05-08"), &none), "old");
        // The farm itself was clear on the cloudy day.
        assert_eq!(id(&s, None, &HashMap::from([("2020-06-20".to_owned(), 0.97)])), "new");
        // And under the only cloud of the clear one.
        assert_eq!(id(&s, None, &HashMap::from([("2020-06-10".to_owned(), 0.2)])), "old");
        let cloudy = scenes(&[("a", "2020-06-20", 55.0), ("b", "2020-06-10", 30.0)]);
        assert_eq!(id(&cloudy, None, &none), "b", "the clearest when none is clear");
        assert!(choose(&scenes(&[]), None, &none).is_none());
        let half = json!({ "scenes": [{ "id": "x", "date": "2020-06-20", "cloud_cover_pct": 0, "covers_geometry": false }] });
        assert!(choose(&half, None, &none).is_none());
    }
}
