import { describe, expect, test } from "bun:test";
import { ApiError, type Farm, type Paddock, type Polygon } from "../api";
import { cantBeToken, closerZoom, farFrom, drawHint, escapeDoes, findPlace, firstStep, headCount, PIN_ZOOM, placeHint, stepBefore, tokenError } from "./setup";

describe("where setup is", () => {
  const farm = {} as Farm;
  test("a load picks up at the first thing missing", () => {
    expect(firstStep({ farm: null, paddocks: [] })).toBe("name");
    expect(firstStep({ farm, paddocks: [] })).toBe("paddock");
    expect(firstStep({ farm, paddocks: [{} as Paddock] })).toBe("herd");
  });
  test("back, and what Escape does", () => {
    expect(stepBefore("name")).toBeUndefined();
    expect(stepBefore("herd")).toBe("paddock");
    expect(escapeDoes("name", 0)).toBeUndefined();
    expect(escapeDoes("place", 0)).toBe("back");
    expect(escapeDoes("paddock", 2)).toBe("restart");
    expect(escapeDoes("paddock", 0)).toBe("back");
  });
});

describe("hints", () => {
  test("place", () => {
    const at = { zoom: 3, found: false, pin: "none", touch: false } as const;
    expect(placeHint(at)).toBe("Search a town or address, then click your farm on the map.");
    expect(placeHint({ ...at, found: true, zoom: 9 })).toBe("Click near your farm to get closer.");
    expect(placeHint({ ...at, zoom: PIN_ZOOM, touch: true })).toBe("Tap your farm on the map.");
    expect(placeHint({ ...at, zoom: 15, pin: "off" })).toContain("out of view");
    expect(placeHint({ ...at, pin: "seen" })).toContain("at the pin");
  });
  test("a click from far out gets close enough to pin within a few", () => {
    let z = 3;
    for (let i = 0; i < 3; i++) z = closerZoom(z);
    expect(z).toBeGreaterThanOrEqual(PIN_ZOOM);
  });
  test("drawing", () => {
    expect(drawHint("paddock", 0, false)).toBe("Click each corner of the paddock, then the first corner again to finish.");
    expect(drawHint("paddock", 2, true)).toBe("Tap the next corner.");
    expect(drawHint("paddock", 3, false)).toBe("Click the next corner, or the first one to finish.");
    expect(drawHint("boundary", 0, true)).toContain("the shape");
  });
});

test("a farm moved well away leaves its paddock behind", () => {
  const sq: Polygon = { type: "Polygon", coordinates: [[[-96.54, 38.37], [-96.53, 38.37], [-96.53, 38.38], [-96.54, 38.38], [-96.54, 38.37]]] };
  expect(farFrom([-96.535, 38.375], sq)).toBe(false);
  expect(farFrom([-96.55, 38.375], sq)).toBe(false);
  expect(farFrom([-97.5, 38.375], sq)).toBe(true);
});

test("head", () => {
  expect(headCount("")).toBeUndefined();
  expect(headCount("0")).toBeUndefined();
  expect(headCount("-3")).toBeUndefined();
  expect(headCount("600")).toBe(600);
});

describe("search", () => {
  const signal = new AbortController().signal;
  const answer = (body: unknown, status = 200) => {
    let n = 0;
    const ask = (async () => (n++, new Response(JSON.stringify(body), { status }))) as unknown as typeof fetch;
    return { ask, asked: () => n };
  };
  test("one request, its box in map order", async () => {
    const a = answer([{ boundingbox: ["38.3", "38.4", "-96.6", "-96.5"] }]);
    expect(await findPlace("x", "en", signal, a.ask)).toEqual([-96.6, 38.3, -96.5, 38.4]);
    expect(a.asked()).toBe(1);
  });
  test("says why in words", async () => {
    await expect(findPlace("Nowhere", "en", signal, answer([]).ask)).rejects.toThrow("Nothing found for “Nowhere”. Try the nearest town.");
    await expect(findPlace("x", "en", signal, answer({}, 429).ask)).rejects.toThrow("busy");
    await expect(findPlace("x", "en", signal, answer({}, 503).ask)).rejects.toThrow("isn't working");
    const down = (() => Promise.reject(new TypeError("Failed to fetch"))) as unknown as typeof fetch;
    await expect(findPlace("x", "en", signal, down)).rejects.toThrow("Couldn't reach the map search.");
  });
});

test("a token refused is not a server out of reach", () => {
  expect(tokenError(new ApiError(401, "Wrong token."))).toContain("wasn't accepted");
  expect(tokenError(new ApiError(429, "Too many tries. Wait a minute and try again."))).toStartWith("Too many tries");
  expect(tokenError(new ApiError(0, "Couldn't reach the server."))).toContain("Couldn't reach");
  expect(tokenError(new ApiError(502, "Bad Gateway"))).toContain("Couldn't reach");
  expect(cantBeToken("two words")).toBe(true);
  expect(cantBeToken("opu_1f-a")).toBe(false);
});
