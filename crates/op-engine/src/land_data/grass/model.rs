//! How grass stands, grows and is eaten, cell by cell and day by day. Pure:
//! [`run`] turns weather, soil, satellite passes, grazing and measured heights
//! into standing grass.
//!
//! Growth is light caught by green leaf, turned into dry matter, held back by
//! cold, heat and dry soil. Short grass catches little light and grows back
//! slowly. How much a kilogram of light makes is set per soil so that an
//! ungrazed average year grows what USDA says it does ([`site_scale`]).
//!
//! When grass wakes, how fast it gets going and how it dies back differ from
//! one pasture to the next ([`Rules`]); [`fit`] picks what would have foretold
//! the farm's own past satellite passes best. The other numbers are textbook
//! round ones. Every clear pass and every measured height then pulls the model
//! to what was seen.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// One day's weather over the farm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    pub temp_min_c: f64,
    pub temp_max_c: f64,
    pub rain_mm: f64,
    pub sun_mj_m2: f64,
    pub et0_mm: f64,
}

/// What a soil gives grass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Site {
    /// Water it holds for plants when full, mm.
    pub water_mm: f64,
    /// Growth here against the general rule ([`site_scale`]).
    pub scale: f64,
}

/// A soil without a survey: a middling loam.
pub const DEFAULT_WATER_MM: f64 = 150.0;

/// Share of sunlight plants can use.
const PAR: f64 = 0.48;
/// kg of dry matter above ground per hectare for each MJ/m² of usable light caught (1 g/MJ).
const PER_MJ: f64 = 10.0;
/// How fast light fades going down through leaves.
const FADE: f64 = 0.5;
/// m² of leaf per m² of ground for each kg/ha of green.
const LEAF: f64 = 0.001;
/// Green that comes back from the crown whatever happened above it, kg/ha.
const CROWN: f64 = 60.0;
/// Share more of green that dies in a day when all water is gone, and on a hard frost.
const DIES_DRY: f64 = 0.02;
const DIES_FROZEN: f64 = 0.05;
/// Share of standing dead grass that falls in a day: a third over a winter, and
/// most of it once new growth and warm wet weather come.
const FALLS: f64 = 0.0025;
const FALLS_GROWING: f64 = 0.01;
/// Cattle can't bite shorter than this, kg/ha.
const BITE_TO: f64 = 250.0;
/// They take green this many times as readily as dead.
const LIKES_GREEN: f64 = 3.0;
/// Denser than this looks all alike from space.
const SATURATED: f32 = 0.8;
/// Under this share of good growing conditions, green that is gone has died
/// where it stood; over it, something took it (hay, animals without collars).
const GROWING: f64 = 0.4;
/// Days before the model is held to account for its misses.
const SETTLE_DAYS: usize = 60;
/// "This week", days.
pub const WEEK: usize = 7;

/// What differs from one pasture to the next.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    /// Mean °C at which grass starts to grow; best from [`BEST_ABOVE`] over it.
    pub wakes_c: f64,
    /// Growth from the roots' reserves, as light caught whatever leaf there is:
    /// how fast it gets going in spring and after grazing.
    pub reserve: f64,
    /// Share of green that dies in a day in good weather.
    pub dies: f64,
    /// More of it when too cold to grow.
    pub dies_cold: f64,
    /// How far a satellite pass moves the model to what it saw.
    pub trust: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { wakes_c: 6.0, reserve: 0.3, dies: 0.012, dies_cold: 0.03, trust: 0.6 }
    }
}

const BEST_ABOVE: f64 = 13.0;

impl Rules {
    /// How far the day's cold or heat lets grass grow, 0 to 1: none over 40 °C.
    pub fn warmth(&self, d: &Day) -> f64 {
        let t = (d.temp_min_c + d.temp_max_c) / 2.0;
        let w = ((t - self.wakes_c) / BEST_ABOVE).min((40.0 - t) / 10.0).clamp(0.0, 1.0);
        if d.temp_min_c < -2.0 { w * 0.3 } else { w }
    }
}

/// Share of light caught by this much green.
fn catches(green: f64) -> f64 {
    1.0 - (-FADE * LEAF * green).exp()
}

/// Green (kg/ha) that looks this green from space: light caught is
/// 1.24 NDVI - 0.168 (Sims and others, 2005), and the leaf that catches it.
pub fn green_seen(ndvi: f32) -> f64 {
    let caught = (1.24 * f64::from(ndvi) - 0.168).clamp(0.0, 0.95);
    -(1.0 - caught).ln() / (FADE * LEAF)
}

#[derive(Debug, Clone, Copy)]
struct Cell {
    green: f64,
    dead: f64,
    water: f64,
}

impl Cell {
    fn new(site: &Site) -> Self {
        Cell { green: CROWN, dead: 0.0, water: site.water_mm * 0.6 }
    }

    fn standing(&self) -> f64 {
        self.green + self.dead
    }

    /// How far soil water lets it grow: freely until half is gone.
    fn moist(&self, site: &Site) -> f64 {
        (self.water / (0.5 * site.water_mm)).clamp(0.0, 1.0)
    }

    /// A day's weather; what it grew.
    fn grow(&mut self, r: &Rules, d: &Day, warm: f64, site: &Site) -> f64 {
        let caught = catches(self.green);
        self.water = (self.water + d.rain_mm).min(site.water_mm);
        let moist = self.moist(site);
        let grown = d.sun_mj_m2 * PAR * caught.max(r.reserve) * PER_MJ * warm * moist * site.scale;
        self.water = (self.water - d.et0_mm * (0.3 + 0.7 * caught) * moist).max(0.0);
        let dies = r.dies + r.dies_cold * (1.0 - warm) + DIES_DRY * (1.0 - moist) + if d.temp_min_c < -2.0 { DIES_FROZEN } else { 0.0 };
        let died = (self.green - CROWN).max(0.0) * dies;
        self.green += grown - died;
        self.dead += died - self.dead * (FALLS + FALLS_GROWING * warm * moist);
        grown
    }

    /// Take up to `want` kg/ha; what was there to take.
    fn bite(&mut self, want: f64) -> f64 {
        let took = want.min((self.standing() - BITE_TO).max(0.0));
        if took <= 0.0 {
            return 0.0;
        }
        let green = (took * LIKES_GREEN * self.green / (LIKES_GREEN * self.green + self.dead)).clamp((took - self.dead).max(0.0), self.green);
        self.green -= green;
        self.dead -= took - green;
        took
    }
}

/// A soil as the survey has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Soil {
    pub water_mm: f64,
    /// A normal year's growth, kg/ha.
    pub production: Option<f64>,
}

impl Default for Soil {
    fn default() -> Self {
        Soil { water_mm: DEFAULT_WATER_MM, production: None }
    }
}

/// How much better or worse than the general rule a soil must grow for an
/// average ungrazed year of `days` to make what the survey says.
pub fn site(r: &Rules, days: &[Day], soil: &Soil) -> Site {
    let water_mm = soil.water_mm;
    let years = days.len() as f64 / 365.25;
    let Some(production) = soil.production.filter(|p| years >= 1.0 && *p > 0.0) else { return Site { water_mm, scale: 1.0 } };
    let year = |scale: f64| {
        let site = Site { water_mm, scale };
        let mut c = Cell::new(&site);
        days.iter().map(|d| c.grow(r, d, r.warmth(d), &site)).sum::<f64>() / years
    };
    // More leaf catches more light, so growth isn't in proportion: halve in on it.
    let (mut lo, mut hi) = (0.2, 4.0);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        if year(mid) < production { lo = mid } else { hi = mid }
    }
    Site { water_mm, scale: (lo + hi) / 2.0 }
}

/// Fewer passes than this say too little to fit [`Rules`] to.
pub const FIT_PASSES: usize = 30;

/// The rules that would have foretold the passes of `i` best, each from the
/// day before it; the general ones when there are too few. `soils` in the
/// order of `i.sites`, which each try sets anew for an average of `past`.
pub fn fit(i: &mut Inputs, soils: &[Soil], past: &[Day]) -> Rules {
    let mut best = Rules::default();
    let miss = |i: &mut Inputs, r: Rules| {
        i.sites = soils.iter().map(|s| site(&r, past, s)).collect();
        i.rules = r;
        let m = run(i).misses;
        (m.len() >= FIT_PASSES).then(|| m.iter().map(|m| m.off).sum::<f64>() / m.len() as f64)
    };
    let Some(mut least) = miss(i, best) else { return best };
    type Knob = (fn(&mut Rules, f64), &'static [f64]);
    let knobs: [Knob; 5] = [
        (|r, v| r.wakes_c = v, &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0]),
        (|r, v| r.reserve = v, &[0.1, 0.2, 0.3, 0.4, 0.5]),
        (|r, v| r.dies = v, &[0.006, 0.009, 0.012, 0.016, 0.022, 0.03]),
        (|r, v| r.dies_cold = v, &[0.0, 0.015, 0.03, 0.05, 0.08]),
        (|r, v| r.trust = v, &[0.4, 0.5, 0.6, 0.7, 0.8, 0.9]),
    ];
    // One knob at a time, twice over: they lean on each other a little.
    for (set, values) in knobs.iter().chain(&knobs) {
        let from = best;
        for v in *values {
            let mut r = from;
            set(&mut r, *v);
            if r != from
                && let Some(m) = miss(i, r).filter(|m| *m < least)
            {
                (least, best) = (m, r);
            }
        }
    }
    best
}

/// What one herd ate in a day, and where: shares of its time by cell. Shares
/// under 1 in all are time spent off this ground.
#[derive(Debug, Clone, Default)]
pub struct Bite {
    pub kg: f64,
    pub at: Vec<(u32, f64)>,
}

/// A height measured over some cells, as the standing grass it means.
#[derive(Debug, Clone)]
pub struct Measured {
    pub cells: Vec<u32>,
    pub kg_ha: f64,
}

/// Everything by day index into `days`.
pub struct Inputs {
    pub rules: Rules,
    pub cell_ha: f64,
    pub sites: Vec<Site>,
    /// Each cell's index into `sites`.
    pub site: Vec<u16>,
    pub days: Vec<Day>,
    /// The last day that has happened; the rest are forecast.
    pub today: usize,
    pub passes: BTreeMap<usize, Vec<f32>>,
    pub bites: BTreeMap<usize, Vec<Bite>>,
    pub measured: BTreeMap<usize, Vec<Measured>>,
    /// The first day to keep a frame of, and how many days apart.
    pub keep_from: usize,
    pub keep_every: usize,
}

/// How far off the model's green was from what each satellite pass saw,
/// before the pass corrected it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Miss {
    pub day: usize,
    /// Mean green seen, kg/ha.
    pub seen: f64,
    /// Mean miss of a cell, either way, kg/ha.
    pub off: f64,
    /// Mean of model less seen: over zero, the model ran high.
    pub bias: f64,
    /// The miss had each cell just stayed as the pass before saw it: what the model has to beat.
    pub unchanged_off: f64,
}

/// Today, by cell.
#[derive(Debug, Clone, Default)]
pub struct Now {
    /// kg/ha.
    pub standing: Vec<f32>,
    /// Share of it green.
    pub green: Vec<f32>,
    /// kg/ha a day over the last [`WEEK`].
    pub growth: Vec<f32>,
    /// kg/ha over the last [`WEEK`].
    pub eaten: Vec<f32>,
    /// Share of the soil's water left.
    pub water: Vec<f32>,
}

pub struct Out {
    /// Standing kg/ha by day index.
    pub frames: Vec<(usize, Vec<f32>)>,
    pub now: Now,
    pub misses: Vec<Miss>,
}

pub fn run(i: &Inputs) -> Out {
    let n = i.site.len();
    let site = |c: usize| &i.sites[i.site[c] as usize];
    let mut cells: Vec<Cell> = (0..n).map(|c| Cell::new(site(c))).collect();
    // How much more or less stands here than its greenness says, learned from measured heights.
    let mut heavier = vec![1.0f64; n];
    // Green as last seen.
    let mut last = vec![f64::NAN; n];
    let (mut growth, mut eaten) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut out = Out { frames: vec![], now: Now::default(), misses: vec![] };
    let week = (i.today + 1).saturating_sub(WEEK)..=i.today;
    for (d, day) in i.days.iter().enumerate() {
        let warm = i.rules.warmth(day);
        for (c, cell) in cells.iter_mut().enumerate() {
            let grown = cell.grow(&i.rules, day, warm, site(c));
            if week.contains(&d) {
                growth[c] += (grown / WEEK as f64) as f32;
            }
        }
        // The forecast is of grass left alone.
        if d <= i.today {
            for b in i.bites.get(&d).into_iter().flatten() {
                graze(&mut cells, b, i.cell_ha, week.contains(&d).then_some(&mut eaten));
            }
            for m in i.measured.get(&d).into_iter().flatten() {
                measure(&mut cells, &mut heavier, m);
            }
            if let Some(seen) = i.passes.get(&d) {
                let miss = look(&mut cells, &heavier, seen, &mut last, i.rules.trust, warm, &site);
                out.misses.extend(miss.filter(|_| d >= SETTLE_DAYS).map(|m| Miss { day: d, ..m }));
            }
        }
        if d >= i.keep_from && (d == i.today || d.abs_diff(i.today).is_multiple_of(i.keep_every)) {
            out.frames.push((d, cells.iter().map(|c| c.standing() as f32).collect()));
        }
        if d == i.today {
            out.now = Now {
                standing: cells.iter().map(|c| c.standing() as f32).collect(),
                green: cells.iter().map(|c| (c.green / c.standing()) as f32).collect(),
                growth: std::mem::take(&mut growth),
                eaten: std::mem::take(&mut eaten),
                water: cells.iter().enumerate().map(|(c, x)| (x.water / site(c).water_mm) as f32).collect(),
            };
            growth = vec![0.0; n];
        }
    }
    out
}

/// A herd's day of eating where it was. What bare cells can't give comes from
/// the rest of the ground it was on; what none of it can, wasn't eaten here.
fn graze(cells: &mut [Cell], b: &Bite, cell_ha: f64, mut eaten: Option<&mut Vec<f32>>) {
    let mut left = b.kg * b.at.iter().map(|a| a.1).sum::<f64>();
    let mut open: Vec<(u32, f64)> = b.at.clone();
    for _ in 0..4 {
        let share: f64 = open.iter().map(|a| a.1).sum();
        if left < 0.01 || share <= 0.0 {
            break;
        }
        let round = left;
        open.retain(|(c, s)| {
            let want = round * s / share / cell_ha;
            let took = cells[*c as usize].bite(want);
            left -= took * cell_ha;
            if let Some(e) = eaten.as_deref_mut() {
                e[*c as usize] += took as f32;
            }
            took >= want * 0.999
        });
    }
}

fn measure(cells: &mut [Cell], heavier: &mut [f64], m: &Measured) {
    let mean = m.cells.iter().map(|c| cells[*c as usize].standing()).sum::<f64>() / m.cells.len().max(1) as f64;
    let by = m.kg_ha / mean.max(1.0);
    for c in &m.cells {
        let cell = &mut cells[*c as usize];
        cell.green *= by;
        cell.dead *= by;
        heavier[*c as usize] = (heavier[*c as usize] * by).clamp(0.5, 2.0);
    }
}

/// Move each cell the pass saw toward what it saw; how far off they were, over
/// the cells the pass before saw too.
fn look<'a>(cells: &mut [Cell], heavier: &[f64], seen: &[f32], last: &mut [f64], trust: f64, warm: f64, site: &impl Fn(usize) -> &'a Site) -> Option<Miss> {
    let (mut m, mut n) = (Miss::default(), 0.0);
    for (c, cell) in cells.iter_mut().enumerate() {
        if seen[c].is_nan() {
            continue;
        }
        let there = green_seen(seen[c]) * heavier[c];
        let before = std::mem::replace(&mut last[c], there);
        if seen[c] >= SATURATED && cell.green >= there {
            continue;
        }
        if !before.is_nan() {
            m.seen += there;
            m.off += (cell.green - there).abs();
            m.bias += cell.green - there;
            m.unchanged_off += (before - there).abs();
            n += 1.0;
        }
        let to = cell.green + trust * (there - cell.green);
        if to < cell.green && warm * cell.moist(site(c)) < GROWING {
            cell.dead += cell.green - to;
        }
        cell.green = to;
    }
    (n > 0.0).then(|| Miss { day: 0, seen: m.seen / n, off: m.off / n, bias: m.bias / n, unchanged_off: m.unchanged_off / n })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A year of even weather from a day long past, `n` days of it.
    fn days(n: usize, temp: f64, rain: f64) -> Vec<Day> {
        let first = NaiveDate::from_ymd_opt(2001, 1, 1).unwrap();
        (0..n)
            .map(|i| Day {
                date: first + chrono::Duration::days(i as i64),
                temp_min_c: temp - 5.0,
                temp_max_c: temp + 5.0,
                rain_mm: rain,
                sun_mj_m2: 20.0,
                et0_mm: 5.0,
            })
            .collect()
    }

    fn inputs(cells: usize, days: Vec<Day>) -> Inputs {
        Inputs {
            rules: Rules::default(),
            cell_ha: 0.01,
            sites: vec![Site { water_mm: 150.0, scale: 1.0 }],
            site: vec![0; cells],
            today: days.len() - 1,
            days,
            passes: BTreeMap::new(),
            bites: BTreeMap::new(),
            measured: BTreeMap::new(),
            keep_from: usize::MAX,
            keep_every: 1,
        }
    }

    fn standing(i: &Inputs) -> Vec<f32> {
        run(i).now.standing
    }

    #[test]
    fn grass_grows_in_warm_wet_weather_and_not_in_cold_or_drought() {
        let after = |temp, rain| standing(&inputs(1, days(90, temp, rain)))[0];
        assert!(after(22.0, 8.0) > 2500.0, "{}", after(22.0, 8.0));
        assert!(after(2.0, 8.0) < 100.0, "{}", after(2.0, 8.0));
        assert!(after(22.0, 0.0) < after(22.0, 8.0) / 3.0, "{}", after(22.0, 0.0));
        let week = run(&inputs(1, days(90, 22.0, 8.0))).now.growth[0];
        assert!((20.0..150.0).contains(&week), "{week} kg/ha a day");
    }

    #[test]
    fn a_soil_grows_what_the_survey_says_in_an_average_year() {
        // Two seasons a year, near enough: half warm, half cold.
        let mut w = days(1095, 20.0, 3.0);
        for (i, d) in w.iter_mut().enumerate() {
            if i % 365 < 180 {
                (d.temp_min_c, d.temp_max_c) = (-8.0, 2.0);
            }
        }
        let r = Rules::default();
        for want in [2500.0, 6000.0] {
            let site = site(&r, &w, &Soil { water_mm: 100.0, production: Some(want) });
            let mut c = Cell::new(&site);
            let got = w.iter().map(|d| c.grow(&r, d, r.warmth(d), &site)).sum::<f64>() / 3.0;
            assert!((got - want).abs() < want * 0.02, "{got} for {want}");
        }
        assert_eq!(site(&r, &w[..100], &Soil { water_mm: 100.0, production: Some(2500.0) }).scale, 1.0, "too little weather to say");
    }

    #[test]
    fn what_a_herd_eats_is_gone_from_where_it_stood_and_nowhere_else() {
        let mut i = inputs(4, days(90, 22.0, 8.0));
        let left_alone = standing(&i);
        i.bites.insert(89, vec![Bite { kg: 20.0, at: vec![(0, 0.75), (1, 0.25)] }]);
        let out = run(&i);
        let gone: Vec<f32> = left_alone.iter().zip(&out.now.standing).map(|(a, b)| a - b).collect();
        assert!((gone[0] - 1500.0).abs() < 1.0 && (gone[1] - 500.0).abs() < 1.0, "{gone:?}");
        assert_eq!(&gone[2..], [0.0, 0.0]);
        assert!((out.now.eaten.iter().sum::<f32>() * 0.01 - 20.0).abs() < 0.01);
    }

    #[test]
    fn a_herd_with_nothing_left_under_it_eats_the_rest_of_its_ground_and_never_the_roots() {
        let mut i = inputs(3, days(90, 22.0, 8.0));
        let stood = standing(&i)[0];
        let room = f64::from(stood) - BITE_TO;
        // One cell and a half's worth, nearly all of the time on the first.
        i.bites.insert(89, vec![Bite { kg: room * 1.5 * 0.01, at: vec![(0, 0.9), (1, 0.1)] }]);
        let s = standing(&i);
        assert!((f64::from(s[0]) - BITE_TO).abs() < 1.0, "{s:?}");
        assert!((f64::from(s[1]) - BITE_TO - room / 2.0).abs() < 2.0, "{s:?}");
        i.bites.insert(89, vec![Bite { kg: 1e6, at: vec![(0, 0.5), (1, 0.5)] }]);
        let s = standing(&i);
        assert!((f64::from(s[0]) - BITE_TO).abs() < 1.0 && (f64::from(s[1]) - BITE_TO).abs() < 1.0 && s[2] == stood);
    }

    #[test]
    fn grass_grazed_short_grows_back_slower() {
        let mut i = inputs(2, days(100, 22.0, 8.0));
        i.bites.insert(85, vec![Bite { kg: 1e6, at: vec![(0, 1.0)] }]);
        let g = run(&i).now.growth;
        assert!(g[0] < g[1] * 0.6 && g[0] > 0.0, "{g:?}");
    }

    #[test]
    fn a_pass_pulls_the_model_to_what_it_saw_and_counts_the_miss() {
        let mut i = inputs(2, days(90, 22.0, 8.0));
        let before = standing(&i)[0];
        i.passes.insert(89, vec![0.3, f32::NAN]);
        let out = run(&i);
        assert!(out.now.standing[0] < before * 0.75, "hayed or grazed unseen: {} of {before}", out.now.standing[0]);
        assert_eq!(out.now.standing[1], before, "under cloud");
        assert!(out.misses.is_empty(), "nothing seen before to compare with");
        i.passes.insert(80, vec![0.5, f32::NAN]);
        let m = run(&i).misses;
        assert_eq!(m.iter().map(|m| m.day).collect::<Vec<_>>(), [89]);
        assert!(m[0].bias > 0.0 && (m[0].off - m[0].bias).abs() < 1e-9 && m[0].unchanged_off > 0.0);
        // In the cold, green gone has died standing: nothing took it.
        let mut cold = days(90, 22.0, 8.0);
        (cold[89].temp_min_c, cold[89].temp_max_c) = (0.0, 6.0);
        let mut i = inputs(1, cold);
        let before = standing(&i)[0];
        i.passes.insert(89, vec![0.3]);
        assert!((standing(&i)[0] - before).abs() < 1.0);
    }

    #[test]
    fn a_measured_height_is_what_stands_and_later_passes_keep_to_it() {
        let mut i = inputs(2, days(90, 22.0, 8.0));
        let before = standing(&i)[0];
        i.measured.insert(89, vec![Measured { cells: vec![0], kg_ha: 1500.0 }]);
        let s = standing(&i);
        assert!((s[0] - 1500.0).abs() < 1.0 && s[1] == before);
        let (seen, half) = (0.6f32, f64::from(before) / 2.0);
        let mut i = inputs(2, days(120, 22.0, 8.0));
        i.measured.insert(89, vec![Measured { cells: vec![0], kg_ha: half }]);
        i.passes.extend([(95, vec![seen; 2]), (105, vec![seen; 2]), (119, vec![seen; 2])]);
        let s = standing(&i);
        assert!(s[0] < s[1] * 0.75, "{s:?}");
    }

    #[test]
    fn the_forecast_leaves_the_grass_alone() {
        let mut i = inputs(1, days(97, 22.0, 8.0));
        (i.today, i.keep_from) = (89, 88);
        for d in 80..97 {
            i.bites.insert(d, vec![Bite { kg: 1.0, at: vec![(0, 1.0)] }]);
        }
        let out = run(&i);
        assert_eq!(out.frames.iter().map(|f| f.0).collect::<Vec<_>>(), (88..97).collect::<Vec<_>>());
        assert!(out.frames.windows(2).skip(1).all(|w| w[1].1[0] > w[0].1[0]), "{:?}", out.frames);
        assert_eq!(out.now.standing, out.frames[1].1);
    }

    #[test]
    fn the_rules_are_fitted_to_what_the_passes_saw() {
        // Two years of a warm and a cold half; passes of grass that dies back fast.
        let mut w = days(730, 20.0, 6.0);
        for (i, d) in w.iter_mut().enumerate() {
            let t = 14.0 - 14.0 * (i as f64 / 365.0 * std::f64::consts::TAU).cos();
            (d.temp_min_c, d.temp_max_c) = (t - 5.0, t + 5.0);
        }
        let truth = Rules { wakes_c: 10.0, dies: 0.022, ..Rules::default() };
        let soils = [Soil::default()];
        let mut world = inputs(1, w.clone());
        (world.rules, world.keep_from) = (truth, 0);
        let site = site(&truth, &w, &soils[0]);
        let mut c = Cell::new(&site);
        let green: Vec<f64> = w.iter().map(|d| (c.grow(&truth, d, truth.warmth(d), &site), c.green).1).collect();
        let looks = |every: usize| {
            let ndvi = |g: f64| ((1.0 - (-FADE * LEAF * g).exp() + 0.168) / 1.24) as f32;
            let mut i = inputs(1, w.clone());
            i.passes = (0..730).step_by(every).map(|d| (d, vec![ndvi(green[d])])).collect();
            i
        };
        let off = |mut i: Inputs, r: Rules| {
            i.rules = r;
            let m = run(&i).misses;
            m.iter().map(|m| m.off).sum::<f64>() / m.len() as f64
        };
        let fitted = fit(&mut looks(10), &soils, &w);
        assert!(off(looks(10), fitted) < 0.5 * off(looks(10), Rules::default()), "{fitted:?}");
        assert_eq!(fit(&mut looks(100), &soils, &w), Rules::default(), "too few passes to go by");
    }

    #[test]
    fn greener_ground_holds_more() {
        assert!(green_seen(0.1) < 1.0);
        assert!((1000.0..1600.0).contains(&green_seen(0.5)), "{}", green_seen(0.5));
        assert!((2800.0..4000.0).contains(&green_seen(0.8)), "{}", green_seen(0.8));
    }
}
