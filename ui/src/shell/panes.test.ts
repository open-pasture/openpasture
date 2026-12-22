import { expect, test } from "bun:test";
import { onMap, opened, resized, showing, shut, toggled, type Panes } from "./panes";

const wide: Panes = { nav: true, side: true, narrow: false, map: { on: false, nav: false, side: false } };
const narrow: Panes = { ...wide, narrow: true };

test("a wide window shows each pane as it was left", () => {
  const s = toggled(wide, "side");
  expect([showing(s, "nav"), showing(s, "side")]).toEqual([true, false]);
  expect(showing(opened(s, "side"), "side")).toBe(true);
});

test("a narrow window starts with the view alone, whatever a wide one shows", () => {
  expect([showing(narrow, "nav"), showing(narrow, "side")]).toEqual([false, false]);
});

test("one drawer at a time, and the same toggle closes it", () => {
  const nav = toggled(narrow, "nav");
  expect(nav.drawer).toBe("nav");
  const side = toggled(nav, "side");
  expect([showing(side, "nav"), showing(side, "side")]).toEqual([false, true]);
  expect(toggled(side, "side").drawer).toBeUndefined();
  expect(opened(side, "side")).toBe(side);
});

test("drawers never touch what a wide window remembers", () => {
  const left: Panes = { ...wide, nav: false };
  const s = shut(toggled(toggled(resized(left, true), "nav"), "side"));
  expect(resized(s, false)).toEqual({ ...left, drawer: undefined });
});

test("crossing the width closes the drawer; closing with none open changes nothing", () => {
  expect(resized(toggled(narrow, "side"), false).drawer).toBeUndefined();
  expect(shut(narrow)).toBe(narrow);
  expect(resized(narrow, true)).toBe(narrow);
});

test("the map starts with the farm alone, and keeps its panes apart from the other views'", () => {
  const map = onMap(wide, true);
  expect([showing(map, "nav"), showing(map, "side")]).toEqual([false, false]);
  const open = toggled(map, "side");
  expect(showing(open, "side")).toBe(true);
  const away = onMap(open, false);
  expect([showing(away, "nav"), showing(away, "side")]).toEqual([true, true]);
  expect(showing(onMap(toggled(away, "side"), true), "side")).toBe(true);
  expect(onMap(map, true)).toBe(map);
});
