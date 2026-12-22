import { describe, expect, test } from "bun:test";
import type { SettingsGroup } from "../registry";
import { engineState, grouped, slug, testWords } from "./settings-model";

describe("groups", () => {
  test("everyday groups first, each in its own order, empty ones left out", () => {
    const rows = [
      { id: "server", group: "Advanced", order: 20 },
      { id: "rules", group: "Farm", order: 30 },
      { id: "engine", group: "Advanced", order: 10 },
      { id: "units", group: "Farm", order: 10 },
      { id: "people", group: "People", order: 10 },
    ] satisfies { id: string; group: SettingsGroup; order: number }[];
    expect(grouped(rows).map((g) => [g.group, g.rows.map((r) => r.id)])).toEqual([
      ["Farm", ["units", "rules"]],
      ["People", ["people"]],
      ["Advanced", ["engine", "server"]],
    ]);
  });

  test("a label's link", () => {
    expect(slug("Alerts and texting")).toBe("alerts-and-texting");
    expect(slug("Server")).toBe("server");
    expect(slug("Fit checks")).toBe("fit-checks");
  });
});

describe("decision engines", () => {
  const ok = { available: true, signed_in: true, detail: "ChatGPT sign-in" };
  const no = { available: false, signed_in: false, detail: "Add API key" };
  test("ready, not set up and in use, in words", () => {
    expect(engineState(ok, false)).toEqual({ text: "Ready", tone: "ok" });
    expect(engineState(ok, true)).toEqual({ text: "In use", tone: "ok" });
    expect(engineState(no, false)).toEqual({ text: "Not set up: Add API key", tone: "dim" });
    expect(engineState(no, true)).toEqual({ text: "In use. Not set up: Add API key", tone: "warn" });
    expect(engineState({ available: true, signed_in: false }, false).text).toBe("Not set up");
  });

  test("a trial decision", () => {
    expect(testWords({ ok: true, detail: "STAY", ms: 0 })).toBe("Works. For your farm today it says: stay.");
    expect(testWords({ ok: true, detail: "MOVE (sonnet)", ms: 3210 })).toBe("Works. For your farm today it says: move (sonnet, 3.2 s).");
    expect(testWords({ ok: true, detail: "NEEDS_INFO", ms: 0 })).toContain("needs to know more");
    expect(testWords({ ok: false, detail: "Timed out", ms: 60000 })).toBe("Timed out");
  });
});
