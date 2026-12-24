import { expect, test } from "bun:test";
import type { CheckResult } from "../../api/f";
import { mayGo } from "./state";

const result = (extra: object = {}) => ({ findings: [], ...extra }) as unknown as CheckResult;

test("a send goes only on its own check", () => {
  expect(mayGo({ key: "a", result: result() }, "a")).toBe(true);
  // Changed since: what was checked is not what would go.
  expect(mayGo({ key: "a", result: result() }, "b")).toBe(false);
  expect(mayGo({ key: "a" }, "a")).toBe(false);
  // It couldn't be had: the server's own gate still stands.
  expect(mayGo({ key: "a", error: "offline" }, "a")).toBe(true);
  expect(mayGo({ key: "a", result: result({ gate: { never: ["no_go"] } }) }, "a")).toBe(false);
  expect(mayGo({ key: "a", result: result({ sweep: { refused: [{ code: "crosses_road" }] } }) }, "a")).toBe(false);
});
