import { expect, test } from "bun:test";
import { drawHint } from "./hint";

test("a shape's hint follows its corners", () => {
  expect([0, 1, 2, 3, 9].map((n) => drawHint("boundary", n, false))).toEqual([
    "Click each corner", "Click the next corner", "Click the next corner", "Click the first corner to finish", "Click the first corner to finish",
  ]);
  for (const k of ["paddock", "exclusion"] as const) expect(drawHint(k, 3, false)).toBe(drawHint("boundary", 3, false));
});

test("tap on a touch screen", () => {
  expect(drawHint("paddock", 0, true)).toBe("Tap each corner");
  expect(drawHint("paddock", 3, true)).toBe("Tap the first corner to finish");
  expect(drawHint("point", 0, true)).toBe("Tap the spot");
  expect(drawHint("lasso", 0, true)).toBe("Drag around the animals");
});

test("a line finishes on its last point, once it has two", () => {
  expect([0, 1, 2].map((n) => drawHint("line", n, false))).toEqual(["Click each point along it", "Click the next point", "Click the last point again to finish"]);
  expect([0, 1].map((n) => drawHint("rect", n, false))).toEqual(["Click one corner", "Click the opposite corner"]);
});
