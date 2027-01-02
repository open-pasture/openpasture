// The farm's animals in the 3D view: each walks to where its collar says it is (walk.ts) in the coat
// its record says it has (beasts.ts). scene.ts draws them from the numbers made here.

import type { CollarState, LonLat, Species } from "../../api";
import type { Animals } from "../../map/animals";
import type { Standing } from "../../map/standing";
import { store } from "../../store";
import { coatOf, sizeOf, type Coat } from "./beasts";
import { roomy, Walker, type Spot } from "./walk";

// Metres between two grown cows at least.
const APART = 1.7;
type RGB = [number, number, number];
// map/base.ts C.
const GRASS: RGB = [0.62, 0.84, 0.38], WARN: RGB = [0.94, 0.58, 0.42], RED: RGB = [0.9, 0.28, 0.3], UNKNOWN: RGB = [0.51, 0.53, 0.45];
const TONE: Record<CollarState, RGB> = { inside: GRASS, warning: WARN, outside: RED, unknown: UNKNOWN };

export interface Look { species: Species; coat: Coat; size: number }

export type Records = Pick<ReturnType<typeof store.get>, "animals" | "collars" | "state">;

// What the farm's record says of the animal a collar is on.
function looks(records: () => Records): (collar: string) => Look {
  let of: unknown[] = [], known = new Map<string, Look>();
  return (collar) => {
    const s = records(), now = [s.animals, s.collars, s.state];
    if (now.some((v, i) => v !== of[i])) {
      of = now;
      known = new Map();
    }
    let l = known.get(collar);
    if (!l) {
      const c = s.collars.find((x) => x.id === collar), a = s.animals.find((x) => (c?.animal_id ? x.id === c.animal_id : x.collar_id === collar));
      const species = s.state?.herds.find((h) => h.id === (c?.herd_id ?? a?.herd_id))?.species ?? "cattle";
      known.set(collar, (l = { species, coat: coatOf(species, a?.breed), size: sizeOf(species, a?.sex, a?.born) }));
    }
    return l;
  };
}

// For each drawn: place, heading and size; stride, stepping, head down and a random number; the ground at
// its fore and hind feet; its coat's colour and how the second goes, the second and its collar's, and
// which ring is round it.
export const BEAST = 21;
// In its collar's colour when something is the matter, white when picked or pointed at.
export const RING = { none: 0, state: 1, picked: 2 } as const;

interface One { walker: Walker; look: Look; seed: number; state: CollarState; lag: boolean; focus: boolean; x: number; y: number; z: number }
export interface Seen { species: Species; fine: Float32Array; plain: Float32Array }

// A number of its own for each, always the same, 0 to 1.
export function seedOf(id: string): number {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619);
  return ((h ^ (h >>> 15)) >>> 0) / 2 ** 32;
}

export interface Place {
  spot(p: LonLat): Spot;
  lonLat(x: number, y: number): LonLat;
  ground(x: number, y: number): number;
  width: number; height: number;
}

export class Herd implements Standing {
  private all = new Map<string, One>();
  private look: (collar: string) => Look;
  private last = 0;
  // From the last picture: where each is on the screen, css pixels, and how big.
  private screen: { id: string; x: number; y: number; r: number; far: number }[] = [];

  constructor(private from: Pick<Animals, "all">, private place: Place, records: () => Records = store.get) {
    this.look = looks(records);
  }

  // Up to now. True while any is on its way.
  step(now: number, still: boolean): boolean {
    const dt = this.last ? Math.min((now - this.last) / 1000, 60) : 0, gone = new Set(this.all.keys());
    this.last = now;
    let going = false;
    for (const k of this.from.all()) {
      const at = this.place.spot(k.point);
      if (this.off(at)) continue;
      gone.delete(k.id);
      let one = this.all.get(k.id);
      if (!one) {
        const seed = seedOf(k.id), look = this.look(k.id);
        one = { walker: new Walker(at, now, seed, look.size), look, seed, state: k.state, lag: k.lag, focus: k.focus, x: at.x, y: at.y, z: 0 };
        this.all.set(k.id, one);
      }
      one.look = this.look(k.id);
      one.state = k.state;
      one.lag = k.lag;
      one.focus = k.focus;
      one.walker.told(at, now);
      // In small steps, or a long wait between two pictures would be one leap.
      for (let left = dt; left > 0; left -= 0.25) going = one.walker.step(Math.min(left, 0.25), now, still) || going;
    }
    for (const id of gone) this.all.delete(id);
    const ones = [...this.all.values()], room = roomy(ones.map((o) => o.walker), APART * Math.max(...ones.map((o) => o.look.size), 0));
    ones.forEach((o, i) => Object.assign(o, room[i], { z: this.place.ground(room[i].x, room[i].y) }));
    return going;
  }

  // Those in view, near ones apart: `px` is how tall a metre is on the screen at a distance.
  seen(eye: readonly number[], sees: (x: number, y: number, z: number, r: number) => boolean, px: (far: number) => number, fine_px: number): { seen: Seen[]; big: boolean; ringed: boolean } {
    const by = new Map<Species, { fine: number[]; plain: number[] }>();
    let big = false, ringed = false;
    for (const o of this.all.values()) {
      const far = Math.hypot(o.x - eye[0], o.y - eye[1], o.z - eye[2]), tall = px(far) * o.look.size * 1.4;
      if (tall < 2 || !sees(o.x, o.y, o.z + 0.7, 2)) continue;
      if (tall > 10) big = true;
      let rows = by.get(o.look.species);
      if (!rows) by.set(o.look.species, (rows = { fine: [], plain: [] }));
      const { walker: w, look: { size, coat } } = o, [c, s] = [Math.cos(w.heading) * 0.55 * size, Math.sin(w.heading) * 0.55 * size];
      const ring = o.focus ? RING.picked : o.lag || o.state === "warning" || o.state === "outside" ? RING.state : RING.none;
      ringed ||= ring !== RING.none;
      (tall > fine_px ? rows.fine : rows.plain).push(
        o.x, o.y, w.heading, size, w.stride, w.stepping, w.down, o.seed, this.place.ground(o.x + c, o.y + s), this.place.ground(o.x - c, o.y - s),
        ...coat.main, coat.how, ...coat.other, ...(o.lag ? WARN : TONE[o.state]), ring);
    }
    return { seen: [...by].map(([species, r]) => ({ species, fine: new Float32Array(r.fine), plain: new Float32Array(r.plain) })), big, ringed };
  }

  // Where each came on the screen, for what is under the pointer.
  onScreen(eye: readonly number[], to: (x: number, y: number, z: number) => [number, number] | undefined, px: (far: number) => number) {
    this.screen = [];
    for (const [id, o] of this.all) {
      const p = to(o.x, o.y, o.z + 0.8 * o.look.size);
      if (!p) continue;
      const far = Math.hypot(o.x - eye[0], o.y - eye[1], o.z - eye[2]);
      this.screen.push({ id, x: p[0], y: p[1], r: Math.max(px(far) * o.look.size * 0.85, 6), far });
    }
  }

  at(p: { x: number; y: number }, pad: number): string | undefined {
    let best: string | undefined, d = Infinity;
    for (const s of this.screen) {
      const off = Math.hypot(s.x - p.x, s.y - p.y);
      // Of two under it, the one in front; of those only near it, the nearest.
      const rank = off <= s.r ? s.far - 1e6 : off <= s.r + pad ? off : Infinity;
      if (rank < d) (best = s.id), (d = rank);
    }
    return best;
  }

  any() {
    return ![...this.from.all()].every(({ point }) => this.off(this.place.spot(point)));
  }

  // Off the grid there are no heights to stand on.
  private off({ x, y }: Spot) {
    return x < 0 || y < 0 || x > this.place.width || y > this.place.height;
  }

  where(id: string): LonLat | undefined {
    const o = this.all.get(id);
    return o && this.place.lonLat(o.x, o.y);
  }

  // The animal nearest a spot to stand by, and the way to look at it so the others are behind it.
  by(at: Spot): { spot: Spot; way?: number } | undefined {
    const ones = [...this.all.values()], first = ones.reduce<One | undefined>((a, b) => (a && Math.hypot(a.x - at.x, a.y - at.y) <= Math.hypot(b.x - at.x, b.y - at.y) ? a : b), undefined);
    if (!first) return undefined;
    const close = ones.filter((o) => o !== first && Math.hypot(o.x - first.x, o.y - first.y) < 120);
    if (!close.length) return { spot: first };
    const [x, y] = [close.reduce((s, o) => s + o.x - first.x, 0), close.reduce((s, o) => s + o.y - first.y, 0)];
    return { spot: first, way: Math.atan2(x, -y) };
  }
}
