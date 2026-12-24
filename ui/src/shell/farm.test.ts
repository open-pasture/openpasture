import { expect, test } from "bun:test";
import type { Decision, Herd } from "../api";
import { daysIn, visitsOf } from "./Farm";

const move = (id: string, pad: string, at: string, status: Decision["status"] = "applied"): Decision => ({
  id, herd_id: "h", source: "heuristic", status, action: "MOVE", to_paddock_id: pad, inputs: {}, created_at: at, responded_at: at,
});
const now = Date.parse("2026-10-01T12:00:00Z");

test("a stay runs from the move into a paddock to the next move, the last one to now", () => {
  const v = visitsOf([move("b", "p2", "2026-09-25T12:00:00Z"), move("a", "p1", "2026-09-20T12:00:00Z")], now);
  expect(v).toEqual([
    { pad: "p1", from: Date.parse("2026-09-20T12:00:00Z"), to: Date.parse("2026-09-25T12:00:00Z") },
    { pad: "p2", from: Date.parse("2026-09-25T12:00:00Z"), to: now },
  ]);
});

test("only moves that went ahead count; a move into the same paddock carries the stay on", () => {
  const v = visitsOf([
    move("a", "p1", "2026-09-20T12:00:00Z"), move("b", "p1", "2026-09-22T12:00:00Z"),
    move("c", "p3", "2026-09-24T12:00:00Z", "rejected"), move("a", "p1", "2026-09-20T12:00:00Z"),
  ], now);
  expect(v).toEqual([{ pad: "p1", from: Date.parse("2026-09-20T12:00:00Z"), to: now }]);
});

test("stays that ended more than thirty days ago drop off the strip", () => {
  expect(visitsOf([move("a", "p1", "2026-08-01T12:00:00Z"), move("b", "p2", "2026-08-10T12:00:00Z")], now).map((v) => v.pad)).toEqual(["p2"]);
});

test("the day count is the whole stay: a new boundary in the same paddock doesn't start it again", () => {
  const herd = { id: "h", paddock_id: "p1" } as Herd;
  const stay = [move("c", "p1", "2026-09-30T12:00:00Z"), move("b", "p1", "2026-09-28T13:00:00Z"), move("a", "p2", "2026-09-20T12:00:00Z")];
  expect(daysIn(stay, herd, now)).toBe(3);
  expect(daysIn(stay, { ...herd, paddock_id: "p2" }, now)).toBeUndefined();
  expect(daysIn([], herd, now)).toBeUndefined();
  // Twenty decisions, all of this stay: it began before them.
  const day = (i: number) => new Date(now - (i + 1) * 3600_000).toISOString();
  expect(daysIn(Array.from({ length: 20 }, (_, i) => move(`m${i}`, "p1", day(i))), herd, now)).toBeUndefined();
});
