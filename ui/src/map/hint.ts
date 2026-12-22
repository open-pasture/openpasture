// What to do next while drawing, in one short line (pure, tested in hint.test.ts).

import type { DrawKind } from "./draw";

// `corners` is how many are placed so far; `touch` says "Tap" for "Click".
export function drawHint(kind: DrawKind | "strip", corners: number, touch: boolean): string {
  const click = touch ? "Tap" : "Click";
  switch (kind) {
    case "point":
      return `${click} the spot`;
    case "rect":
      return corners < 1 ? `${click} one corner` : `${click} the opposite corner`;
    case "line":
      return corners < 1 ? `${click} each point along it` : corners < 2 ? `${click} the next point` : `${click} the last point again to finish`;
    case "lasso":
      return "Drag around the animals";
    case "strip":
      return `${click} a strip to choose it`;
    default:
      return corners < 1 ? `${click} each corner` : corners < 3 ? `${click} the next corner` : `${click} the first corner to finish`;
  }
}
