import { afterEach, expect, test } from "bun:test";
import type { Decision } from "./api";
import { tookEffect } from "./api";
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
