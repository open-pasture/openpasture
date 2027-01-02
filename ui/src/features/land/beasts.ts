// The animals of the 3D view, as numbers for the graphics card: their shapes, and what coat and size
// each one has by what the farm wrote down about it. How they walk is in walk.ts.

import type { Sex, Species } from "../../api";

// ---- shape -----------------------------------------------------------------

// A vertex: its place (metres ahead, left and up from the ground under a grown animal), which way the
// skin faces, then the part that moves it, how far along that part it is, and what it is made of.
export const BEAST_VERTEX = 9;
export const BODY = 0, NECK = 1, LEG = 2, TAIL = 6;
export const COAT = 0, NOSE = 1, HOOF = 2, EYE = 3, STRAP = 4, BOX = 5, SWITCH = 6, HORN = 7;
export interface BeastMesh { vertices: Float32Array; indices: Uint16Array }

type V3 = [number, number, number];
// A ring of skin round a line: its middle, half its height and width, and how far along the part it is.
interface Ring { x: number; y?: number; z: number; h: number; w: number; at?: number }

// The joints the shader turns the parts round; the shapes below are drawn to them.
export const JOINTS = { neck: [0.58, 1.05], poll: [1.09, 1.28], fore: [0.5, 0.88], knee: 0.43, hind: [-0.6, 0.95], hock: 0.5 } as const;

// Everything from nose to hoof of a cow, and how a sheep and a goat differ from it.
interface Build { body: (r: Ring, i: number) => Ring; neck: (r: Ring, i: number) => Ring; leg: number; tail: number; horns: boolean }
const same = (r: Ring) => r;
const BUILDS: Record<Species, Build> = {
  cattle: { body: same, neck: same, leg: 1, tail: 1, horns: false },
  // Round with wool, on thin legs.
  sheep: { body: (r) => ({ ...r, h: r.h * 1.08, w: r.w * 1.28 }), neck: (r, i) => (i < 4 ? { ...r, h: r.h * 1.02, w: r.w * 1.3 } : { ...r, h: r.h * 0.9, w: r.w * (i > 7 ? 0.8 : 0.9) }), leg: 0.72, tail: 0.45, horns: false },
  goats: { body: (r) => ({ ...r, h: r.h * 0.88, w: r.w * 0.82, z: r.z + 0.03 }), neck: (r, i) => (i < 4 ? { ...r, h: r.h * 0.78, w: r.w * 0.82 } : { ...r, h: r.h * 0.92, w: r.w * (i > 7 ? 0.8 : 0.92) }), leg: 0.75, tail: 0.3, horns: true },
};

const TRUNK: Ring[] = [
  { x: -0.865, z: 1.07, h: 0.13, w: 0.12 }, { x: -0.835, z: 1.055, h: 0.225, w: 0.205 }, { x: -0.72, z: 1.03, h: 0.3, w: 0.265 }, { x: -0.55, z: 1.02, h: 0.328, w: 0.3 },
  { x: -0.3, z: 0.965, h: 0.375, w: 0.325 }, { x: 0, z: 0.93, h: 0.41, w: 0.345 }, { x: 0.28, z: 0.935, h: 0.405, w: 0.325 }, { x: 0.5, z: 0.945, h: 0.4, w: 0.29 },
  { x: 0.68, z: 0.925, h: 0.385, w: 0.235 }, { x: 0.82, z: 0.885, h: 0.3, w: 0.165 }, { x: 0.89, z: 0.85, h: 0.14, w: 0.08 },
];
const HEAD: Ring[] = [
  { x: 0.46, z: 1.05, h: 0.31, w: 0.19, at: 0 }, { x: 0.68, z: 1.075, h: 0.3, w: 0.165, at: 0.15 }, { x: 0.87, z: 1.14, h: 0.25, w: 0.138, at: 0.45 }, { x: 1.0, z: 1.215, h: 0.205, w: 0.125, at: 0.75 },
  { x: 1.09, z: 1.275, h: 0.175, w: 0.13, at: 0.92 }, { x: 1.17, z: 1.285, h: 0.166, w: 0.15, at: 1 }, { x: 1.27, z: 1.225, h: 0.148, w: 0.134, at: 1 }, { x: 1.365, z: 1.15, h: 0.124, w: 0.113, at: 1 },
  { x: 1.44, z: 1.09, h: 0.11, w: 0.108, at: 1 }, { x: 1.505, z: 1.04, h: 0.105, w: 0.117, at: 1 }, { x: 1.54, z: 1.012, h: 0.07, w: 0.085, at: 1 },
];
const FORE: Ring[] = [
  { x: 0.53, z: 1.02, h: 0.15, w: 0.08 }, { x: 0.52, z: 0.82, h: 0.155, w: 0.1 }, { x: 0.5, z: 0.64, h: 0.104, w: 0.078 }, { x: 0.5, z: 0.5, h: 0.07, w: 0.06 }, { x: 0.505, z: 0.43, h: 0.07, w: 0.064 },
  { x: 0.5, z: 0.34, h: 0.052, w: 0.047 }, { x: 0.5, z: 0.16, h: 0.049, w: 0.045 }, { x: 0.505, z: 0.1, h: 0.061, w: 0.055 }, { x: 0.52, z: 0.055, h: 0.062, w: 0.056 }, { x: 0.53, z: 0, h: 0.078, w: 0.065 },
];
const HIND: Ring[] = [
  { x: -0.59, z: 1.12, h: 0.22, w: 0.09 }, { x: -0.6, z: 0.92, h: 0.25, w: 0.13 }, { x: -0.6, z: 0.74, h: 0.195, w: 0.115 }, { x: -0.64, z: 0.6, h: 0.118, w: 0.078 }, { x: -0.69, z: 0.5, h: 0.082, w: 0.062 },
  { x: -0.685, z: 0.4, h: 0.06, w: 0.051 }, { x: -0.66, z: 0.17, h: 0.052, w: 0.047 }, { x: -0.655, z: 0.1, h: 0.063, w: 0.056 }, { x: -0.64, z: 0.055, h: 0.064, w: 0.057 }, { x: -0.63, z: 0, h: 0.079, w: 0.066 },
];
const TAIL_TOP = 1.235;
const TAILBONE: Ring[] = [
  { x: -0.8, z: TAIL_TOP, h: 0.05, w: 0.05, at: 0 }, { x: -0.865, z: 1.18, h: 0.036, w: 0.038, at: 0.08 }, { x: -0.892, z: 1.07, h: 0.024, w: 0.026, at: 0.2 }, { x: -0.9, z: 0.72, h: 0.02, w: 0.02, at: 0.65 },
  { x: -0.9, z: 0.58, h: 0.042, w: 0.04, at: 0.8 }, { x: -0.9, z: 0.38, h: 0.012, w: 0.012, at: 1 },
];

// More rings between the given ones, on a smooth curve through them.
function smoother(r: Ring[], by: number): Ring[] {
  if (by < 2) return r;
  const out: Ring[] = [];
  for (let i = 0; i < r.length - 1; i++)
    for (let k = 0; k < by; k++) {
      const t = k / by, [a, b, c, d] = [r[Math.max(i - 1, 0)], r[i], r[i + 1], r[Math.min(i + 2, r.length - 1)]];
      const mid = (f: (x: Ring) => number) => 0.5 * (2 * f(b) + (f(c) - f(a)) * t + (2 * f(a) - 5 * f(b) + 4 * f(c) - f(d)) * t * t + (3 * f(b) - f(a) - 3 * f(c) + f(d)) * t * t * t);
      out.push({ x: mid((v) => v.x), y: mid((v) => v.y ?? 0), z: mid((v) => v.z), h: Math.max(mid((v) => v.h), 0.008), w: Math.max(mid((v) => v.w), 0.008), at: Math.min(Math.max(mid((v) => v.at ?? 0), 0), 1) });
    }
  return [...out, r[r.length - 1]];
}

class Maker {
  v: number[] = [];
  ix: number[] = [];

  // Skin over rings, each square to the line through its neighbours, closed at both ends.
  skin(rings: Ring[], sides: number, part: number, made: (i: number) => number, square = 2) {
    const first = this.v.length / BEAST_VERTEX, pts: V3[] = [];
    rings.forEach((r, i) => {
      const a = rings[Math.max(i - 1, 0)], b = rings[Math.min(i + 1, rings.length - 1)];
      const n = Math.hypot(b.x - a.x, b.z - a.z) || 1, dx = (b.x - a.x) / n, dz = (b.z - a.z) / n;
      for (let k = 0; k < sides; k++) {
        const t = (k / sides) * 2 * Math.PI, c = Math.cos(t), s = Math.sin(t), e = 2 / square;
        const up = Math.sign(s) * Math.abs(s) ** e * r.h, out = Math.sign(c) * Math.abs(c) ** e * r.w;
        pts.push([r.x - dz * up, (r.y ?? 0) + out, r.z + dx * up]);
      }
    });
    const ends: V3[] = [rings[0], rings[rings.length - 1]].map((r) => [r.x, r.y ?? 0, r.z]);
    const all = [...pts, ...ends], ix: number[] = [], top = pts.length;
    for (let i = 0; i < rings.length - 1; i++)
      for (let k = 0; k < sides; k++) {
        const a = i * sides + k, b = i * sides + ((k + 1) % sides);
        ix.push(a, b, a + sides, b, b + sides, a + sides);
      }
    for (let k = 0; k < sides; k++) {
      const last = (rings.length - 1) * sides;
      ix.push(top, (k + 1) % sides, k, top + 1, last + k, last + ((k + 1) % sides));
    }
    this.add(all, ix, first, part, (i) => (i < top ? Math.floor(i / sides) : i === top ? 0 : rings.length - 1), (ring) => rings[ring].at ?? 0, made);
  }

  // A small egg: an eye, an ear, the collar's box.
  egg(at: V3, size: V3, part: number, along: number, made: number, sides = 6) {
    const rings = 4, pts: V3[] = [], ix: number[] = [], first = this.v.length / BEAST_VERTEX;
    for (let i = 0; i <= rings; i++)
      for (let k = 0; k < sides; k++) {
        const u = (i / rings) * Math.PI, t = (k / sides) * 2 * Math.PI, r = Math.max(Math.sin(u), 0.02);
        pts.push([at[0] + size[0] * r * Math.cos(t), at[1] + size[1] * r * Math.sin(t), at[2] + size[2] * Math.cos(u)]);
      }
    for (let i = 0; i < rings; i++)
      for (let k = 0; k < sides; k++) {
        const a = i * sides + k, b = i * sides + ((k + 1) % sides);
        ix.push(a, a + sides, b, b, a + sides, b + sides);
      }
    this.add(pts, ix, first, part, () => 0, () => along, () => made);
  }

  private add(pts: V3[], ix: number[], first: number, part: number, ringOf: (i: number) => number, along: (ring: number) => number, made: (ring: number) => number) {
    // Each corner faces the way the skin around it does.
    const n = pts.map((): V3 => [0, 0, 0]);
    for (let i = 0; i < ix.length; i += 3) {
      const [a, b, c] = [pts[ix[i]], pts[ix[i + 1]], pts[ix[i + 2]]], u = b.map((v, k) => v - a[k]), w = c.map((v, k) => v - a[k]);
      const f = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
      for (const k of [ix[i], ix[i + 1], ix[i + 2]]) for (const d of [0, 1, 2]) n[k][d] += f[d];
    }
    pts.forEach((p, i) => {
      const long = Math.hypot(...n[i]) || 1, ring = ringOf(i);
      this.v.push(...p, ...n[i].map((v) => v / long), part, along(ring), made(ring));
    });
    this.ix.push(...ix.map((i) => i + first));
  }
}

// One animal of a species. `fine` is for near by; plain keeps its outline.
export function beast(species: Species, fine: boolean): BeastMesh {
  const m = new Maker(), b = BUILDS[species], by = fine ? 2 : 1, sides = fine ? 16 : 7;
  m.skin(smoother(TRUNK.map(b.body), by), sides, BODY, () => COAT, 2.3);
  const head = HEAD.map(b.neck);
  m.skin(smoother(head, by), fine ? 14 : 6, NECK, (i) => (i >= (head.length - 2) * by - (fine ? 1 : 0) ? NOSE : COAT), 2.2);
  [FORE, HIND].forEach((rings, back) => {
    for (const side of [1, -1]) {
      const leg = smoother(rings.map((r) => ({ ...r, y: side * (r.z > 0.7 ? 0.18 : 0.17), h: r.h * b.leg, w: r.w * b.leg, at: 0 })), by);
      m.skin(leg, fine ? 10 : 5, LEG + back * 2 + (side > 0 ? 0 : 1), (i) => (leg[i].z < 0.06 ? HOOF : COAT), 2.1);
    }
  });
  const tail = TAILBONE.map((r) => ({ ...r, z: TAIL_TOP - (TAIL_TOP - r.z) * b.tail }));
  m.skin(smoother(tail, by), fine ? 7 : 4, TAIL, (i) => (tail.length - 2 <= i / by ? SWITCH : COAT));
  for (const side of [1, -1]) {
    m.egg([1.1, side * 0.215, 1.35], [0.04, 0.125, 0.062], NECK, 1, COAT, fine ? 8 : 4);
    if (fine) m.egg([1.225, side * 0.137, 1.315], [0.024, 0.016, 0.022], NECK, 1, EYE);
    if (b.horns) m.skin([{ x: 1.14, z: 1.44, h: 0.03, w: 0.028 }, { x: 1.06, z: 1.6, h: 0.024, w: 0.022 }, { x: 0.92, z: 1.68, h: 0.01, w: 0.01 }].map((r, i) => ({ ...r, y: side * (0.05 + i * 0.02), at: 1 })), fine ? 7 : 4, NECK, () => HORN);
  }
  // The collar: a strap round the neck and its box under it, as the rings there are tilted.
  const [p, q] = [head[2], head[3]], mid = { x: (p.x + q.x) / 2, z: (p.z + q.z) / 2, h: (p.h + q.h) / 2 + 0.014, w: (p.w + q.w) / 2 + 0.014 };
  const n = Math.hypot(q.x - p.x, q.z - p.z), along: V3 = [(q.x - p.x) / n, 0, (q.z - p.z) / n];
  m.skin([-0.032, 0.032].map((d) => ({ ...mid, x: mid.x + along[0] * d, z: mid.z + along[2] * d, at: 0.6 })), fine ? 14 : 6, NECK, () => STRAP, 2.2);
  m.egg([mid.x + along[2] * (mid.h + 0.02), 0, mid.z - along[0] * (mid.h + 0.02)], [0.062, 0.055, 0.045], NECK, 0.6, BOX, fine ? 8 : 4);
  return { vertices: new Float32Array(m.v), indices: new Uint16Array(m.ix) };
}

// ---- looks -----------------------------------------------------------------

type RGB = [number, number, number];
// Where a coat's second colour goes.
export const PLAIN = 0, WHITE_FACE = 1, PATCHES = 2, POINTS = 3, BELT = 4, BALDY = 5;
export interface Coat { main: RGB; other: RGB; how: number }

const BLACK: RGB = [0.125, 0.115, 0.11], RED: RGB = [0.31, 0.135, 0.07], WHITE: RGB = [0.82, 0.79, 0.73], CREAM: RGB = [0.76, 0.68, 0.54], GREY: RGB = [0.52, 0.51, 0.49];
const FAWN: RGB = [0.5, 0.32, 0.17], BROWN: RGB = [0.24, 0.14, 0.08], DARK: RGB = [0.15, 0.115, 0.095], WOOL: RGB = [0.76, 0.72, 0.63];
const coat = (main: RGB, how = PLAIN, other: RGB = WHITE): Coat => ({ main, other, how });
// The first that the breed's name has in it, so crosses read by what is named first here.
const BREEDS: Record<Species, [RegExp, Coat][]> = {
  cattle: [
    [/baldy|baldie/i, coat(BLACK, BALDY)], [/red angus|gelbvieh|limousin|santa gertrudis|beefmaster|red poll|devon|salers/i, coat(RED)], [/hereford/i, coat(RED, WHITE_FACE)],
    [/simmental|fleckvieh/i, coat([0.42, 0.2, 0.08], BALDY)], [/belt/i, coat(BLACK, BELT)], [/holstein|friesian/i, coat(BLACK, PATCHES)], [/longhorn|ayrshire|pinzgauer|corriente/i, coat(RED, PATCHES)],
    [/shorthorn/i, coat([0.4, 0.17, 0.11], PATCHES)], [/charolais|blonde/i, coat(CREAM)], [/white park/i, coat(WHITE, POINTS, BLACK)], [/brahman|nelore|chianina|piedmontese/i, coat(GREY, POINTS, [0.27, 0.26, 0.25])],
    [/jersey|guernsey/i, coat(FAWN, POINTS, DARK)], [/brown swiss/i, coat([0.4, 0.33, 0.26])], [/highland/i, coat([0.45, 0.22, 0.09])], [/angus|brangus|galloway|dexter|wagyu|maine/i, coat(BLACK)],
  ],
  sheep: [[/suffolk|hampshire|dorper|shropshire|oxford|black/i, coat(WOOL, POINTS, BLACK)], [/barbados|jacob/i, coat(BROWN, PATCHES)]],
  goats: [[/boer/i, coat(WHITE, BALDY, RED)], [/spanish|nubian/i, coat(BROWN, PATCHES)], [/kiko|saanen|angora|savanna/i, coat(WHITE)], [/alpine|lamancha|toggenburg/i, coat(BROWN, POINTS, DARK)]],
};
// A breed nobody wrote down gets the commonest coat.
const USUAL: Record<Species, Coat> = { cattle: coat(BLACK), sheep: coat(WOOL), goats: coat([0.6, 0.5, 0.38], POINTS, DARK) };
export const coatOf = (species: Species, breed?: string): Coat => (breed && BREEDS[species].find(([r]) => r.test(breed))?.[1]) || USUAL[species];

const GROWN: Record<Species, number> = { cattle: 1, sheep: 0.54, goats: 0.56 };
const MONTH_MS = 30.44 * 86_400_000;
// How big it stands beside a grown cow: by its age when its birthday is known, and its sex.
export function sizeOf(species: Species, sex?: Sex, born?: string, now = Date.now()): number {
  const months = born ? (now - Date.parse(born)) / MONTH_MS : NaN, full = species === "cattle" ? 24 : 12;
  const grown = months >= 0 ? 0.52 + 0.48 * (1 - (1 - Math.min(months / full, 1)) ** 2) : 1;
  return GROWN[species] * grown * (sex === "male" ? 1 + 0.1 * grown : 1);
}
