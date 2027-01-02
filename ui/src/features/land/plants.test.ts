import { describe, expect, test } from "bun:test";
import type { LandLayer, LandTree } from "../../api/land";
import { crown, inLeaf, leafing, openNear, PLOT_M, plots, sward, TREE, TREE_VERTEX } from "./plants";
import { burden, eyeOf, inMetres, keepUp, lattice, levelest, seer, webX, webY } from "./scene";

const layer = (x: Partial<LandLayer>): LandLayer => ({ name: "leaves", meta: {}, bbox: [-96.5, 38.5, -96.4, 38.6], cell_m: 10, nx: 2, ny: 2, values: [1, 1, 1, 1], ...x });
const near = (a: number, b: number, by = 0.01) => expect(Math.abs(a - b)).toBeLessThan(by);

describe("trees", () => {
  test("have the same shape every time, inside their crown, and whole triangles", () => {
    for (const [tufts, limbs] of [[110, 7], [34, 0], [11, 0]]) {
      const m = crown(tufts, limbs);
      expect(crown(tufts, limbs)).toEqual(m);
      expect(m.indices.length % 3).toBe(0);
      expect(Math.max(...m.indices)).toBe(m.vertices.length / TREE_VERTEX - 1);
      for (let i = 0; i < m.vertices.length; i += TREE_VERTEX) expect(Math.hypot(m.vertices[i], m.vertices[i + 1], m.vertices[i + 2])).toBeLessThanOrEqual(1.001);
    }
  });
  test("are all in the list once, each square's own together", () => {
    const trees: LandTree[] = [[5, 5, 10, 3, 0], [500, 300, 20, 5, 1], [70, 79, 12, 3, 0], [501, 310, 8, 2, 0]];
    const p = plots(trees, (x) => x / 10);
    expect([...p.order].sort()).toEqual([0, 1, 2, 3]);
    expect(p.list.reduce((n, s) => n + s.count, 0)).toBe(4);
    for (const s of p.list)
      for (let n = s.first; n < s.first + s.count; n++) {
        const t = trees[p.order[n]], row = p.data.subarray(n * TREE, (n + 1) * TREE);
        expect(Math.max(Math.abs(t[0] - s.x), Math.abs(t[1] - s.y))).toBeLessThanOrEqual(PLOT_M / 2);
        [t[0], t[1], t[0] / 10, t[2], t[3]].forEach((v, k) => near(row[k], v));
        expect(row[6]).toBe(t[4]);
      }
  });
  test("are bare in winter, full in June, and evergreens always full", () => {
    expect([0.5, 0.72, 0.92, 1].map(inLeaf)).toEqual([0, 0, 1, 1]);
    expect(inLeaf(null)).toBeUndefined();
    // North-west bare, north-east in leaf, south-west not seen lately.
    const trees: LandTree[] = [[5, 5, 10, 3, 0], [15, 5, 10, 3, 0], [5, 15, 10, 3, 0], [5, 5, 10, 3, 1]];
    expect([...leafing(trees, [0, 1, 2, 3], layer({ values: [0.5, 1, null, 1] }), 20, 20)]).toEqual([0, 1, 0.5, 1]);
    expect([...leafing(trees, [3, 0], undefined, 20, 20)]).toEqual([1, 1]);
  });
});

describe("grass", () => {
  test("is as tall as what stands, and nothing where nothing is known", () => {
    const s = sward(layer({ name: "grass", values: [1323, 0, null, 99999] }), layer({ name: "grass_green", values: [0.5, 1, null, 1] }), 132.3);
    expect([...s.cells]).toEqual([20, 128, 255, 255, 0, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255]);
    expect([...s.known]).toEqual([1, 1, 0, 1]);
    expect([3, 7, 11, 15].map((i) => s.tint[i])).toEqual([255, 255, 0, 255]);
  });
  test("to stand in is the nearest with grass all round", () => {
    const at = (values: (number | null)[]) => openNear(sward(layer({ nx: 12, ny: 5, values }), layer({ nx: 12, ny: 5, values: values.map(() => 1) }), 132.3), 0, 2.5);
    const row = [1, 1, 1, null, 1, 1, 1, 1, 1, 1, 1, 1];
    expect(at(Array.from({ length: 5 }, () => row).flat())).toEqual([6.5, 2.5]);
    expect(at(Array<null>(60).fill(null))).toBeUndefined();
  });
});

describe("the view", () => {
  // A camera at (100, 200, 50) looking along -z, 90 degrees across.
  const m = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, -1, -1, -100, -200, 49, 50];
  test("knows where its eye is and what it sees", () => {
    eyeOf(m).forEach((v, i) => near(v, [100, 200, 50][i]));
    const sees = seer(m);
    expect([sees(100, 200, 0, 1), sees(100, 200, 90, 1), sees(190, 200, 0, 1), sees(190, 200, 0, 60)]).toEqual([true, false, false, true]);
  });
  test("is the same in metres as on the web map", () => {
    const into = (q: ArrayLike<number>, p: number[]) => [0, 1, 2, 3].map((r) => q[r] * p[0] + q[4 + r] * p[1] + q[8 + r] * p[2] + q[12 + r]);
    const a = into(inMetres(m, [3, 4], [0.5, 0.25, 2]), [10, 20, 30]), b = into(m, [8, 9, 60]);
    a.forEach((v, i) => near(v, b[i], 1e-9));
  });
  test("has the ground's heights at their places", () => {
    const g = { bbox: [-96.5, 38.5, -96.49, 38.51] as [number, number, number, number], cell_m: 10, nx: 87, ny: 111 };
    const l = lattice((lon, lat) => (lon + 96.5) * 1000 + (lat - 38.5) * 5000, g);
    near(l.at(0, 0), 50, 0.05);
    near(l.at(870, 1110), 10, 0.05);
    near(l.at(435, 555), 30, 0.05);
    near(webX(-96.5) + l.per[0] * 870, webX(-96.49), 1e-9);
    near(webY(38.51) + l.per[1] * 1110, webY(38.5), 1e-9);
  });
  test("never goes under the grass on a slope", () => {
    const flat = keepUp(100, 60, 0, () => 0);
    expect(flat).toEqual({ far: 100, pitch: 60 });
    // Looking north and down a hill from its foot: the ground under the eye is to the south, and higher.
    const up = keepUp(13, 85, 0, (_, south) => south * 0.3);
    near(up.far * Math.cos((up.pitch * Math.PI) / 180), 13 * Math.sin((85 * Math.PI) / 180) * 0.3 + 1.6);
    near(up.far * Math.sin((up.pitch * Math.PI) / 180), 13 * Math.sin((85 * Math.PI) / 180));
  });
  test("keeps the horizon above a phone's sheet", () => {
    expect(levelest(739, 36.87, 0)).toBe(90);
    near(levelest(739, 36.87, 252), 80.5, 0.5);
    expect(levelest(739, 36.87, 370)).toBeLessThan(levelest(739, 36.87, 252));
  });
  test("draws less on a slow machine, and nothing on a hopeless one", () => {
    expect(burden(16, 16, false)).toBe("fine");
    // One slow picture may be another program's doing.
    expect([burden(500, 20, false), burden(500, 500, false), burden(5000, 0, false)]).toEqual(["fine", "plainer", "plainer"]);
    expect([burden(500, 500, true), burden(900, 900, true), burden(5000, 0, true)]).toEqual(["fine", "hopeless", "hopeless"]);
  });
});
