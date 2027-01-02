// The farm's imported heights as terrain tiles for the 3D map. The map asks for square tiles of
// the whole world; these are cut from the one grid the server holds, so no outside service is asked.

import type { LandLayer } from "../../api/land";

export const TILE = 256;
// Past the grid the ground runs on from its edge and levels out over this far, so the farm doesn't
// stand on a cliff.
const LEVEL_OUT_M = 2000;
export const M_PER_DEG = 111_320;

export type Heights = (lon: number, lat: number) => number;

// Unknown cells take the nearest known height (null when none is known).
function filled(l: LandLayer): Float64Array | null {
  const z = Float64Array.from(l.values, (v) => v ?? NaN);
  let edge: number[] = [];
  z.forEach((v, i) => { if (!Number.isNaN(v)) edge.push(i); });
  if (!edge.length) return null;
  if (edge.length === z.length) return z;
  while (edge.length) {
    const next: number[] = [];
    for (const i of edge) {
      const x = i % l.nx;
      for (const j of [x > 0 ? i - 1 : -1, x < l.nx - 1 ? i + 1 : -1, i - l.nx, i + l.nx])
        if (j >= 0 && j < z.length && Number.isNaN(z[j])) {
          z[j] = z[i];
          next.push(j);
        }
    }
    edge = next;
  }
  return z;
}

// Height in metres anywhere: between cell centres inside the grid, level far from it.
export function heights(l: LandLayer): Heights | null {
  const z = filled(l);
  if (!z) return null;
  const { nx, ny, bbox: [w, s, e, n] } = l;
  let sum = 0, count = 0;
  for (let y = 0; y < ny; y++) for (let x = 0; x < nx; x++) if (x === 0 || y === 0 || x === nx - 1 || y === ny - 1) (sum += z[y * nx + x]), count++;
  const level = sum / count;
  const mx = M_PER_DEG * Math.cos(((s + n) / 2) * (Math.PI / 180));
  return (lon, lat) => {
    const fx = Math.min(Math.max(((lon - w) / (e - w)) * nx - 0.5, 0), nx - 1);
    const fy = Math.min(Math.max(((n - lat) / (n - s)) * ny - 0.5, 0), ny - 1);
    const x0 = Math.floor(fx), y0 = Math.floor(fy);
    const x1 = Math.min(x0 + 1, nx - 1), y1 = Math.min(y0 + 1, ny - 1);
    const tx = fx - x0, ty = fy - y0;
    const top = z[y0 * nx + x0] * (1 - tx) + z[y0 * nx + x1] * tx;
    const bottom = z[y1 * nx + x0] * (1 - tx) + z[y1 * nx + x1] * tx;
    const h = top * (1 - ty) + bottom * ty;
    const off = Math.hypot(Math.max(w - lon, lon - e, 0) * mx, Math.max(s - lat, lat - n, 0) * M_PER_DEG);
    if (off === 0) return h;
    const t = Math.min(off / LEVEL_OUT_M, 1);
    return h + (level - h) * t * t * (3 - 2 * t);
  };
}

export const tileLon = (x: number, z: number) => (x / 2 ** z) * 360 - 180;
export const tileLat = (y: number, z: number) => (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / 2 ** z))) * 180) / Math.PI;

// One map tile as "terrarium" pixels: metres = red * 256 + green + blue / 256 - 32768.
export function demTile(h: Heights, z: number, x: number, y: number): Uint8ClampedArray<ArrayBuffer> {
  const px = new Uint8ClampedArray(TILE * TILE * 4);
  const lons = Array.from({ length: TILE }, (_, i) => tileLon(x + (i + 0.5) / TILE, z));
  for (let j = 0; j < TILE; j++) {
    const lat = tileLat(y + (j + 0.5) / TILE, z);
    for (let i = 0; i < TILE; i++) {
      const v = Math.round((h(lons[i], lat) + 32768) * 256);
      const o = (j * TILE + i) * 4;
      px[o] = v >> 16;
      px[o + 1] = (v >> 8) & 255;
      px[o + 2] = v & 255;
      px[o + 3] = 255;
    }
  }
  return px;
}
