import { expect, test } from "bun:test";
import { rect } from "../geo";
import type { Alert, Boundary, BoundaryStatus, Collar, Decision, Escape, Move, Paddock } from "../api";
import { calmLine, crossing, pilotState, toneOf, vitalsOf, type PilotFacts, type PilotState } from "./pilot";

const now = Date.now();
const ago = (ms: number) => new Date(now - ms).toISOString();
const MIN = 60_000;
const shape = rect([-96.48, 38.59], 200, 200);
const p1: Paddock = { id: "p1", name: "P1", geometry: shape, area_ha: 4, status: "grazing", created_at: "" };
const collar = (id: string, extra: Partial<Collar> = {}): Collar => ({ id, name: id, herd_id: "h", state: "inside", last_seen: ago(20_000), ...extra });
const four = ["c1", "c2", "c3", "c4"].map((id) => collar(id));
const fixedAt = (...min: number[]) => min.map((m, i) => collar(`c${i + 1}`, { last_fix: { at: ago(m * MIN) } as Collar["last_fix"] }));
const bnd = (extra: Partial<Boundary> = {}): Boundary => ({ id: "b", herd_id: "h", version: 3, geometry: shape, warn_m: 5, hysteresis_m: 2, decision_id: "d", created_at: ago(MIN), ...extra });
const applied = (...ids: string[]) => ids.map((collar_id) => ({ collar_id, version: 3, status: "applied" as const, at: ago(MIN) }));
const all = applied("c1", "c2", "c3", "c4");
const move = (extra: Partial<Move> = {}): Move => ({ id: "m", herd_id: "h", decision_id: "d", target: shape, status: "sweeping", step: 2, remaining_m: 90, stragglers: [], started_at: ago(MIN), updated_at: ago(MIN), ...extra });
const escape = (collar_id: string): Escape => ({ id: `e${collar_id}`, herd_id: "h", collar_id, status: "returning", step: 1, remaining_m: 20, started_at: ago(MIN), updated_at: ago(MIN) });
const facts = (extra: Partial<PilotFacts> = {}): PilotFacts => ({ herdId: "h", boundary: { active: bnd(), acks: all }, collarsRead: true, collars: four, parked: 0, decisions: [], alerts: [], paddocks: [p1], here: ["p1"], now, ...extra });
const state = (extra: Partial<PilotFacts> = {}) => pilotState(facts(extra));

test("holding takes a boundary in effect that every collar applies", () => {
  expect(state()).toEqual({ k: "holding", places: ["p1"] });
  expect(toneOf(state())).toBe("live");
  // Stopped on the way out of P2, with the herd in the end of the boundary there.
  expect(state({ here: ["p2"] })).toEqual({ k: "holding", places: ["p1", "p2"] });
});

test("nothing is claimed before the boundary and the collars have loaded", () => {
  expect(state({ boundary: undefined })).toEqual({ k: "checking" });
  expect(state({ collarsRead: false, collars: [] })).toEqual({ k: "checking" });
  expect(toneOf({ k: "checking" })).toBe("idle");
});

test("no collars, only parked ones, and collars without a boundary aren't holding", () => {
  expect(state({ collars: [], boundary: { acks: [] } })).toEqual({ k: "no-collars" });
  expect(state({ collars: [], parked: 3 })).toEqual({ k: "parked", n: 3 });
  expect(state({ boundary: { acks: [] } })).toEqual({ k: "unfenced", n: 4 });
  for (const k of ["no-collars", "parked", "unfenced"]) expect(toneOf({ k, n: 1 } as PilotState)).toBe("idle");
});

test("a boundary some collars don't apply yet says how many do", () => {
  const b: BoundaryStatus = { active: bnd(), acks: applied("c1") };
  expect(state({ boundary: b })).toEqual({ k: "sent", n: 1, of: 4, places: ["p1"], late: false });
  expect(toneOf(state({ boundary: b }))).toBe("busy");
  const late = state({ boundary: { active: bnd({ created_at: ago(20 * MIN) }), acks: applied("c1") } });
  expect(late).toMatchObject({ k: "sent", late: true });
  expect(toneOf(late)).toBe("warn");
  // A parked collar's ack doesn't stand in for one on duty.
  expect(state({ collars: four.slice(0, 2), boundary: { active: bnd(), acks: applied("c1", "c3", "c4") } })).toMatchObject({ k: "sent", n: 1, of: 2 });
});

test("a first boundary sent for later isn't in effect", () => {
  const later = bnd({ effective_at: new Date(now + 60 * MIN).toISOString() });
  expect(state({ boundary: { staged: [later], acks: [{ ...all[0], status: "received" }] } })).toEqual({ k: "staged", at: later.effective_at, n: 1, of: 4 });
});

test("an animal being brought back is on its own boundary; the rest hold the herd's", () => {
  expect(state({ boundary: { active: bnd(), acks: applied("c1", "c2", "c3"), escapes: [escape("c4")] } })).toEqual({ k: "holding", places: ["p1"] });
});

test("silent, moving and deciding come before what is held; most of the herd outside isn't held", () => {
  const silent = { kind: "herd_silent", herd_id: "h", status: "acked" } as Alert;
  expect(state({ alerts: [silent] })).toEqual({ k: "silent" });
  expect(state({ collars: four.map((c) => ({ ...c, last_seen: ago(90 * MIN) })) })).toEqual({ k: "silent" });
  expect(state({ boundary: { active: bnd(), acks: [], move: move() } })).toEqual({ k: "moving", at: undefined, begun: true, paused: false });
  expect(state({ boundary: { acks: [], move: move({ step: 0 }) }, collars: fixedAt(15, 15, 0, 0) })).toMatchObject({ begun: false, paused: true });
  // Positions count, not reports, and a collar the move already left behind doesn't hold it up.
  expect(state({ boundary: { acks: [], move: move({ stragglers: ["c1", "c2"] }) }, collars: fixedAt(15, 15, 0, 0) })).toMatchObject({ paused: false });
  expect(state({ decisions: [{ status: "running", herd_id: "h" } as Decision] })).toEqual({ k: "deciding" });
  expect(state({ decisions: [{ status: "running", herd_id: "other" } as Decision] }).k).toBe("holding");
  expect(state({ collars: four.map((c, i) => (i ? { ...c, state: "outside" as const } : c)) })).toEqual({ k: "outside", n: 3 });
});

test("a collar that was with the herd when the move started still counts a day later, as the server counts it", () => {
  // Heard 23 hours before a move that is now two hours old: silent, and still part of the herd.
  const cs = fixedAt(0, 25 * 60);
  const run = (started_at: string) => state({ collars: cs, boundary: { active: bnd(), acks: [], move: move({ started_at }) } });
  expect(run(ago(120 * MIN))).toMatchObject({ k: "moving", paused: true });
  expect(run(ago(MIN))).toMatchObject({ k: "moving", paused: false });
});

test("quiet is not heard from; reporting with nothing to be inside of is its own group", () => {
  const list = [collar("a", { state: "unknown" }), collar("b", { last_seen: undefined }), collar("c", { last_seen: ago(61 * MIN) }), collar("d", { state: "warning" })];
  expect(vitalsOf(list, now).map((g) => [g.k, g.ids])).toEqual([["near", ["d"]], ["heard", ["a"]], ["quiet", ["b", "c"]]]);
});

const calm = (s: PilotState, extra: Partial<Parameters<typeof calmLine>[1]> = {}) =>
  calmLine(s, { collars: four, boundary: { active: bnd(), acks: all }, behind: [], name: (id) => id.slice(1), now, ...extra })?.text;
const moving: PilotState = { k: "moving", begun: true, paused: false };

test("the calm line says what is under way, and only what is known to be", () => {
  expect(calm({ k: "holding", places: ["p1"] })).toBe("Nothing needs you");
  expect(calm(moving)).toBe("openpasture is moving them along. Nothing to do yet.");
  expect(calm({ ...moving, begun: false })).toBe("Getting the move ready. Nothing to do yet.");
  expect(calm({ ...moving, at: "x" }, { at: "06:00" })).toBe("Nothing needs you. The move starts at 06:00.");
  expect(calm(moving, { behind: ["c1"] })).toBe("1 left behind. openpasture is moving the rest.");
  const back = { active: bnd(), acks: all, escapes: [escape("c1")] };
  expect(calm(moving, { boundary: back })).toBe("openpasture is moving them and bringing 1 back. Nothing to do yet.");
  expect(calm({ k: "holding", places: [] }, { boundary: back })).toBe("openpasture is bringing 1 back. Nothing to do yet.");
});

test("an animal that is out without being brought back, or can't be heard, isn't called handled", () => {
  const out = four.map((c) => (c.id === "c1" ? { ...c, state: "outside" as const } : c));
  expect(calm({ k: "holding", places: [] }, { collars: out })).toBe("1 is outside the boundary. openpasture is watching.");
  expect(calm(moving, { collars: out })).toBe("1 is outside the boundary. openpasture is watching.");
  const gone = four.map((c) => (c.id === "c1" ? { ...c, last_seen: ago(30 * MIN) } : c));
  expect(calm(moving, { collars: gone, boundary: { acks: [], escapes: [escape("c1")] } })).toBe("Can't hear 1's collar right now.");
});

test("a move counts each animal once, and only where a fresh fix puts it", () => {
  const fix = (x: number, min = 0) => ({ last_fix: { at: ago(min * MIN), point: [x, 38.5905] } as Collar["last_fix"] });
  const cs = [collar("in", fix(-96.479)), collar("on", fix(-96.49)), collar("late", fix(-96.49))];
  expect(crossing(move(), cs, ["late"], [], now)).toEqual({ across: ["in"], walking: ["on"], quiet: [] });
  // No fix yet, or one from before it went quiet, says nothing of where the animal is now.
  expect(crossing(move(), [...cs, collar("new"), collar("old-in", fix(-96.479, 11)), collar("old-on", fix(-96.49, 11))], ["late"], [], now))
    .toEqual({ across: ["in"], walking: ["on"], quiet: ["new", "old-in", "old-on"] });
  // One being walked back on its own isn't part of the move.
  expect(crossing(move(), cs, ["late"], ["on"], now)).toEqual({ across: ["in"], walking: [], quiet: [] });
});

test("no calm line where the pilot itself says what is wrong or comes next", () => {
  for (const s of [{ k: "checking" }, { k: "no-collars" }, { k: "unfenced", n: 1 }, { k: "silent" }, { ...moving, paused: true }] as PilotState[]) expect(calm(s)).toBeUndefined();
});

test("every animal out on its own boundary is outside, not held", () => {
  for (const cs of [four.slice(0, 1), four]) {
    const s = state({ collars: cs, boundary: { active: bnd(), acks: all, escapes: cs.map((c) => escape(c.id)) } });
    expect(s).toEqual({ k: "outside", n: cs.length });
    expect(toneOf(s)).toBe("warn");
  }
});
