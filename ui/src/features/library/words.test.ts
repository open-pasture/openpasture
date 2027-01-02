import { describe, expect, test } from "bun:test";
import type { Polygon } from "../../api";
import { awayText, crop, droughtClass, droughtWord, fields, gridFrame, ground, hashAt, linked, matchText, missingText, nearest, nearestEnd, parseAt, path, pixel, rankText, recordName, safeUrl, spanText, stateText, stepText, ticks, weekOf, yearsOn, type Frame } from "./words";

const near = (a: number, b: number, by = 1e-6) => expect(Math.abs(a - b)).toBeLessThan(by);

describe("the address", () => {
  test("keeps the ground and the day, and reads back", () => {
    for (const at of [{}, { paddock: "pad_1" }, { date: "2012-07-01" }, { paddock: "pad 1/a", date: "2012-07-01" }]) { // fixed-date: text only
      expect(parseAt(hashAt(at).replace("#/land/", ""))).toEqual({ paddock: undefined, date: undefined, ...at });
    }
    expect(parseAt("")).toEqual({ paddock: undefined, date: undefined });
    expect(parseAt("farm/2012-13-41").date).toBeUndefined();
  });
  test("a year back from a leap day is a real day, and nothing is past today", () => {
    expect(yearsOn("2024-02-29", -1, "2025-01-01")).toBe("2023-02-28"); // fixed-date: calendar math
    expect(yearsOn("2024-07-01", 1, "2025-01-01")).toBe("2025-01-01"); // fixed-date: calendar math
  });
});

describe("drought", () => {
  test("a class is its word, and none is none", () => {
    expect([droughtClass("D2"), droughtClass("none"), droughtClass(null), droughtClass("D9")]).toEqual([2, -1, -1, -1]);
    expect([droughtWord(-1), droughtWord(4)]).toEqual(["No drought", "Exceptional drought"]);
  });
  test("a year's weeks each have a column of their own", () => {
    const d = new Date("2012-01-03T12:00:00Z"); // fixed-date: calendar math
    const cols = Array.from({ length: 52 }, (_, i) => weekOf(new Date(d.getTime() + i * 7 * 86400e3).toISOString().slice(0, 10)));
    expect(new Set(cols).size).toBe(52);
    expect(Math.max(...cols)).toBeLessThan(53);
  });
});

test("a year of rain is ranked from the nearer end", () => {
  const t = { to: "2012-07", rain_mm: 1, normal_rain_mm: 1, years: 131 };
  expect(rankText({ ...t, drier_years: 108 })).toBe("Wetter than 108 of the other 130 years");
  expect(rankText({ ...t, drier_years: 15 })).toBe("Drier than 115 of the other 130 years");
  expect(rankText({ ...t, drier_years: 0 })).toBe("The driest of 131 years");
  expect(rankText({ ...t, drier_years: 130 })).toBe("The wettest of 131 years");
});

test("an axis has a few round steps and none past the top", () => {
  for (const max of [0.4, 7, 56.6, 1437]) {
    const t = ticks(max);
    expect(t.length).toBeGreaterThan(1);
    expect(t.length).toBeLessThan(7);
    expect(t.at(-1)!).toBeLessThanOrEqual(max);
  }
  expect(ticks(0)).toEqual([0]);
});

describe("a picture", () => {
  // Turned a little, as a UTM cut is.
  const f: Frame = { corners: [[-96.49, 38.6007], [-96.459, 38.6], [-96.4599, 38.579], [-96.4909, 38.5797]], width: 269, height: 230 };
  test("has its corners at its corners, and a click finds its ground", () => {
    const [nw, ne, , sw] = f.corners;
    for (const [at, x, y] of [[nw, 0, 0], [ne, 269, 0], [sw, 0, 230]] as const) {
      const [px, py] = pixel(f, at);
      near(px, x);
      near(py, y);
    }
    const [lon, lat] = ground(f, 100, 50);
    const [x, y] = pixel(f, [lon, lat]);
    near(x, 100);
    near(y, 50);
  });
  const small: Polygon = { type: "Polygon", coordinates: [[[-96.4899, 38.6], [-96.4895, 38.6], [-96.4895, 38.5995], [-96.4899, 38.5995], [-96.4899, 38.6]]] };
  test("round a small paddock at the edge keeps its shape and stays inside", () => {
    const c = crop(f, small);
    near(c.w / c.h, f.width / f.height);
    expect(c.w).toBeGreaterThanOrEqual(70 - 1e-9);
    expect(c.x).toBeGreaterThanOrEqual(0);
    expect(c.x + c.w).toBeLessThanOrEqual(f.width + 1e-9);
    expect(crop(f)).toEqual({ x: 0, y: 0, w: 269, h: 230 });
  });
  test("draws a paddock's holes too", () => {
    const g = gridFrame([0, 0, 1, 1], 10, 10);
    expect(path(g, { type: "Polygon", coordinates: [[[0, 0], [1, 0], [1, 1], [0, 0]], [[0.2, 0.2], [0.3, 0.2], [0.3, 0.3], [0.2, 0.2]]] }).match(/M/g)).toHaveLength(2);
  });
  test("the nearest to a day wins, the latest without one, and it says how far off it is", () => {
    const l = [{ date: "2018-07-19" }, { date: "2022-09-04" }, { date: "2012-01-01" }]; // fixed-date: long past
    expect(nearest(l)?.date).toBe("2022-09-04");
    expect(nearest(l, "2018-08-01")?.date).toBe("2018-07-19"); // fixed-date: long past
    expect(nearest([], "2018-08-01")).toBeUndefined(); // fixed-date: long past
    expect(awayText("2018-07-19", "2018-07-20")).toBe("1 day before"); // fixed-date: long past
    expect(awayText("2018-07-19", "2012-07-19")).toBe("6 years after"); // fixed-date: long past
    expect(awayText("2018-07-19", "2018-07-19")).toBe("that day"); // fixed-date: long past
  });
});

describe("records", () => {
  test("say the dates they describe", () => {
    expect(spanText({ from: "2005-01-01", to: "2005-12-31" })).toBe("2005"); // fixed-date: long past
    expect(spanText({ from: "2018-01-25", to: "2018-01-25" })).toBe("Jan 25, 2018"); // fixed-date: long past
    expect(spanText({ from: "2018-01-25", to: null })).toBe("since Jan 25, 2018"); // fixed-date: long past
    expect(spanText({ from: null, to: null })).toBeUndefined();
  });
  test("from another day are as far off as their nearer end", () => {
    const year = { from: "2019-01-01", to: "2019-12-31" }; // fixed-date: long past
    expect([nearestEnd(year, "2022-06-30"), nearestEnd(year, "2012-06-30")]).toEqual(["2019-12-31", "2019-01-01"]); // fixed-date: long past
    expect(nearestEnd({ from: null, to: "2019-12-31" }, "2012-06-30")).toBe("2019-12-31"); // fixed-date: long past
    expect(nearestEnd(undefined, "2012-06-30")).toBeUndefined(); // fixed-date: long past
  });
  test("say why there is none, without hiding those from other days", () => {
    const one = { summary: "Deed" };
    const say = (status: string, nearby = [] as { summary: string }[], records = [] as { summary: string }[]) => stateText({ status, records, nearby });
    expect(say("empty")).toBe("Looked, and there is nothing on record.");
    expect(say("empty", [one])).toBe("Nothing for that day. The nearest on record:");
    expect(say("inferred", [], [one])).toBeUndefined();
    expect(say("a_new_one")).toBe("Nothing came back for this.");
    expect(stateText({ status: "error", reason: "The map server is down.", records: [], nearby: [] })).toBe("The map server is down.");
  });
  test("go by a farmer's words, or their own name when they are new", () => {
    expect([recordName("biomass_grass"), recordName("rail_lines")]).toEqual(["Grass grown each year", "Rail lines"]);
    expect([matchText("about"), matchText("on_date"), matchText(undefined)]).toEqual(["some time in these dates", undefined, undefined]);
  });
  test("open onto their own fields, whatever they are", () => {
    expect(fields({ class: "Agricultural", value: { land: 1200, building: null }, buyers: ["A", "B"], lots: [{ n: 1 }] })).toEqual([["class", "Agricultural"], ["value land", "1200"], ["buyers", "A, B"], ["lots 1 n", "1"]]);
  });
});

test("only web addresses become links, without the full stop after them", () => {
  expect(linked("See https://extension.psu.edu/soil. Then rest.")).toEqual(["See ", { url: "https://extension.psu.edu/soil" }, ". Then rest."]);
  expect([safeUrl("javascript:alert(1)"), safeUrl("https://a.b"), safeUrl(null)]).toEqual([undefined, "https://a.b", undefined]);
});

test("a step says what was done, not the tool's name", () => {
  expect([stepText("Tool look_up_land"), stepText("Tool get_herd"), stepText("Asking Claude")]).toEqual(["Read what is on record about the ground", "Used get herd", "Asking Claude"]);
});

test("what is missing reads as a sentence", () => {
  expect(missingText(["drought", "photos"])).toBe("drought and satellite photo");
  expect(missingText(["photos"])).toBe("satellite photo");
});
