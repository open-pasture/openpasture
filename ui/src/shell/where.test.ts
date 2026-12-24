import { expect, test } from "bun:test";
import { rect } from "../geo";
import type { Boundary, BoundaryStatus, Collar, Decision, Herd, LonLat, Move, Paddock } from "../api";
import { movesAt, placeWords, spans, whereabouts, paddockWord, type Whereabouts } from "./where";

// P1 with P2 on its north side, 200 m each, and P3 off to the east.
const at: LonLat = [-96.48, 38.59];
const M = 1 / 111_195;
const north = (m: number): LonLat => [at[0], at[1] + m * M];
const pad = (id: string, geometry: Paddock["geometry"], extra: Partial<Paddock> = {}): Paddock => ({ id, name: id.toUpperCase(), geometry, area_ha: 4, status: "resting", created_at: "", ...extra });
const now = Date.now();
const iso = (ms: number) => new Date(now + ms).toISOString();
const p1 = pad("p1", rect(at, 200, 200), { grazed_until: iso(-59_000) });
const p2 = pad("p2", rect(north(200), 200, 200));
const p3 = pad("p3", rect([at[0] + 0.02, at[1]], 200, 200));
const pads = [p1, p2, p3];
// The record already has the herd in P2: the server moves it there as it sends.
const herd: Herd = { id: "h", name: "Herd 1", species: "cattle", count: 4, paddock_id: "p2", autonomy: "propose", timer_minutes: 60, created_at: "" };
const collar = (i: number, y: number): Collar => ({ id: `c${i}`, name: `${i}`, herd_id: "h", state: "inside", last_fix: { at: iso(-1000), point: [at[0] + 0.001, at[1] + y * M], accuracy_m: 2, sats: 9 } });
const herdAt = (...ys: number[]) => ys.map((y, i) => collar(i, y));
const bnd = (geometry: Boundary["geometry"], extra: Partial<Boundary> = {}): Boundary => ({ id: "b", herd_id: "h", version: 2, geometry, warn_m: 5, hysteresis_m: 2, decision_id: "d", created_at: iso(-60_000), ...extra });
const move = (extra: Partial<Move> = {}): Move => ({ id: "m", herd_id: "h", decision_id: "d", target: p2.geometry, status: "sweeping", step: 1, remaining_m: 100, stragglers: [], started_at: iso(-60_000), updated_at: iso(-60_000), ...extra });
const both = rect(at, 200, 400);
const sweep = (extra: Partial<Move> = {}): BoundaryStatus => ({ active: bnd(both), acks: [], move: move(extra) });

test("a boundary spans the paddocks with a real share of its ground, most first", () => {
  expect(spans(p1.geometry, pads)).toEqual(["p1"]);
  expect(spans(rect(at, 200, 208), pads)).toEqual(["p1"]);
  expect(spans(rect(at, 200, 300), pads)).toEqual(["p1", "p2"]);
  expect(spans(rect(north(-900), 100, 100), pads)).toEqual([]);
  expect(placeWords(["p1", "p2"], pads)).toBe("P1 and P2");
  expect(placeWords([], pads)).toBeUndefined();
});

test("while a move sweeps the herd is where its collars are, and the destination is ahead of it", () => {
  expect(whereabouts(herd, pads, sweep(), herdAt(50, 60, 70, 80))).toEqual({ here: ["p1"], to: ["p2"], open: [], left: undefined, known: true });
  // Part way: the last animal still keeps P1 in use.
  expect(whereabouts(herd, pads, sweep(), herdAt(150, 210, 220, 230, 240, 250))).toMatchObject({ here: ["p1"], to: ["p2"] });
});

test("the paddock a move left isn't resting while the move finishes, though every animal is out of it", () => {
  expect(whereabouts(herd, pads, sweep(), herdAt(210, 220, 230))).toEqual({ here: [], to: ["p2"], open: [], left: "p1", known: true });
});

test("without a fix, where a move started comes from the decision, then the paddock's own record, else nowhere", () => {
  expect(whereabouts(herd, pads, sweep(), [])).toMatchObject({ here: ["p1"], to: ["p2"] });
  const d = { id: "d", inputs: { from_paddock_id: "p3" } } as unknown as Decision;
  expect(whereabouts(herd, pads, sweep(), [], [d])).toMatchObject({ here: ["p3"], to: ["p2"] });
  const unmarked = [{ ...p1, grazed_until: undefined }, p2, p3];
  expect(whereabouts(herd, unmarked, sweep(), [])).toEqual({ here: [], to: ["p2"], open: [], left: undefined, known: true });
});

test("a second target sent on the way doesn't put the herd in the paddock it never reached", () => {
  const list = [{ ...p1, grazed_until: iso(-3600_000) }, { ...p2, grazed_until: iso(-59_000) }, p3];
  const b = { ...sweep({ target: p3.geometry }) };
  expect(whereabouts({ ...herd, paddock_id: "p3" }, list, b, herdAt(50, 60, 70))).toMatchObject({ here: ["p1"], to: ["p3"] });
});

test("sent on to the same paddock after a stop, the one it is still coming out of is in use to the last animal", () => {
  const list = [{ ...p1, grazed_until: undefined }, p2, p3];
  const ys = [150, 210, 220, 230, 240, 250];
  expect(whereabouts(herd, list, sweep(), herdAt(...ys))).toMatchObject({ here: ["p1"], to: ["p2"] });
  const past = { ...sweep({ stragglers: ["c0"] }), active: bnd(p2.geometry) };
  expect(whereabouts(herd, list, past, herdAt(...ys))).toMatchObject({ here: ["p1"], to: ["p2"] });
  expect(whereabouts(herd, list, sweep(), herdAt(210, 220, 230))).toMatchObject({ here: ["p2"], to: [] });
});

test("a move within one paddock leaves the herd in it", () => {
  const b = sweep({ target: rect(north(300), 200, 100) });
  const list = [{ ...p1, grazed_until: undefined }, p2, p3];
  expect(whereabouts(herd, list, b, herdAt(220, 230, 240))).toEqual({ here: ["p2"], to: [], open: [], known: true });
});

test("a move stopped half way leaves the herd where its collars are, not where the record says", () => {
  const b = sweep({ status: "stopped" });
  expect(whereabouts(herd, pads, b, herdAt(150, 160, 170))).toEqual({ here: ["p1"], to: [], open: ["p2"], known: true });
  expect(whereabouts(herd, pads, { active: b.active, acks: [] }, herdAt(150, 160, 250, 260)).here.sort()).toEqual(["p1", "p2"]);
  // Stopped near the end: the boundary is all but P2, with a small end over P1 that has the herd.
  const end: BoundaryStatus = { active: bnd(rect(north(185), 200, 215)), acks: [], move: move({ status: "stopped" }) };
  expect(spans(end.active!.geometry, pads)).toEqual(["p2"]);
  expect(whereabouts(herd, pads, end, herdAt(188, 190, 195))).toEqual({ here: ["p1"], to: [], open: ["p2"], known: true });
});

test("no fix to go by: the record, unless the herd's boundary isn't over that paddock", () => {
  expect(whereabouts(herd, pads, { active: bnd(both), acks: [] }, []).here).toEqual(["p2"]);
  expect(whereabouts({ ...herd, paddock_id: "p3" }, pads, { active: bnd(p1.geometry), acks: [] }, []).here).toEqual(["p1"]);
});

test("settled, or with no boundary, the record stands; before the boundary loads it is only the record", () => {
  const done: BoundaryStatus = { active: bnd(p2.geometry), acks: [], move: move({ status: "done" }) };
  expect(whereabouts(herd, pads, done, herdAt(210, 220))).toEqual({ here: ["p2"], to: [], open: [], known: true });
  expect(whereabouts(herd, pads, { acks: [] }, [])).toEqual({ here: ["p2"], to: [], open: [], known: true });
  expect(whereabouts(herd, pads, undefined, herdAt(50))).toEqual({ here: ["p2"], to: [], open: [], known: false });
});

test("a move sent for later starts when its first step does", () => {
  const start = iso(3600_000);
  const b: BoundaryStatus = { acks: [], move: move(), staged: [bnd(both, { effective_at: start })] };
  expect(movesAt(b, now)).toBe(start);
  expect(movesAt(b, now + 7200_000)).toBeUndefined();
  // Another boundary staged before it doesn't hide it.
  expect(movesAt({ ...b, staged: [{ ...b.staged![0], id: "sooner", decision_id: "other", effective_at: iso(1000) }, ...b.staged!] }, now)).toBe(start);
  expect(movesAt({ ...b, move: move({ decision_id: "other" }) }, now)).toBeUndefined();
  expect(movesAt(sweep(), now)).toBeUndefined();
});

test("a paddock's word follows the animals, not the send", () => {
  const w = (o: Partial<Whereabouts>): Whereabouts => ({ here: [], to: [], open: [], known: true, ...o });
  const moving = [w({ here: ["p1"], to: ["p2"] })];
  expect(paddockWord({ id: "p1", status: "resting" }, moving)).toBe("herd leaving");
  expect(paddockWord({ id: "p2", status: "grazing" }, moving)).toBe("herd on its way");
  const later = [w({ here: ["p1"], to: ["p2"], later: true })];
  expect(paddockWord({ id: "p1", status: "resting" }, later)).toBe("grazing");
  expect(paddockWord({ id: "p2", status: "grazing" }, later)).toBe("herd due later");
  expect(paddockWord({ id: "p2", status: "grazing" }, [w({ here: ["p2"] })])).toBe("grazing");
  expect(paddockWord({ id: "p3", status: "resting" }, moving)).toBe("resting");
});
