import { afterEach, expect, test } from "bun:test";
import type { Decision } from "./api";
import { api, tookEffect } from "./api";
import { store } from "./store";

globalThis.localStorage ??= { getItem: () => null, setItem() {}, removeItem() {} } as unknown as Storage;
const real = globalThis.fetch;
afterEach(() => void (globalThis.fetch = real));

test("another herd's decisions never stand under this one's name, even when its own can't be read", async () => {
  const said: Decision[] = [{ id: "dec_a", herd_id: "a", status: "proposed" } as Decision];
  globalThis.fetch = (async (u: string) => Response.json(String(u).includes("/api/decisions") ? said : [])) as unknown as typeof fetch;
  store.setHerd("a");
  await store.refreshHerd();
  expect(store.get().decisions).toEqual(said);
  globalThis.fetch = (async () => { throw new TypeError("offline"); }) as unknown as typeof fetch;
  store.setHerd("b");
  expect(store.get().decisions).toEqual([]);
  await store.refreshHerd();
  expect(store.get()).toMatchObject({ herdId: "b", decisions: [] });
  expect(store.get().decisionsOf).toBeUndefined();
});

test("an approval whose send failed is an error to whoever gave it", () => {
  const d = { id: "d", status: "failed", error: "The boundary was not sent: no collars." } as Decision;
  expect(() => tookEffect(d)).toThrow("no collars");
  expect(tookEffect({ ...d, status: "applied" })).toMatchObject({ status: "applied" });
});

for (const failed of [true, false]) {
  test(`switching back ignores a late refresh whose decision read ${failed ? "failed" : "succeeded"}`, async () => {
    const move = (herd_id: string, id: string) => ({ herd_id, id, status: "proposed" }) as Decision;
    const original = { decisions: api.decisions, boundary: api.boundary };
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => { finish = resolve; });
    globalThis.fetch = (async () => Response.json([])) as unknown as typeof fetch;
    try {
      api.decisions = async () => [];
      await store.setHerd("a");
      // A's boundary is still loading when B's decisions arrive.
      let reject!: () => void;
      const delayed = new Promise<Decision[]>((_, fail) => { reject = () => fail(new Error("offline")); });
      api.decisions = () => failed ? delayed : Promise.resolve([move("a", "old")]);
      api.boundary = async () => { await pending; throw new Error("offline"); };
      const earlier = store.refreshHerd();
      api.boundary = original.boundary;
      api.decisions = async (herd) => herd ? [move(herd, "current")] : [];
      await store.setHerd("b");
      expect(store.get().decisions[0]?.herd_id).toBe("b");
      if (failed) {
        reject();
        await delayed.catch(() => {});
      }
      await store.setHerd("a");
      finish();
      await earlier;
      expect(store.get().decisions).toEqual([move("a", "current")]);
    } finally {
      finish();
      Object.assign(api, original);
    }
  });
}
