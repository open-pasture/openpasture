import { beforeEach, describe, expect, test } from "bun:test";
import type { AppState, Collar, LonLat, Species } from "../../api";
import type { Known } from "../../map/animals-model";
import { BALDY, beast, BEAST_VERTEX, coatOf, NECK, PATCHES, PLAIN, sizeOf } from "./beasts";
import { BEAST, Herd, RING, seedOf, type Records } from "./herd";
import { curtain } from "./scene";
import { roomy, Walker, type Spot } from "./walk";

const near = (a: number, b: number, by = 0.01) => expect(Math.abs(a - b)).toBeLessThan(by);
const ALL: Species[] = ["cattle", "sheep", "goats"];

describe("an animal's shape", () => {
  test("is whole, and its skin faces out", () => {
    for (const s of ALL)
      for (const fine of [true, false]) {
        const { vertices: v, indices: ix } = beast(s, fine), at = (i: number, k = 0) => [0, 1, 2].map((d) => v[i * BEAST_VERTEX + k + d]);
        expect(Math.max(...ix)).toBe(v.length / BEAST_VERTEX - 1);
        // Each edge is walked once each way: no holes, and no skin inside out beside one that isn't.
        const edges = new Set<number>();
        let inside = 0;
        for (let i = 0; i < ix.length; i += 3) {
          const t = [ix[i], ix[i + 1], ix[i + 2]], [a, b, c] = t.map((n) => at(n));
          t.forEach((n, k) => edges.add(n * 65536 + t[(k + 1) % 3]));
          // What it holds, by the sum of what lies between each triangle and the origin.
          inside += (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6;
        }
        for (const e of edges) expect(edges.has((e % 65536) * 65536 + Math.floor(e / 65536)) || open(v, e)).toBe(true);
        // A grown cow is about 0.6 m3; the others' shapes are drawn to her size.
        expect(inside).toBeGreaterThan(0.3);
        expect(inside).toBeLessThan(1.1);
        for (let i = 0; i < v.length / BEAST_VERTEX; i++) near(Math.hypot(...at(i, 3)), 1, 1e-3);
      }
  });
  // The ends of an egg are a ring so small that it isn't closed.
  const open = (v: Float32Array, e: number) => {
    const [a, b] = [Math.floor(e / 65536), e % 65536].map((i) => v.subarray(i * BEAST_VERTEX, i * BEAST_VERTEX + 3));
    return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) < 0.01;
  };
  test("stands on the ground, the same on both sides, nose ahead", () => {
    for (const s of ALL) {
      const { vertices: v } = beast(s, true), all = (k: number) => Array.from({ length: v.length / BEAST_VERTEX }, (_, i) => v[i * BEAST_VERTEX + k]);
      const [x, y, z, part] = [all(0), all(1), all(2), all(6)];
      near(Math.min(...z), 0, 0.03);
      near(Math.max(...y), -Math.min(...y), 0.01);
      expect(part[x.indexOf(Math.max(...x))]).toBe(NECK);
    }
  });
});

describe("its looks", () => {
  test("come from its breed, whatever else the farm wrote with it", () => {
    expect(coatOf("cattle", "Black Baldy").how).toBe(BALDY);
    expect(coatOf("cattle", "holstein x").how).toBe(PATCHES);
    expect(coatOf("cattle", "Red Angus").main).not.toEqual(coatOf("cattle", "Angus").main);
    for (const s of ALL) expect(coatOf(s, "never heard of it")).toEqual(coatOf(s));
    expect(coatOf("cattle").how).toBe(PLAIN);
  });
  test("calves are small and grow up", () => {
    const now = Date.UTC(2020, 5, 1), born = (months: number) => new Date(now - months * 30.44 * 86_400_000).toISOString().slice(0, 10);
    const sizes = [0, 3, 8, 24, 90].map((m) => sizeOf("cattle", "female", born(m), now));
    expect([...sizes].sort((a, b) => a - b)).toEqual(sizes);
    near(sizes[0], 0.52, 0.02);
    near(sizes[3], 1, 0.01);
    expect(sizeOf("cattle")).toBe(1);
    expect(sizeOf("cattle", "male")).toBeGreaterThan(1);
    expect(sizeOf("sheep")).toBeLessThan(0.6);
    // A birthday that isn't one, or is still to come, says nothing.
    expect([sizeOf("cattle", "female", "spring", now), sizeOf("cattle", "female", born(-5), now)]).toEqual([1, 1]);
  });
});

describe("an animal on its way", () => {
  const walk = (w: Walker, from: number, s: number, each?: (w: Walker) => void) => {
    for (let t = 0; t < s; t += 0.1) (w.step(0.1, from + t * 1000), each?.(w));
    return from + s * 1000;
  };
  test("stands while its fixes only wobble", () => {
    const w = new Walker({ x: 100, y: 100 }, 0, 0.3);
    let now = 0, far = 0;
    for (const [dx, dy] of [[1.5, -1], [-2, 1.4], [0.8, 2.2], [-1.2, -1.9], [2.1, 0.4]]) {
      w.told({ x: 100 + dx, y: 100 + dy }, now);
      now = walk(w, now, 60, (v) => (far = Math.max(far, v.stepping)));
    }
    expect([w.x, w.y, far]).toEqual([100, 100, 0]);
  });
  test("walks to where the next fix puts it in about the time between them, feet still at the end", () => {
    const w = new Walker({ x: 0, y: 0 }, 0, 0.3);
    let fast = 0, stepped = 0;
    let now = walk(w, 0, 60);
    w.told({ x: 40, y: 30 }, now);
    now = walk(w, now, 75, (v) => ((fast = Math.max(fast, v.speed)), (stepped = Math.max(stepped, v.stepping))));
    near(Math.hypot(w.x - 40, w.y - 30), 0, 4);
    expect(stepped).toBe(1);
    expect(fast).toBeLessThan(2);
    expect([w.speed, w.stepping]).toEqual([0, 0]);
    // It looks where it went.
    near(Math.cos(w.heading - Math.atan2(30, 40)), 1, 0.05);
  });
  test("never goes faster than a run, and is put where it is when that is too far off", () => {
    const w = new Walker({ x: 0, y: 0 }, 0, 0.3);
    w.told({ x: 60, y: 0 }, 5000);
    let fast = 0;
    walk(w, 5000, 30, (v) => (fast = Math.max(fast, v.speed)));
    expect(fast).toBeLessThanOrEqual(5);
    w.told({ x: 4000, y: 0 }, 60_000);
    expect(w.x).toBeGreaterThan(2500);
  });
  test("is simply there, all four feet down, for who wants no motion", () => {
    const w = new Walker({ x: 0, y: 0 }, 0, 0.3);
    w.told({ x: 40, y: 0 }, 60_000);
    walk(w, 60_000, 3);
    expect(w.stepping).toBeGreaterThan(0);
    expect(w.step(0.1, 64_000, true)).toBe(false);
    expect([w.speed, w.stepping]).toEqual([0, 0]);
    near(w.x, 40, 4);
  });
  test("keeps off the others, and those with room stay put", () => {
    const at: Spot[] = [{ x: 0, y: 0 }, { x: 0, y: 0 }, { x: 1, y: 0 }, { x: 50, y: 50 }], out = roomy(at, 1.7);
    for (let i = 0; i < 3; i++) for (let j = i + 1; j < 3; j++) expect(Math.hypot(out[i].x - out[j].x, out[i].y - out[j].y)).toBeGreaterThan(1.3);
    expect(out[3]).toEqual(at[3]);
    expect(at[0]).toEqual({ x: 0, y: 0 });
  });
});

describe("the herd", () => {
  let known: Known[];
  const one = (id: string, x: number, y: number, more: Partial<Known> = {}): Known => ({ id, point: [x, y], state: "inside", lag: false, focus: false, ...more });
  // A farm where a degree is a metre, on a slope to the east.
  const made = () => new Herd({ all: () => known[Symbol.iterator]() } as never, { spot: ([x, y]: LonLat) => ({ x, y }), lonLat: (x, y) => [x, y], ground: (x) => x / 10, width: 1000, height: 1000 }, () => records);
  const see = (h: Herd, sees = () => true) => h.seen([0, 0, 2], sees, (far) => 1000 / far, 45);

  const records: Records = {
    state: { herds: [{ id: "h", species: "cattle" }, { id: "g", species: "goats" }] } as AppState,
    collars: [{ id: "a", herd_id: "h", animal_id: "1" }, { id: "b", herd_id: "h" }, { id: "c", herd_id: "g" }] as Collar[],
    animals: [{ id: "1", tag: "1", herd_id: "h", breed: "Holstein" }, { id: "2", tag: "2", herd_id: "h", collar_id: "b", breed: "Hereford" }],
  };
  beforeEach(() => {
    known = [one("a", 10, 0), one("b", 20, 0, { state: "outside" }), one("c", 200, 0)];
  });

  test("is drawn by species, each in its own coat, near ones finely", () => {
    const h = made();
    h.step(1000, false);
    const { seen, ringed, big } = see(h), of = (s: Species) => seen.find((x) => x.species === s)!;
    expect([of("cattle").fine.length, of("cattle").plain.length, of("goats").fine.length, of("goats").plain.length]).toEqual([2 * BEAST, 0, 0, BEAST]);
    expect(of("cattle").fine[13]).toBe(PATCHES);
    expect([big, ringed]).toEqual([true, true]);
    // Only the one outside is ringed.
    expect([of("cattle").fine[BEAST - 1], of("cattle").fine[2 * BEAST - 1]]).toEqual([RING.none, RING.state]);
    expect(see(h, () => false).seen).toEqual([]);
    // Picked, its collar still says how it is.
    const tone = (rows: Float32Array, i: number) => [...rows.subarray((i + 1) * BEAST - 4, (i + 1) * BEAST - 1)], was = tone(of("cattle").fine, 1);
    known = known.map((k) => ({ ...k, focus: k.id === "b" }));
    h.step(1100, false);
    const { fine } = see(h).seen[0];
    expect([fine[2 * BEAST - 1], tone(fine, 1)]).toEqual([RING.picked, was]);
  });
  test("drops who is gone, and who is off the farm's ground", () => {
    const h = made();
    h.step(1000, false);
    known = [one("a", 10, 0), one("b", -5, 0)];
    h.step(1100, false);
    expect([h.where("a"), h.where("b"), h.where("c"), h.any()]).toEqual([[10, 0], undefined, undefined, true]);
    known = [];
    h.step(1200, false);
    expect([h.any(), h.by({ x: 0, y: 0 })]).toEqual([false, undefined]);
  });
  test("finds the one under the pointer: the one in front, else the nearest within reach", () => {
    const h = made();
    h.step(1000, false);
    h.onScreen([0, 0, 2], (x) => (x > 150 ? undefined : [100 + x, 50]), (far) => 200 / far);
    expect(h.at({ x: 112, y: 50 }, 0)).toBe("a");
    expect(h.at({ x: 135, y: 50 }, 0)).toBeUndefined();
    expect(h.at({ x: 135, y: 50 }, 20)).toBe("b");
    expect(h.at({ x: 300, y: 50 }, 20)).toBeUndefined();
  });
  test("is looked at from by the nearest of them, toward the others", () => {
    known = [one("a", 100, 100), one("b", 100, 60), one("c", 900, 900)];
    const h = made();
    h.step(1000, false);
    const by = h.by({ x: 110, y: 110 })!;
    near(by.spot.x, 100);
    // North of it.
    near(by.way!, 0);
    expect(h.by({ x: 890, y: 890 })!.way).toBeUndefined();
  });
  test("each has a number of its own that never changes", () => {
    const all = Array.from({ length: 200 }, (_, i) => seedOf(`collar-${i}`));
    expect(new Set(all).size).toBe(200);
    expect([Math.min(...all) >= 0, Math.max(...all) < 1, seedOf("collar-7") === all[7]]).toEqual([true, true, true]);
    near(all.reduce((s, v) => s + v, 0) / 200, 0.5, 0.1);
  });
});

describe("round them", () => {
  test("the boundary stands on its line in short steps, closed", () => {
    const line = curtain([[{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 10, y: 3 }, { x: 0, y: 0 }]]), at = (i: number) => [...line.subarray(i * 3, i * 3 + 3)];
    // 10 m in three steps, 3 m in one, and 10.4 m in three: six corners each.
    expect(line.length / 3).toBe(7 * 6);
    expect(at(0)).toEqual([0, 0, 0]);
    expect(at(2).map((v) => Math.round(v * 100) / 100)).toEqual([3.33, 0, 1]);
    expect(at(6 * 7 - 2).slice(0, 2).map(Math.round)).toEqual([0, 0]);
    expect(curtain([]).length).toBe(0);
  });
});
