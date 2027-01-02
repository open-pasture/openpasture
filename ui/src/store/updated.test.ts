import { beforeEach, expect, test } from "bun:test";
import { checkUpdated, scriptOf, updated } from "./updated";

const page = (src: string) => `<!doctype html><script>var a</script>\n<script type="module" crossorigin src="${src}"></script><link rel="modulepreload" href="/assets/x.js">`;
beforeEach(() => updated.set(false));

test("the app's script is read from the page, in any order of attributes", () => {
  expect(scriptOf(page("/assets/index-AAAA.js"))).toBe("/assets/index-AAAA.js");
  expect(scriptOf('<script src="/src/main.tsx?t=1" type="module"></script>')).toBe("/src/main.tsx?t=1");
  expect(scriptOf("Bad gateway")).toBeUndefined();
});

test("another script is an update; the same one, or no answer, isn't", async () => {
  const mine = "/assets/index-AAAA.js";
  await checkUpdated(mine, () => Promise.resolve(mine));
  await checkUpdated(mine, () => Promise.resolve(undefined));
  await checkUpdated(mine, () => Promise.reject(new TypeError("Failed to fetch")));
  await checkUpdated(undefined, () => Promise.resolve("/assets/index-BBBB.js"));
  expect(updated.get()).toBe(false);
  await checkUpdated(mine, () => Promise.resolve("/assets/index-BBBB.js"));
  expect(updated.get()).toBe(true);
});
