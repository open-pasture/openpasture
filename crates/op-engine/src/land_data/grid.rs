//! The farm's land grid: square cells over the farm boundary and a margin.
//! Its edges are lines of longitude and latitude (op-geo's projection is linear
//! in both), so a service asked for the grid's bbox at `nx` by `ny` pixels
//! answers with exactly one value per cell.

use op_geo::projection::Projection;
use op_geo::{LonLat, Polygon};
use serde::Serialize;

/// Ground imported past the boundary: water runs in from uphill of the fence.
pub const MARGIN_M: f64 = 500.0;
/// A changed boundary keeps the grid while at least this much margin is left.
pub const KEEP_MARGIN_M: f64 = 250.0;
/// Cell sizes, finest first: the first that fits [`MAX_CELLS`]. 10 m is the
/// satellite's own resolution, and about what a collar's fix can tell apart.
const CELL_SIZES_M: [f64; 3] = [10.0, 20.0, 30.0];
pub const MAX_CELLS: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Grid {
    pub west: f64,
    pub north: f64,
    pub dlon: f64,
    pub dlat: f64,
    pub cell_m: f64,
    pub nx: usize,
    pub ny: usize,
}

impl Grid {
    /// The grid over `boundary` and [`MARGIN_M`] around it; `Err` says why there is none.
    pub fn covering(boundary: &Polygon) -> Result<Grid, String> {
        let [w, s, e, n] = boundary.bbox().ok_or("The farm boundary has no usable shape.")?;
        let proj = Projection::new([(w + e) / 2.0, (s + n) / 2.0]);
        let [half_x, half_y] = proj.forward([e, n]);
        let (width, height) = (2.0 * (half_x + MARGIN_M), 2.0 * (half_y + MARGIN_M));
        for cell_m in CELL_SIZES_M {
            let (nx, ny) = ((width / cell_m).ceil(), (height / cell_m).ceil());
            if nx * ny <= MAX_CELLS as f64 {
                let [west, north] = proj.offset(-nx * cell_m / 2.0, ny * cell_m / 2.0);
                let [east, south] = proj.offset(nx * cell_m / 2.0, -ny * cell_m / 2.0);
                return Ok(Grid { west, north, dlon: (east - west) / nx, dlat: (north - south) / ny, cell_m, nx: nx as usize, ny: ny as usize });
            }
        }
        Err("The farm boundary is too large to import land data for.".into())
    }

    pub fn len(&self) -> usize {
        self.nx * self.ny
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `[west, south, east, north]`.
    pub fn bbox(&self) -> [f64; 4] {
        [self.west, self.north - self.dlat * self.ny as f64, self.west + self.dlon * self.nx as f64, self.north]
    }

    /// Whether `boundary` lies inside with `margin_m` to spare on every side.
    pub fn covers(&self, boundary: &Polygon, margin_m: f64) -> bool {
        let Some([w, s, e, n]) = boundary.bbox() else { return false };
        let [gw, gs, ge, gn] = self.bbox();
        let (mx, my) = (margin_m / self.cell_m * self.dlon, margin_m / self.cell_m * self.dlat);
        w - mx >= gw && s - my >= gs && e + mx <= ge && n + my <= gn
    }

    /// The cell holding a point, if the grid does.
    pub fn cell_at(&self, p: LonLat) -> Option<usize> {
        let (x, y) = ((p[0] - self.west) / self.dlon, (self.north - p[1]) / self.dlat);
        (x >= 0.0 && y >= 0.0 && x < self.nx as f64 && y < self.ny as f64).then(|| y as usize * self.nx + x as usize)
    }

    /// Cells whose centre is inside `rings` by the even-odd rule: outer rings
    /// and holes, of one polygon or several that don't overlap.
    pub fn cells_in(&self, rings: &[Vec<LonLat>]) -> Vec<usize> {
        let lats = || rings.iter().flatten().map(|p| p[1]);
        let (lo, hi) = (lats().fold(f64::INFINITY, f64::min), lats().fold(f64::NEG_INFINITY, f64::max));
        if lo > hi {
            return vec![];
        }
        let row = |lat: f64| ((self.north - lat) / self.dlat).clamp(0.0, self.ny as f64) as usize;
        let mut out = Vec::new();
        let mut cross: Vec<f64> = Vec::new();
        for y in row(hi)..(row(lo) + 1).min(self.ny) {
            let lat = self.north - (y as f64 + 0.5) * self.dlat;
            cross.clear();
            for ring in rings {
                for (i, a) in ring.iter().enumerate() {
                    let b = ring[(i + 1) % ring.len()];
                    if (a[1] > lat) != (b[1] > lat) {
                        cross.push(a[0] + (lat - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                    }
                }
            }
            cross.sort_by(f64::total_cmp);
            for span in cross.chunks_exact(2) {
                // Columns whose centre lies in [from, to).
                let col = |lon: f64| ((lon - self.west) / self.dlon - 0.5).ceil().clamp(0.0, self.nx as f64) as usize;
                out.extend((col(span[0])..col(span[1])).map(|x| y * self.nx + x));
            }
        }
        out
    }

    /// [`Grid::cells_in`] a polygon; the cell it lies in when it is smaller than one.
    pub fn cells_of(&self, p: &Polygon) -> Vec<usize> {
        let cells = self.cells_in(&p.coordinates);
        if cells.is_empty() { p.interior_point().and_then(|c| self.cell_at(c)).into_iter().collect() } else { cells }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(w: f64, s: f64, e: f64, n: f64) -> Vec<LonLat> {
        vec![[w, s], [e, s], [e, n], [w, n], [w, s]]
    }

    #[test]
    fn covers_the_boundary_and_its_margin_in_square_cells() {
        let farm = Polygon::from_ring(rect(-96.48, 38.585, -96.47, 38.595));
        let g = Grid::covering(&farm).unwrap();
        assert_eq!(g.cell_m, 10.0);
        assert!(g.covers(&farm, MARGIN_M - 1.0));
        assert!(!g.covers(&farm, MARGIN_M + 20.0));
        let mid = Projection::new([-96.475, 38.59]);
        let [x, y] = mid.forward([-96.475 + g.dlon, 38.59 + g.dlat]);
        assert!((x - 10.0).abs() < 1e-6 && (y - 10.0).abs() < 1e-6, "{x} {y}");
    }

    #[test]
    fn big_farms_get_coarser_cells_and_huge_ones_none() {
        let g = Grid::covering(&Polygon::from_ring(rect(-96.6, 38.5, -96.4, 38.65))).unwrap();
        assert_eq!(g.cell_m, 20.0);
        assert!(g.len() <= MAX_CELLS);
        assert!(Grid::covering(&Polygon::from_ring(rect(-98.0, 38.0, -96.0, 40.0))).is_err());
    }

    #[test]
    fn cells_in_a_polygon_leave_out_its_hole() {
        let g = Grid { west: 0.0, north: 0.01, dlon: 0.001, dlat: 0.001, cell_m: 111.0, nx: 10, ny: 10 };
        let outer = rect(0.002, 0.002, 0.008, 0.008);
        assert_eq!(g.cells_in(std::slice::from_ref(&outer)).len(), 36);
        let cells = g.cells_in(&[outer, rect(0.004, 0.004, 0.006, 0.006)]);
        assert_eq!(cells.len(), 32);
        assert!(!cells.contains(&g.cell_at([0.0045, 0.0045]).unwrap()));
        assert!(g.cells_in(&[rect(1.0, 1.0, 2.0, 2.0)]).is_empty(), "off the grid");
        assert_eq!(g.cells_of(&Polygon::from_ring(rect(0.0031, 0.0031, 0.0032, 0.0032))).len(), 1, "smaller than a cell");
    }
}
