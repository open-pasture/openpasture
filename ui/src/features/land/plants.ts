// What the 3D view plants, as numbers for the graphics card: the crowns' shapes, the trees in squares
// of ground, and the grass of a day. Drawn by scene.ts.

import type { LandLayer, LandTree } from "../../api/land";
import { valueAt } from "./cells";

// ---- a tree's shape --------------------------------------------------------

// A vertex: a place, a corner (or the way round a limb), then size, a random number and what it is.
export const TREE_VERTEX = 8;
export const LEAVES = 0, TRUNK = 1, LIMB = 2;
export interface Mesh { vertices: Float32Array; indices: Uint16Array }

// Same numbers every time: a tree must not change shape between visits.
export function random(seed: number): () => number {
  let s = seed >>> 0 || 1;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  };
}

// A crown of `tufts` of leaves, each a square that turns to the eye, spread through a ball of radius 1,
// on a trunk with `limbs` limbs. Fewer tufts are wider ones: they fill the same crown.
export function crown(tufts: number, limbs: number): Mesh {
  const r = random(tufts * 31 + limbs), v: number[] = [], ix: number[] = [];
  const size = Math.min(1.9 / Math.sqrt(tufts) + 0.12, 0.8);
  for (let i = 0; i < tufts; i++) {
    // Evenly round the ball, most of them near its skin.
    const z = 1 - (2 * (i + 0.5)) / tufts, a = i * 2.399963 + r() * 0.6, out = (1 - size * 0.55) * (0.55 + 0.45 * Math.sqrt(r()));
    const flat = Math.sqrt(1 - z * z) * out, h = r(), s = size * (0.8 + 0.4 * r()), at = v.length / TREE_VERTEX;
    for (const [x, y] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) v.push(Math.cos(a) * flat, Math.sin(a) * flat, z * out, x, y, s, h, LEAVES);
    ix.push(at, at + 1, at + 2, at, at + 2, at + 3);
  }
  const SIDES = limbs ? 6 : 3;
  const tube = (from: [number, number, number, number, number], to: [number, number, number, number, number]) => {
    const at = v.length / TREE_VERTEX;
    for (let i = 0; i < SIDES; i++) {
      const a = (i / SIDES) * 2 * Math.PI;
      for (const [x, y, z, s, kind] of [from, to]) v.push(x, y, z, Math.cos(a), Math.sin(a), s, 0.5, kind);
      const n = ((i + 1) % SIDES) * 2;
      ix.push(at + i * 2, at + i * 2 + 1, at + n, at + n, at + i * 2 + 1, at + n + 1);
    }
  };
  tube([0, 0, 0, 1, TRUNK], [0, 0, 0.6, 0.55, TRUNK]);
  for (let i = 0; i < limbs; i++) {
    const a = i * 2.399963, up = 0.28 + 0.3 * (i / limbs), z = -0.35 + 1.1 * (i / limbs), flat = 0.75 * Math.sqrt(Math.max(1 - z * z, 0));
    tube([0, 0, up, 0.5, TRUNK], [Math.cos(a) * flat, Math.sin(a) * flat, z * 0.8, 0.12, LIMB]);
  }
  return { vertices: new Float32Array(v), indices: new Uint16Array(ix) };
}

// ---- the trees -------------------------------------------------------------

// East, south, ground, height, crown radius, a random number, evergreen.
export const TREE = 7;
export const PLOT_M = 80;
// A square of ground and its trees: the first in the list, and how many.
export interface Plot { x: number; y: number; z: number; first: number; count: number }

export function plots(trees: LandTree[], ground: (x: number, y: number) => number): { list: Plot[]; data: Float32Array; order: number[] } {
  const of = ([x, y]: LandTree) => Math.floor(y / PLOT_M) * 4096 + Math.floor(x / PLOT_M);
  const order = trees.map((_, i) => i).sort((a, b) => of(trees[a]) - of(trees[b]) || a - b);
  const data = new Float32Array(trees.length * TREE), list: Plot[] = [];
  let now = -1;
  order.forEach((i, n) => {
    const t = trees[i], key = of(t), z = ground(t[0], t[1]);
    if (key !== now) {
      now = key;
      list.push({ x: ((key % 4096) + 0.5) * PLOT_M, y: (Math.floor(key / 4096) + 0.5) * PLOT_M, z, first: n, count: 0 });
    }
    list[list.length - 1].count++;
    data.set([t[0], t[1], z, t[2], t[3], random(i + 1)(), t[4]], n * TREE);
  });
  return { list, data, order };
}

// How full of leaves a tree is, by how green its ground is beside its greenest: bare hardwoods over winter
// grass are still up to 0.72 as green as in June (past that the server calls them evergreen).
export function inLeaf(share: number | null | undefined): number | undefined {
  if (share === null || share === undefined) return undefined;
  const t = Math.min(Math.max((share - 0.72) / (0.92 - 0.72), 0), 1);
  return t * t * (3 - 2 * t);
}

// Each tree's leaves on a day, in `order`. One no satellite pass saw lately is as the others are.
export function leafing(trees: LandTree[], order: number[], leaves: LandLayer | undefined, width_m: number, height_m: number): Float32Array {
  const [w, s, e, n] = leaves?.bbox ?? [0, 0, 1, 1];
  const seen = order.map((i) => {
    const [x, y, , , evergreen] = trees[i];
    if (evergreen) return 1;
    return leaves && inLeaf(valueAt(leaves, w + (x / width_m) * (e - w), n - (y / height_m) * (n - s)));
  });
  const known = seen.filter((v, k) => v !== undefined && !trees[order[k]][4]) as number[];
  const usual = known.length ? known.reduce((a, b) => a + b, 0) / known.length : 1;
  return Float32Array.from(seen, (v) => v ?? usual);
}

// ---- the grass -------------------------------------------------------------

// Steps of a centimetre.
const PER_CM = 2;
type RGB = [number, number, number];
export const SOIL: RGB = [0.37, 0.3, 0.21], GREEN: RGB = [0.33, 0.45, 0.15], STRAW: RGB = [0.72, 0.61, 0.4];
// Under about this much the ground shows through, kg/ha.
const COVERS = 700;

export interface Sward {
  nx: number; ny: number;
  known: Uint8Array;
  // Height (half centimetres), green share and whether anything is known, all nothing where it isn't:
  // what the card blends between cells over the last is right up to the edge.
  cells: Uint8Array;
  // Its colour from afar, clear off the farm.
  tint: Uint8ClampedArray<ArrayBuffer>;
}

export function sward(grass: LandLayer, green: LandLayer, kg_ha_per_cm: number): Sward {
  const { nx, ny } = grass;
  const cells = new Uint8Array(nx * ny * 4), tint = new Uint8ClampedArray(nx * ny * 4), known = new Uint8Array(nx * ny);
  grass.values.forEach((kg, i) => {
    if (kg === null) return;
    const share = green.values[i] ?? 0, cover = 1 - Math.exp(-kg / COVERS);
    known[i] = 1;
    cells.set([Math.min(Math.round((kg / kg_ha_per_cm) * PER_CM), 255), Math.round(share * 255), 255, 255], i * 4);
    tint.set([0, 1, 2].map((c) => 255 * (SOIL[c] * (1 - cover) + cover * (GREEN[c] * share + STRAW[c] * (1 - share)))), i * 4);
    tint[i * 4 + 3] = 255;
  });
  return { nx, ny, known, cells, tint };
}

// The cell of open grass nearest a place on the grid (in cells), with grass all round it to stand in.
export function openNear(s: Sward, x: number, y: number): [number, number] | undefined {
  let best: [number, number] | undefined, d = Infinity;
  for (let j = 2; j < s.ny - 2; j++)
    for (let i = 2; i < s.nx - 2; i++) {
      const far = (i + 0.5 - x) ** 2 + (j + 0.5 - y) ** 2;
      if (far >= d) continue;
      let open = true;
      for (let b = -2; open && b <= 2; b++) for (let a = -2; open && a <= 2; a++) open = !!s.known[(j + b) * s.nx + i + a];
      if (open) (best = [i + 0.5, j + 0.5]), (d = far);
    }
  return best;
}
