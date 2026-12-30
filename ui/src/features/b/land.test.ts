import { expect, test } from "bun:test";
import type { LandData, LandSource } from "../../api/land";
import { landBusy, landLine } from "./land";

const none = { passes: 0, first: null, last: null };
const src = (x: Partial<LandSource>): LandSource => ({ source: "satellite", provider: "x", status: "ready", ...x });

test("each state reads as a sentence a farmer can act on", () => {
  expect(landLine(src({ status: "importing", done: 6, total: 140 }), none)).toBe("Importing, 6 of 140 days");
  expect(landLine(src({ status: "importing", source: "soil" }), none)).toBe("Importing");
  expect(landLine(src({ status: "unavailable", reason: "USDA has no soil survey for this ground." }), none)).toBe("USDA has no soil survey for this ground.");
  expect(landLine(src({}), none)).toBe("No clear days yet");
  expect(landLine(src({}), { passes: 82, first: "2020-01-02", last: "2020-03-04" })).toBe("82 clear days, latest 2020-03-04"); // fixed-date: text only
  expect(landLine(src({ status: "failed", updated_at: "x" }), none)).toContain("last update failed");
});

test("nothing is on its way without a boundary", () => {
  const d: LandData = { boundary: false, grid: null, grass: null, sources: [src({ status: "pending" })], satellite: none };
  expect(landBusy(d)).toBe(false);
  expect(landBusy({ ...d, boundary: true })).toBe(true);
  expect(landBusy({ ...d, boundary: true, sources: [src({})] })).toBe(false);
});
