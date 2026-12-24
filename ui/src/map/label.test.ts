import { expect, test } from "bun:test";
import type { LonLat, Polygon } from "../api";
import { inside } from "../geo";
import { labelPoint } from "./label";

const poly = (...rings: LonLat[][]): Polygon => ({ type: "Polygon", coordinates: rings.map((r) => [...r, r[0]]) });

test("a rectangle's name sits in the middle of its top edge, inside", () => {
  const p = poly([[0, 0], [4, 0], [4, 2], [0, 2]]);
  const [x, y] = labelPoint(p);
  expect(x).toBeCloseTo(2);
  expect(y).toBeGreaterThan(1.9);
  expect(inside([x, y], p)).toBe(true);
});

test("not up in a narrow point", () => {
  // A wide field with a thin lane running north.
  const p = poly([[0, 0], [10, 0], [10, 4], [5.2, 4], [5.2, 10], [5, 10], [5, 4], [0, 4]]);
  const at = labelPoint(p);
  expect(at[1]).toBeLessThan(4);
  expect(at[1]).toBeGreaterThan(3.5);
  expect(inside(at, p)).toBe(true);
});

test("inside odd shapes and out of holes", () => {
  const shapes = [
    poly([[0, 0], [6, 0], [6, 6], [4, 6], [4, 2], [2, 2], [2, 6], [0, 6]]), // U
    poly([[3, 0], [6, 3], [3, 6], [0, 3]]), // diamond
    poly([[0, 0], [6, 0], [6, 6], [0, 6]], [[1, 1], [1, 5.99], [5, 5.99], [5, 1]]), // a pond up to the top edge
    poly([[0, 0], [6, 0], [0, 6]]), // triangle
  ];
  for (const p of shapes) expect(inside(labelPoint(p), p)).toBe(true);
});

test("a flat shape still gets a point", () => {
  expect(labelPoint(poly([[0, 0], [1, 0], [2, 0]]))).toHaveLength(2);
});
