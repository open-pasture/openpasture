//! Slope, aspect and wetness from an elevation grid. Pure functions; row 0 is north.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub struct Terrain {
    /// Percent: 100 is 45 degrees.
    pub slope: Vec<f32>,
    /// The compass direction the ground faces (downhill), degrees from north.
    /// NaN on flat ground.
    pub aspect: Vec<f32>,
    /// Topographic wetness index, `ln(uphill area per metre / slope)`: higher
    /// where more ground drains through a flatter place. From the terrain
    /// alone; it knows nothing of soil, springs or rain.
    pub wetness: Vec<f32>,
}

/// Flatter than this (percent) has no aspect.
pub const FLAT_PCT: f32 = 2.0;
/// Floor on slope in the wetness index, so flat ground stays finite.
const MIN_SLOPE: f64 = 0.001;
/// Rise per cell given to filled hollows so water still finds a way out.
const FILL_STEP: f64 = 1e-4;

pub fn terrain(z: &[f32], nx: usize, ny: usize, cell_m: f64) -> Terrain {
    let mut slope = vec![f32::NAN; z.len()];
    let mut aspect = vec![f32::NAN; z.len()];
    for y in 0..ny {
        for x in 0..nx {
            let i = y * nx + x;
            if z[i].is_nan() {
                continue;
            }
            // Horn's method. A neighbour off the grid or unknown counts as this cell.
            let at = |dx: i64, dy: i64| {
                let (cx, cy) = (x as i64 + dx, y as i64 + dy);
                let v = if cx < 0 || cy < 0 || cx >= nx as i64 || cy >= ny as i64 { z[i] } else { z[cy as usize * nx + cx as usize] };
                f64::from(if v.is_nan() { z[i] } else { v })
            };
            let east = ((at(1, -1) + 2.0 * at(1, 0) + at(1, 1)) - (at(-1, -1) + 2.0 * at(-1, 0) + at(-1, 1))) / (8.0 * cell_m);
            let north = ((at(-1, -1) + 2.0 * at(0, -1) + at(1, -1)) - (at(-1, 1) + 2.0 * at(0, 1) + at(1, 1))) / (8.0 * cell_m);
            slope[i] = (east.hypot(north) * 100.0) as f32;
            if slope[i] >= FLAT_PCT {
                aspect[i] = ((-east).atan2(-north).to_degrees().rem_euclid(360.0)) as f32;
            }
        }
    }
    let wetness = wetness(z, &slope, nx, ny, cell_m);
    Terrain { slope, aspect, wetness }
}

/// A cell waiting in the flood, lowest first.
#[derive(PartialEq)]
struct Open(f64, usize);
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then_with(|| o.1.cmp(&self.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn neighbours(i: usize, nx: usize, ny: usize) -> impl Iterator<Item = (usize, f64)> {
    let (x, y) = ((i % nx) as i64, (i / nx) as i64);
    (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (dx, dy))).filter(|d| *d != (0, 0)).filter_map(move |(dx, dy)| {
        let (cx, cy) = (x + dx, y + dy);
        (cx >= 0 && cy >= 0 && cx < nx as i64 && cy < ny as i64)
            .then(|| (cy as usize * nx + cx as usize, if dx != 0 && dy != 0 { std::f64::consts::SQRT_2 } else { 1.0 }))
    })
}

fn wetness(z: &[f32], slope: &[f32], nx: usize, ny: usize, cell_m: f64) -> Vec<f32> {
    // Fill hollows from the edges inward (priority flood), so every cell drains
    // off the grid. An unknown cell is an edge too.
    let mut filled = vec![f64::NAN; z.len()];
    let mut order = Vec::with_capacity(z.len());
    let mut heap = BinaryHeap::new();
    for i in 0..z.len() {
        let (x, y) = (i % nx, i / nx);
        let edge = x == 0 || y == 0 || x + 1 == nx || y + 1 == ny || neighbours(i, nx, ny).any(|(j, _)| z[j].is_nan());
        if !z[i].is_nan() && edge {
            filled[i] = f64::from(z[i]);
            heap.push(Open(filled[i], i));
        }
    }
    while let Some(Open(level, i)) = heap.pop() {
        order.push(i);
        for (j, _) in neighbours(i, nx, ny) {
            if !z[j].is_nan() && filled[j].is_nan() {
                filled[j] = f64::from(z[j]).max(level + FILL_STEP);
                heap.push(Open(filled[j], j));
            }
        }
    }
    // Highest first, each cell passes its water to its steepest neighbour (D8).
    let mut cells = vec![1.0f64; z.len()];
    for &i in order.iter().rev() {
        let drop = |j: usize, d: f64| (filled[i] - filled[j]) / d;
        let down = neighbours(i, nx, ny).filter(|(j, d)| !filled[*j].is_nan() && drop(*j, *d) > 0.0);
        if let Some((to, _)) = down.max_by(|a, b| drop(a.0, a.1).total_cmp(&drop(b.0, b.1))) {
            cells[to] += cells[i];
        }
    }
    (0..z.len()).map(|i| if z[i].is_nan() { f32::NAN } else { (cells[i] * cell_m / (f64::from(slope[i]) / 100.0).max(MIN_SLOPE)).ln() as f32 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: usize, f: impl Fn(f32, f32) -> f32) -> Vec<f32> {
        (0..n * n).map(|i| f((i % n) as f32, (i / n) as f32)).collect()
    }

    #[test]
    fn a_plane_has_one_slope_and_faces_downhill() {
        // Rises 1 m per 10 m cell going north (row 0 is north): faces south.
        let t = terrain(&grid(9, |_, y| -y), 9, 9, 10.0);
        let mid = 4 * 9 + 4;
        assert!((t.slope[mid] - 10.0).abs() < 1e-3);
        assert!((t.aspect[mid] - 180.0).abs() < 1e-3);
        // Rises going west: faces east.
        let t = terrain(&grid(9, |x, _| -x), 9, 9, 10.0);
        assert!((t.aspect[mid] - 90.0).abs() < 1e-3);
        assert!(terrain(&grid(9, |_, _| 5.0), 9, 9, 10.0).aspect[mid].is_nan(), "flat ground faces nowhere");
    }

    #[test]
    fn a_valley_floor_is_wetter_than_its_sides() {
        // A V along the middle column, falling south.
        let n = 21;
        let t = terrain(&grid(n, |x, y| (x - 10.0).abs() - 0.2 * y), n, n, 10.0);
        let row = 15 * n;
        assert!(t.wetness[row + 10] > t.wetness[row + 4] + 2.0);
        assert!(t.wetness[row + 10] > t.wetness[5 * n + 10], "and wetter further down");
    }

    #[test]
    fn a_hollow_drains_and_unknown_ground_stays_unknown() {
        let n = 15;
        let mut z = grid(n, |x, y| 10.0 - y * 0.1 - if (x - 7.0).hypot(y - 7.0) < 3.0 { 2.0 } else { 0.0 });
        z[3] = f32::NAN;
        let t = terrain(&z, n, n, 10.0);
        assert!(t.slope[3].is_nan() && t.wetness[3].is_nan());
        assert_eq!(t.wetness.iter().filter(|v| v.is_finite()).count(), n * n - 1);
    }
}
