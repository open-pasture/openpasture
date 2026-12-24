// Where a paddock's name goes: just inside its top edge, clear of the animals, who are mostly
// in the middle (pure, tested in label.test.ts).

import type { LonLat, Polygon } from "../api";
import { interiorPoint, ring } from "../geo";

// Names hang this many px below their point, with the paddock's size and state on the line under;
// values (a layer's rest days, forage) go under both.
export const NAME_DY = 4;
export const UNDER_NAME_DY = NAME_DY + 34;

const LINES = 48;

// The middle of the highest stretch across the shape that is at least half as wide as its widest
// one, so a name isn't put up in a narrow point. The name hangs below it. Always inside, and not
// in a hole.
export function labelPoint(poly: Polygon): LonLat {
  const ys = ring(poly).map((p) => p[1]);
  const lo = Math.min(...ys), hi = Math.max(...ys);
  const rows: { at: LonLat; w: number }[] = [];
  for (let k = 1; k < LINES; k++) {
    const y = hi - ((hi - lo) * k) / LINES;
    const xs: number[] = [];
    for (const r of poly.coordinates)
      for (let i = 0; i < r.length - 1; i++) {
        const [[x1, y1], [x2, y2]] = [r[i], r[i + 1]];
        if (y1 > y !== y2 > y) xs.push(x1 + ((y - y1) * (x2 - x1)) / (y2 - y1));
      }
    xs.sort((a, b) => a - b);
    let best: { at: LonLat; w: number } | undefined;
    for (let i = 0; i + 1 < xs.length; i += 2) {
      const w = xs[i + 1] - xs[i];
      if (!best || w > best.w) best = { at: [(xs[i] + xs[i + 1]) / 2, y], w };
    }
    if (best) rows.push(best);
  }
  const widest = Math.max(0, ...rows.map((r) => r.w));
  return rows.find((r) => r.w > 0 && r.w >= widest / 2)?.at ?? interiorPoint(poly);
}
