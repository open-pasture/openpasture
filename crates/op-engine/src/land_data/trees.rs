//! The trees standing on the farm's ground: where each is, how tall, how wide.
//! Found once in a map of canopy height ([`super::sources::canopy`]); what the
//! satellite sees now says which are gone since and which keep their leaves.

use chrono::NaiveDate;
use op_core::{Ctx, time};
use serde_json::{Value, json};
use sqlx::Row;

use super::grid::Grid;
use super::sources::Canopy;
use super::{index_value, put_layers};

/// Lower than this is brush, or a slip of the map.
const LOWEST_M: f32 = 3.0;
/// A crown reaches this many times as far as its height says at most: with room, a tree grows that wide.
const SPREAD: f32 = 2.0;
/// Share of the ground it could reach that must be canopy no crown has yet, for another tree.
const ROOM: f32 = 0.4;
/// Trees kept at most. A big wooded farm gets fewer and wider ones.
const MAX_TREES: usize = 60_000;
/// Ground never greener than this in a year has no tree on it: paved, built on or dug up since the map.
const BARE: f32 = 0.35;
/// The winter months, when only evergreens are near their greenest, north of the equator; June to August south of it.
const WINTER: [&str; 3] = ["12", "01", "02"];
const WINTER_SOUTH: [&str; 3] = ["06", "07", "08"];
/// A winter this near the year's greenest is an evergreen's. Bare hardwoods over grass reach about 0.6.
const EVERGREEN: f32 = 0.72;
/// A cell's leaves are as the last pass that saw it showed them, this many days back at most.
const SEEN_DAYS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tree {
    /// Metres east of the grid's west edge, and south of its north edge.
    pub x: f32,
    pub y: f32,
    pub height: f32,
    /// Radius of its crown, m.
    pub crown: f32,
}

/// Width of a crown by the tree's height, m (Popescu and Wynne 2004, hardwoods of the US South-East).
fn crown_width(height: f32) -> f32 {
    3.1 + 0.00895 * height * height
}

/// Each tree of a canopy map: a top is the highest point within its own crown,
/// and the canopy around it is its crown. Canopy no top reaches gets trees of its own.
pub fn find(c: &Canopy, g: &Grid) -> Vec<Tree> {
    let mut apart = 0.0f32;
    loop {
        let trees = tops(c, g, apart);
        if trees.len() <= MAX_TREES {
            return trees;
        }
        // Halving the count takes trees about 1.4 times as far apart.
        apart = apart.max(6.0) * (trees.len() as f32 / MAX_TREES as f32).sqrt() * 1.1;
    }
}

fn tops(c: &Canopy, g: &Grid, apart: f32) -> Vec<Tree> {
    let (nx, ny) = (c.nx, c.ny);
    let raw = |x: usize, y: usize| f32::from(c.metres[y * nx + x]);
    // A little smoother: whole metres make plateaus.
    let soft: Vec<f32> = (0..nx * ny)
        .map(|i| {
            let (x, y) = (i % nx, i / nx);
            if c.metres[i] == 0 {
                return 0.0;
            }
            let (mut sum, mut n) = (0.0, 0.0);
            for (yy, xx) in (y.saturating_sub(1)..(y + 2).min(ny)).flat_map(|yy| (x.saturating_sub(1)..(x + 2).min(nx)).map(move |xx| (yy, xx))) {
                let w = if (xx, yy) == (x, y) { 2.0 } else { 1.0 };
                sum += w * raw(xx, yy);
                n += w;
            }
            sum / n
        })
        .collect();
    let m = c.cell_m as f32;
    let around = |x: usize, y: usize, r: f32| {
        let k = (r / m).ceil() as usize;
        let (x0, x1, y0, y1) = (x.saturating_sub(k), (x + k + 1).min(nx), y.saturating_sub(k), (y + k + 1).min(ny));
        (y0..y1).flat_map(move |yy| (x0..x1).map(move |xx| (yy * nx + xx, (xx as f32 - x as f32).hypot(yy as f32 - y as f32) * m))).filter(move |p| p.1 <= r)
    };
    let canopy = |j: usize| raw(j % nx, j / nx) >= LOWEST_M / 2.0;
    let reach = |h: f32| (crown_width(h) / 2.0).max(apart / 2.0);
    let mut high: Vec<usize> = (0..nx * ny).filter(|i| soft[*i] >= LOWEST_M).collect();
    high.sort_by(|a, b| soft[*b].total_cmp(&soft[*a]).then(a.cmp(b)));
    // Each bit of canopy belongs to the crown it is deepest in: how deep, and whose.
    let mut owner = vec![(SPREAD, u32::MAX); nx * ny];
    let mut found: Vec<(usize, f32)> = Vec::new();
    let claim = |found: &mut Vec<(usize, f32)>, owner: &mut Vec<(f32, u32)>, i: usize, r: f32| {
        for (j, d) in around(i % nx, i / nx, r * SPREAD) {
            if canopy(j) && d / r < owner[j].0 {
                owner[j] = (d / r, found.len() as u32);
            }
        }
        found.push((i, r));
    };
    for i in high.iter().copied() {
        let (h, r) = (soft[i], reach(soft[i]));
        // Of two as high, the first.
        if around(i % nx, i / nx, r).all(|(j, _)| soft[j] < h || (soft[j] == h && j >= i)) {
            claim(&mut found, &mut owner, i, r);
        }
    }
    // Inside a wood the map is too smooth to show every top: the canopy left over holds more trees.
    for i in high {
        if owner[i].1 != u32::MAX {
            continue;
        }
        // As wide as the trees around it: between two tops the map dips, the trees don't.
        let r = reach(around(i % nx, i / nx, reach(soft[i]) * SPREAD).map(|(j, _)| soft[j]).fold(0.0, f32::max));
        let free = around(i % nx, i / nx, r * SPREAD).filter(|(j, _)| canopy(*j) && owner[*j].1 == u32::MAX).count();
        // A thin ring is the rim of a wide crown, no tree of its own.
        if free as f32 * m * m > ROOM * std::f32::consts::PI * (r * SPREAD).powi(2) {
            claim(&mut found, &mut owner, i, r);
        }
    }
    let mut area = vec![0.0f32; found.len()];
    for (_, k) in owner.iter().filter(|o| o.1 != u32::MAX) {
        area[*k as usize] += m * m;
    }
    found
        .iter()
        .zip(area)
        .filter_map(|((i, r), a)| {
            let [x, y] = c.place(i % nx, i / nx, g);
            let inside = x >= 0.0 && y >= 0.0 && x < (g.nx as f64 * g.cell_m) && y < (g.ny as f64 * g.cell_m);
            let height = soft[*i].max(raw(i % nx, i / nx));
            inside.then(|| Tree { x: x as f32, y: y as f32, height, crown: (a / std::f32::consts::PI).sqrt().clamp(r * 0.6, r * SPREAD) })
        })
        .collect()
}

pub(super) async fn store(ctx: &Ctx, trees: &[Tree]) -> anyhow::Result<()> {
    let data = trees.iter().flat_map(|t| [t.x, t.y, t.height, t.crown]).flat_map(f32::to_le_bytes).collect();
    put_layers(ctx, vec![("trees", data, json!({ "unit": "m: east, south, height, crown radius" }))]).await
}

async fn load(ctx: &Ctx) -> anyhow::Result<Option<Vec<Tree>>> {
    let data: Option<Vec<u8>> = sqlx::query_scalar("SELECT data FROM land_layers WHERE name = 'trees'").fetch_optional(ctx.db()).await?;
    Ok(data.map(|d| {
        let v: Vec<f32> = d.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        v.chunks_exact(4).map(|t| Tree { x: t[0], y: t[1], height: t[2], crown: t[3] }).collect()
    }))
}

/// A year of satellite passes up to a day, as they bear on trees.
struct Year {
    /// Each cell's greenest; NaN where no pass saw plants or soil.
    peak: Vec<f32>,
    /// Its middle greenness in winter; NaN when no winter pass saw it.
    winter: Vec<f32>,
    /// Its greenness at the last pass that saw it.
    now: Vec<f32>,
}

async fn year(ctx: &Ctx, g: &Grid, to: NaiveDate) -> anyhow::Result<Year> {
    let rows = sqlx::query("SELECT date, ndvi FROM land_scenes WHERE ndvi IS NOT NULL AND date > ? AND date <= ? ORDER BY date DESC")
        .bind((to - chrono::Duration::days(365)).to_string())
        .bind(to.to_string())
        .fetch_all(ctx.db())
        .await?;
    let recent = (to - chrono::Duration::days(SEEN_DAYS)).to_string();
    let mut passes: Vec<(String, Vec<u8>)> = Vec::with_capacity(rows.len());
    for r in rows {
        let (date, data): (String, Vec<u8>) = (r.try_get("date")?, r.try_get("ndvi")?);
        anyhow::ensure!(data.len() == g.len(), "satellite pass {date} has {} values for {} cells", data.len(), g.len());
        passes.push((date, data));
    }
    let months = if g.north > 0.0 { WINTER } else { WINTER_SOUTH };
    let len = g.len();
    Ok(tokio::task::spawn_blocking(move || {
        let mut y = Year { peak: vec![f32::NAN; len], winter: vec![f32::NAN; len], now: vec![f32::NAN; len] };
        let mut cold = Vec::new();
        for c in 0..len {
            cold.clear();
            for (date, data) in &passes {
                let v = index_value(data[c]);
                if v.is_nan() {
                    continue;
                }
                y.peak[c] = y.peak[c].max(v);
                if y.now[c].is_nan() && *date > recent {
                    y.now[c] = v;
                }
                if months.contains(&&date[5..7]) {
                    cold.push(v);
                }
            }
            if !cold.is_empty() {
                cold.sort_by(f32::total_cmp);
                y.winter[c] = cold[cold.len() / 2];
            }
        }
        y
    })
    .await?)
}

/// The trees standing now: `[metres east, metres south, height m, crown radius m, evergreen 0 or 1]`
/// each, from the grid's north-west corner. `None` before they are imported.
pub(super) async fn standing(ctx: &Ctx, g: &Grid) -> anyhow::Result<Option<Value>> {
    let Some(trees) = load(ctx).await? else { return Ok(None) };
    let y = year(ctx, g, time::now().date_naive()).await?;
    let tenth = |v: f32| crate::calc::round(f64::from(v), 1);
    let rows: Vec<Value> = trees
        .iter()
        .filter_map(|t| {
            let cell = ((t.y / g.cell_m as f32) as usize).min(g.ny - 1) * g.nx + ((t.x / g.cell_m as f32) as usize).min(g.nx - 1);
            if y.peak[cell] < BARE {
                return None;
            }
            let evergreen = y.winter[cell] >= EVERGREEN * y.peak[cell];
            Some(json!([tenth(t.x), tenth(t.y), tenth(t.height), tenth(t.crown), u8::from(evergreen)]))
        })
        .collect();
    Ok(Some(json!({ "bbox": g.bbox(), "width_m": g.nx as f64 * g.cell_m, "height_m": g.ny as f64 * g.cell_m, "trees": rows })))
}

/// How green each cell is on a day beside its greenest in the year before: 1 in
/// full leaf, about a half for bare hardwoods, NaN when no pass saw it lately.
pub(super) async fn leaves(ctx: &Ctx, g: &Grid, date: NaiveDate) -> anyhow::Result<Vec<f32>> {
    let y = year(ctx, g, date).await?;
    Ok(y.now.iter().zip(&y.peak).map(|(now, peak)| if *peak > 0.0 { (now / peak).clamp(0.0, 1.0) } else { f32::NAN }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A canopy of 1 m pixels over the whole of a 1 km grid at the equator, where web map metres are ground metres.
    fn canopy(trees: &[(f64, f64, f32, f64)]) -> (Canopy, Grid) {
        const M: f64 = 1.0 / 111_319.490_793;
        let g = Grid { west: 0.0, north: 300.0 * M, dlon: 10.0 * M, dlat: 10.0 * M, cell_m: 10.0, nx: 30, ny: 30 };
        let mut c = Canopy::empty(&g, 1.0);
        for i in 0..c.nx * c.ny {
            let [x, y] = c.place(i % c.nx, i / c.nx, &g);
            for (tx, ty, h, r) in trees {
                let d = (x - tx).hypot(y - ty) / r;
                if d < 1.0 {
                    c.metres[i] = c.metres[i].max((h * (1.0 - 0.5 * d * d) as f32).round() as u8);
                }
            }
        }
        (c, g)
    }

    #[test]
    fn finds_each_tree_where_it_stands_as_tall_and_wide_as_it_is() {
        let real = [(50.0, 60.0, 20.0, 5.0), (62.0, 60.0, 16.0, 5.0), (200.0, 240.0, 9.0, 3.0), (120.0, 120.0, 2.0, 2.0)];
        let (c, g) = canopy(&real);
        let mut found = find(&c, &g);
        found.sort_by(|a, b| b.height.total_cmp(&a.height));
        assert_eq!(found.len(), 3, "the brush is no tree: {found:?}");
        for (f, r) in found.iter().zip(&real) {
            assert!((f64::from(f.x) - r.0).abs() < 1.5 && (f64::from(f.y) - r.1).abs() < 1.5, "{f:?} for {r:?}");
            assert!((f.height - r.2).abs() <= 1.0, "{f:?} for {r:?}");
            assert!((f64::from(f.crown) - r.3).abs() < 1.5, "{f:?} for {r:?}");
        }
    }

    #[test]
    fn a_wood_is_covered_by_its_crowns() {
        let wood: Vec<_> = (0..400).map(|i| (20.0 + f64::from(i % 20) * 7.0, 20.0 + f64::from(i / 20) * 7.0, 18.0 + (i * 7 % 5) as f32, 4.5)).collect();
        let (c, g) = canopy(&wood);
        let found = find(&c, &g);
        let crowns: f32 = found.iter().map(|t| std::f32::consts::PI * t.crown * t.crown).sum();
        assert!((200..=500).contains(&found.len()), "{}", found.len());
        assert!((0.75..1.3).contains(&(crowns / (140.0 * 140.0))), "{crowns}");
    }

    #[test]
    fn too_many_trees_become_fewer_and_wider() {
        let wood: Vec<_> = (0..400).map(|i| (20.0 + f64::from(i % 20) * 7.0, 20.0 + f64::from(i / 20) * 7.0, 18.0, 4.5)).collect();
        let (c, g) = canopy(&wood);
        let (all, fewer) = (tops(&c, &g, 0.0), tops(&c, &g, 20.0));
        assert!(fewer.len() * 3 < all.len() && !fewer.is_empty());
        let widest = |t: &[Tree]| t.iter().map(|t| t.crown).fold(0.0, f32::max);
        assert!(widest(&fewer) > widest(&all));
    }
}
