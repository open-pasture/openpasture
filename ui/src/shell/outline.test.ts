import { describe, expect, test } from "bun:test";
import { READ_PX, reading } from "./outline-model";

// Sections 300 px tall in a view 800 px tall.
const view = (n: number, top: number) => ({
  tops: Array.from({ length: n }, (_, i) => i * 300 - top),
  s: { top, client: 800, height: n * 300 },
});
const at = (n: number, top: number) => {
  const v = view(n, top);
  return reading(v.tops, v.s);
};

describe("the section being read", () => {
  test("the first at the start, the last at the end", () => {
    expect(at(8, 0)).toBe(0);
    expect(at(8, 8 * 300 - 800)).toBe(7);
  });

  test("a section whose top has passed the reading line", () => {
    expect(at(20, 300 - READ_PX - 1)).toBe(0);
    expect(at(20, 300 - READ_PX)).toBe(1);
  });

  test("every section gets its turn, in order, the last screen's too", () => {
    const seen: number[] = [];
    for (let top = 0; top <= 8 * 300 - 800; top += 5) {
      const i = at(8, top);
      if (seen[seen.length - 1] !== i) seen.push(i);
    }
    expect(seen).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
  });

  test("a view that doesn't scroll reads its first, and an empty one none", () => {
    expect(reading([0, 100, 200], { top: 0, client: 800, height: 400 })).toBe(0);
    expect(reading([], { top: 0, client: 800, height: 400 })).toBe(-1);
  });
});
