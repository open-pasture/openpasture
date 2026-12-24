import { expect, test } from "bun:test";
import type { Alert, Decision } from "../../api";
import { alertOfNotice, stillAsks, takeDown } from "./answer";

const alert = { id: "alr_1", kind: "decision_waiting", herd_id: "h1", targets: [["decision", "d1"], ["paddock", "p2"]] } as unknown as Alert;
const dec = (id: string, status = "proposed", herd_id = "h1") => ({ id, status, herd_id }) as Decision;

test("only the question the notification asked counts as still waiting", () => {
  const s = (decisions: Decision[]) => ({ herdId: "h1", decisionsOf: "h1", decisions });
  expect(stillAsks(alert, s([dec("d1")]))).toBe(true);
  expect(stillAsks(alert, s([dec("d1", "applied")]))).toBe(false);
  // A newer question of the same herd isn't it.
  expect(stillAsks(alert, s([dec("d2"), dec("d1", "rejected")]))).toBe(false);
  expect(stillAsks(alert, s([]))).toBe(false);
});

test("another herd's decisions say nothing about it", () => {
  expect(stillAsks(alert, { herdId: "h2", decisionsOf: "h2", decisions: [dec("d9", "proposed", "h2")] })).toBeUndefined();
  // Switched, with the new herd's still on their way.
  expect(stillAsks(alert, { herdId: "h1", decisions: [] })).toBeUndefined();
  expect(stillAsks(alert, { herdId: "h1", decisionsOf: "h2", decisions: [dec("d9", "proposed", "h2")] })).toBeUndefined();
});

test("a shown notification names its alert by its link", () => {
  expect(alertOfNotice({ url: "/#/map?alert=alr_1" })).toBe("alr_1");
  expect(alertOfNotice({ url: "/#/map" })).toBeUndefined();
  expect(alertOfNotice(undefined)).toBeUndefined();
});

test("only a notification whose alert is resolved comes down", async () => {
  const closed: string[] = [];
  const up = (id: string) => ({ data: { url: `/#/map?alert=${id}` }, close: () => void closed.push(id) });
  const farm: Record<string, string> = { over: "resolved", fresh: "open", listed: "resolved" };
  // `fresh`: an escape newer than the list this app has. `lost`: the farm can't be asked.
  await takeDown([up("over"), up("fresh"), up("lost"), up("listed"), { data: null, close: () => void closed.push("none") }], (id) => id !== "listed", async (id) => {
    if (!farm[id]) throw new Error("offline");
    return { id, status: farm[id] } as Alert;
  });
  expect(closed).toEqual(["over"]);
});
