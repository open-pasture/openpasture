import { describe, expect, test } from "bun:test";
import type { LandArea, LandGrass, LandLayer } from "../../api/land";
import { fmt } from "../../units";
import { paint, rule, valueAt } from "./cells";
import { demTile, heights, TILE, tileLat, tileLon } from "./dem";
import { dayLabel } from "./Key";
import { landLines } from "./words";

const layer = (x: Partial<LandLayer>): LandLayer => ({ name: "elevation", meta: {}, bbox: [-96.5, 38.5, -96.4, 38.6], cell_m: 10, nx: 2, ny: 2, values: [400, 410, 420, 430], ...x });
const near = (a: number, b: number, by = 0.01) => expect(Math.abs(a - b)).toBeLessThan(by);

describe("heights", () => {
  test("are the cells' own at their centres and even between them", () => {
    const h = heights(layer({}))!;
    near(h(-96.475, 38.575), 400);
    near(h(-96.425, 38.525), 430);
    near(h(-96.45, 38.55), 415);
  });
  test("meet the ground around the farm without a cliff and level out", () => {
    const h = heights(layer({}))!;
    near(h(-96.50001, 38.575), h(-96.49999, 38.575), 0.05);
    near(h(-97.5, 38.575), 415);
    near(h(-96.45, 40), 415);
  });
  test("unknown cells take their neighbour's, not sea level", () => {
    near(heights(layer({ values: [400, null, 400, 400] }))!(-96.425, 38.575), 400);
    expect(heights(layer({ values: [null, null, null, null] }))).toBeNull();
  });
  test("survive the trip through a tile's pixels, below sea level too", () => {
    const h = heights(layer({ values: [-12.5, 410, 420.25, 1430] }))!;
    const [z, x, y] = [12, 950, 1572];
    expect(tileLon(x, z)).toBeLessThan(-96.4);
    const px = demTile(h, z, x, y);
    for (const [i, j] of [[0, 0], [255, 255], [100, 37]]) {
      const o = (j * TILE + i) * 4;
      near(px[o] * 256 + px[o + 1] + px[o + 2] / 256 - 32768, h(tileLon(x + (i + 0.5) / TILE, z), tileLat(y + (j + 0.5) / TILE, z)), 0.003);
      expect(px[o + 3]).toBe(255);
    }
  });
});

describe("cells", () => {
  test("are read from the north-west, row by row", () => {
    const l = layer({ values: [1, 2, 3, null] });
    expect([valueAt(l, -96.49, 38.59), valueAt(l, -96.41, 38.59), valueAt(l, -96.49, 38.51), valueAt(l, -96.41, 38.51)]).toEqual([1, 2, 3, null]);
    expect(valueAt(l, -96.51, 38.55)).toBeUndefined();
  });
  test("gentle and unknown ground stays clear; steeper shows stronger", () => {
    const l = layer({ name: "slope", values: [1, 8, 30, null] });
    const px = paint(l, rule("slope", l));
    expect(px[3]).toBe(0);
    expect(px[15]).toBe(0);
    expect(px[11]).toBeGreaterThan(px[7]);
  });
  test("low ground starts where the server says", () => {
    const l = layer({ name: "wetness", meta: { wet_from: 9 }, values: [5, 9, 9.5, 20] });
    const r = rule("low", l);
    expect(l.values.map((v) => r.step(v!))).toEqual([undefined, 0, 0, 1]);
  });
  test("flood zones paint by how bad they are, and ground in none stays clear", () => {
    const l = layer({ name: "flood", meta: { zones: [{ kind: "high", zone: "AE" }, { kind: "floodway", zone: "AE" }, { kind: "moderate", zone: "X" }] }, values: [0, 1, 2, null] });
    const r = rule("flood", l);
    expect(r.steps).toHaveLength(3);
    const px = paint(l, r);
    expect(px[7]).toBeGreaterThan(px[3]);
    expect(px[3]).toBeGreaterThan(px[11]);
    expect(px[15]).toBe(0);
    expect(r.say(0)).toContain("zone AE");
  });
  test("soils keep one colour each, most ground first, and the ninth on share grey", () => {
    const units = Array.from({ length: 10 }, (_, i) => ({ key: `${i}`, name: `Soil ${i}`, drainage: "Well drained" }));
    const values = units.flatMap((_, i) => Array<number>(i + 1).fill(i));
    const l = layer({ name: "soil", meta: { units }, nx: values.length, ny: 1, values });
    const r = rule("soil", l);
    expect(r.steps.map((s) => s.label)).toEqual(["Soil 9", "Soil 8", "Soil 7", "Soil 6", "Soil 5", "Soil 4", "Soil 3", "Soil 2", "Other soils"]);
    expect([r.step(9), r.step(1), r.step(0)]).toEqual([0, 8, 8]);
    const slopes = layer({ name: "soil", meta: { units: ["Tully, 3 to 7", "Tully, 5 to 15", "Irwin, 1 to 3"].map((name) => ({ key: name, name })) }, values: [0, 1, 2, 2] });
    expect(rule("soil", slopes).steps.map((x) => x.label)).toEqual(["Irwin", "Tully, 3 to 7", "Tully, 5 to 15"]);
    expect(r.say(0)).toBe("Soil 0, well drained");
  });
  test("every greenness the server stores has a colour", () => {
    const r = rule("green", layer({ name: "ndvi" }));
    expect([-0.2, 0.19, 0.2, 0.45, 1].map((v) => r.step(v))).toEqual([0, 0, 1, 6, 13]);
  });
});

test("standing grass in the farm's own units, every amount with a colour", () => {
  const l = layer({ name: "grass", values: [0, 3030, 12700, null] });
  const [us, metric] = [rule("grass", l, "imperial"), rule("grass", l, "metric")];
  expect([us.say(3030), metric.say(3030)]).toEqual(["About 2,700 lb/ac standing", "About 3,030 kg/ha standing"]);
  expect(l.values.slice(0, 3).map((v) => us.step(v!))).toEqual([0, 10, 15]);
  expect(paint(l, us)[15]).toBe(0);
});

test("a day ahead says it is a forecast", () => {
  // fixed-date: pure text, never meets the clock
  expect(["2020-05-01", "2020-05-02", "2020-05-03"].map((d) => dayLabel(d, "2020-05-02"))).toEqual(["May 1, 2020", "Today", "May 3, 2020, if left ungrazed"]);
  expect(dayLabel("2020-05-03")).toBe("May 3, 2020");
});

const GRASS: LandGrass = { date: "x", open_share: 1, standing_kg_ha: 3041, likely_low_kg_ha: 1520, likely_high_kg_ha: 4714, p10: 1, p90: 1, above_residual_kg_ha: 2039, green_share: 0.4, growth_kg_ha_day: 0.4, eaten_kg_ha_week: 430, soil_water_share: 0.9, held_by: "cold" };

test("a paddock's grass in a farmer's words", () => {
  expect(landLines({ covered: 1, grass: GRASS }, fmt("imperial"), 10)).toEqual([["grass", "about 2,710 lb/ac, 40% green"], ["likely between", "1,360 and 4,210 lb/ac"], ["growing", "not now, too cold"], ["eaten this week", "380 lb/ac"]]);
  expect(landLines({ covered: 1, grass: { ...GRASS, green_share: 0, growth_kg_ha_day: 45, eaten_kg_ha_week: 0, held_by: undefined } }, fmt("metric"), 10)).toEqual([["grass", "about 3,040 kg/ha, dormant"], ["likely between", "1,520 and 4,710 kg/ha"], ["growing", "45 kg/ha a day"]]);
  expect(landLines({ covered: 1, grass: { ...GRASS, open_share: 0.53 } }, fmt("metric"), 10)[2]).toEqual(["open ground", "53%, the rest trees or buildings"]);
  const check = { passes: 36, beats_no_change: false };
  expect(landLines({ covered: 1, grass: { ...GRASS, growth_kg_ha_day: 45 }, grass_model: { check } }, fmt("metric"), 10)[2]).toEqual(["growing", "45 kg/ha a day, a rough guess, too cold"]);
});

test("a paddock's land in a farmer's words", () => {
  const a: LandArea = {
    covered: 1,
    terrain: { elevation_min_m: 400, elevation_max_m: 430, slope_mean_pct: 6.2, steep_share: 0.08, faces: { south: 0.7, west: 0.3 }, wet_share: 0.12 },
    soils: [{ key: "a", name: "Ivan silt loam, channeled", share: 0.9, production_kg_ha_yr: 1000 }, { key: "b", name: "Rock", share: 0.1 }],
    greenness: { latest: { date: "x", ndvi: 0.41, p10: 0.3, p90: 0.5, clear: 1 }, usual_ndvi: 0.38, usual_passes: 4 },
  };
  expect(landLines(a, fmt("metric"), 10)).toEqual([
    ["slope", "6%, 8% of it steep"], ["faces", "south"], ["rise", "30 m"], ["low ground", "12%"],
    ["soil", "Ivan silt loam, 90%"], ["grows a year", "10,000 kg"], ["greenness", "0.41, usually 0.38"],
  ]);
  const pasture: LandArea = { covered: 1, soils: [{ key: "a", name: "Armour silt loam", share: 1, pasture_kg_ha_yr: 7000 }] };
  expect(landLines(pasture, fmt("metric"), 10)[1]).toEqual(["yields a year", "70,000 kg"]);
  const halfWoods = landLines({ ...pasture, grass: { ...GRASS, open_share: 0.5 } }, fmt("metric"), 10);
  expect(halfWoods.at(-1)).toEqual(["yields a year", "35,000 kg"]);
  expect(landLines({ covered: 1 }, fmt("metric"), 10)).toEqual([]);
  expect(landLines({ covered: 1, flood: [] }, fmt("metric"), 10)).toEqual([["flood zone", "none"]]);
  expect(landLines({ covered: 1, flood: [{ kind: "floodway", zone: "AE", share: 0.02 }, { kind: "high", zone: "A", share: 0.1 }] }, fmt("metric"), 10)).toEqual([["flood zone", "2% in the path of the 100-year flood\n10% under water in the 100-year flood"]]);
});
