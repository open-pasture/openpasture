import { expect, test } from "bun:test";
import type { Boundary, BoundaryStatus, Collar, Herd, Move, Paddock, Polygon } from "../../api";
import { rect } from "../../geo";
import { covers, moveOffer, type MoveFacts } from "./move";

const NOW = Date.now();
const iso = (ms: number) => new Date(ms).toISOString();
const pad = (id: string, geometry: Polygon): Paddock => ({ id, name: id.toUpperCase(), geometry, area_ha: 4, status: "resting", created_at: iso(NOW) });
const g1 = rect([-96.48, 38.588], 200, 200), g2 = rect([-96.48, 38.5898], 200, 200);
const p1 = pad("p1", g1), p2 = pad("p2", g2);
const herd: Herd = { id: "h", name: "Herd 1", species: "cattle", count: 6, paddock_id: "p1", autonomy: "propose", timer_minutes: 60, created_at: iso(NOW) };
const bound = (geometry: Polygon, effective_at?: string): Boundary => ({ id: "b", herd_id: "h", version: 1, geometry, warn_m: 5, hysteresis_m: 1, effective_at, decision_id: "d", created_at: iso(NOW) });
const moving = (target: Polygon, step = 1): Move => ({ id: "m", herd_id: "h", decision_id: "d", target, status: "sweeping", step, remaining_m: 10, stragglers: [], started_at: iso(NOW), updated_at: iso(NOW) });
const worn = (o: Partial<Collar> = {}): Collar => ({ id: "c", name: "c", herd_id: "h", state: "inside", ...o });
const status = (b: Partial<BoundaryStatus>): BoundaryStatus => ({ acks: [], ...b });
const applied = { herd_id: "h", collar_id: "c", version: 1, status: "applied", at: iso(NOW) } as BoundaryStatus["acks"][number];
const facts = (o: Partial<MoveFacts> = {}): MoveFacts => ({
  paddock: p2, paddocks: [p1, p2], herd, many: false, collars: [worn()], collarsRead: true, boundary: status({ active: bound(g1) }), up: true, now: NOW, at: () => "07:00", ...o,
});
const why = (o: Partial<MoveFacts>) => {
  const m = moveOffer(facts(o));
  return m?.k === "why" ? m.text : undefined;
};

test("names the herd, where it is and where it goes", () => {
  expect(moveOffer(facts())).toEqual({ k: "send", button: "Move herd here", question: "Move Herd 1 from P1 to P2?", yes: "Move" });
  expect(moveOffer(facts({ many: true }))).toMatchObject({ button: "Move Herd 1 here" });
  expect(moveOffer(facts({ herd: { ...herd, paddock_id: undefined }, boundary: status({}) }))).toMatchObject({ button: "Move herd here", question: "Move Herd 1 to P2?" });
});

test("fences a herd where it stands when nothing holds it", () => {
  expect(moveOffer(facts({ paddock: p1, boundary: status({}) }))).toEqual({ k: "send", button: "Fence herd here", question: "Fence Herd 1 in P1?", yes: "Fence" });
  expect(moveOffer(facts({ paddock: p1, boundary: status({}), many: true }))).toMatchObject({ button: "Fence Herd 1 here" });
});

test("a herd held in part of the paddock can have all of it", () => {
  expect(moveOffer(facts({ paddock: p1, boundary: status({ active: bound(rect([-96.48, 38.588], 200, 60)) }) }))).toMatchObject({ button: "Give herd the whole paddock", question: "Give Herd 1 all of P1?" });
});

test("says why there is nothing to do", () => {
  expect(moveOffer(facts({ herd: undefined }))).toBeUndefined();
  expect(moveOffer(facts({ boundary: undefined }))).toBeUndefined(); // not loaded yet
  expect(moveOffer(facts({ collars: [], collarsRead: false }))).toBeUndefined();
  expect(why({ collars: [] })).toContain("no collars on");
  expect(why({ collars: [worn({ parked_at: iso(NOW) }), worn({ herd_id: "other" })] })).toContain("no collars on");
  expect(why({ up: false })).toStartWith("Offline.");
  expect(why({ paddock: p1, boundary: status({ active: bound(g1), acks: [applied] }) })).toBe("Herd 1 is fenced in here.");
  expect(why({ boundary: status({ active: bound(g1), move: moving(g2) }) })).toBe("Herd 1 is being moved here now.");
  expect(why({ boundary: status({ active: bound(g1), move: moving(g2, 0) }) })).toBe("The move here starts when Herd 1's collars report.");
  expect(why({ paddock: p1, boundary: status({ active: bound(g1), move: moving(g2) }) })).toContain("on another move");
  // Set for later: a fence staged on its own, and a move whose first step waits.
  const soon = iso(NOW + 3_600_000);
  expect(why({ boundary: status({ active: bound(g1), staged: [bound(g2, soon)] }) })).toBe("Herd 1's fence is set to switch to P2 at 07:00.");
  expect(why({ boundary: status({ active: bound(g1), move: moving(g2), staged: [{ ...bound(g1, soon), decision_id: "old" }, bound(rect([-96.48, 38.588], 200, 400), soon)] }) })).toBe("Herd 1 is set to start moving here at 07:00.");
  const crossed: Polygon = { type: "Polygon", coordinates: [g2.coordinates[0], rect([-96.481, 38.59], 200, 50).coordinates[0]] };
  expect(why({ paddock: { ...p2, geometry: crossed } })).toContain("Reshape it first");
});

test("a fence is only called one once the collars apply it and the herd is in it", () => {
  expect(why({ paddock: p1 })).toBe("Herd 1's fence here is sent. 0 of 1 collars have it on.");
  const two = [worn(), worn({ id: "c2" })];
  expect(why({ paddock: p1, collars: two, boundary: status({ active: bound(g1), acks: [applied] }) })).toBe("Herd 1's fence here is sent. 1 of 2 collars have it on.");
  expect(why({ paddock: p1, collars: [worn({ state: "outside" })], boundary: status({ active: bound(g1), acks: [applied] }) })).toContain("most of the herd is outside");
});

test("a move that ended leaves the paddock open to send again", () => {
  expect(moveOffer(facts({ boundary: status({ active: bound(g1), move: { ...moving(g2), status: "stopped" } }) }))?.k).toBe("send");
});

test("how much of a paddock a boundary takes in", () => {
  // Exclusions cut holes; the outer edge is what counts.
  const holed: Polygon = { type: "Polygon", coordinates: [g1.coordinates[0], rect([-96.4795, 38.5885], 100, 100).coordinates[0]] };
  expect(covers(holed, g1)).toBe("all");
  expect(covers(g1, g2)).toBe("none");
  expect(covers(undefined, g1)).toBe("none");
  // The same area and the same middle, but half the paddock is outside it.
  expect(covers(rect([-96.4811487, 38.5884494], 400, 100), g1)).toBe("none");
  expect(covers(rect([-96.48, 38.588], 200, 100), g1)).toBe("part");
  // Both paddocks in one boundary is not this paddock.
  expect(covers(rect([-96.48, 38.588], 200, 400), g1)).toBe("none");
});

test("a move stopped on the way: the question names where the animals are, not where they were sent", () => {
  const p3 = pad("p3", rect([-96.476, 38.588], 200, 200));
  const at = worn({ last_fix: { at: iso(NOW), point: [-96.48, 38.588], accuracy_m: 3 } as Collar["last_fix"] });
  const both = rect([-96.48, 38.5889], 200, 400);
  const o = facts({ paddock: p3, paddocks: [p1, p2, p3], herd: { ...herd, paddock_id: "p2" }, collars: [at], boundary: status({ active: bound(both), move: { ...moving(g2), status: "stopped" } }) });
  expect(moveOffer(o)).toMatchObject({ question: "Move Herd 1 from P1 to P3?" });
});
