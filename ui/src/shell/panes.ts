// The desktop shell's two side panes: the sidebar ([) and the herd panel (]). A wide window shows
// them beside the view, each open or put away as the farmer left it, kept across reloads. In a
// window too narrow for all three (NARROW) the view keeps the full width and a pane is a drawer
// over it, one at a time, closed to begin with: opening one there never changes what a wide window
// remembers. The map is the home screen and has the farm to itself: there both panes start put away,
// with a card over the map in their place (Home.tsx), and what is opened there is remembered apart.

import { createSlice } from "../store/slice";

export type Pane = "nav" | "side";
export interface Panes {
  // What a wide window shows.
  nav: boolean;
  side: boolean;
  narrow: boolean;
  // On the map: what a wide window shows there instead. Kept while another view shows.
  map: { on: boolean; nav: boolean; side: boolean };
  // The pane over the view in a narrow window.
  drawer?: Pane;
}

// ---- the rules -----------------------------------------------------------------------------

export const showing = (s: Panes, p: Pane) => (s.narrow ? s.drawer === p : s.map.on ? s.map[p] : s[p]);
export const opened = (s: Panes, p: Pane): Panes => (showing(s, p) ? s : toggled(s, p));
export const toggled = (s: Panes, p: Pane): Panes =>
  s.narrow ? { ...s, drawer: s.drawer === p ? undefined : p } : s.map.on ? { ...s, map: { ...s.map, [p]: !s.map[p] } } : { ...s, [p]: !s[p] };
export const shut = (s: Panes): Panes => (s.drawer ? { ...s, drawer: undefined } : s);
// The window crossed the line between narrow and wide: no drawer either way.
export const resized = (s: Panes, narrow: boolean): Panes => (s.narrow === narrow ? s : { ...s, narrow, drawer: undefined });
export const onMap = (s: Panes, on: boolean): Panes => (s.map.on === on ? s : { ...s, map: { ...s.map, on } });

// ---- on the window -------------------------------------------------------------------------

// bench.css uses the same widths.
const NARROW = "(min-width: 760px) and (max-width: 1099px)";
const KEYS: Record<Pane, string> = { nav: "op.nav", side: "op.side" };
const MAP_KEYS: Record<Pane, string> = { nav: "op.map.nav", side: "op.map.side" };
const store = typeof localStorage === "undefined" ? undefined : localStorage;
const query = typeof matchMedia === "function" ? matchMedia(NARROW) : undefined;

export const panes = createSlice<Panes>({
  nav: store?.getItem(KEYS.nav) !== "off",
  side: store?.getItem(KEYS.side) !== "off",
  narrow: !!query?.matches,
  map: { on: false, nav: store?.getItem(MAP_KEYS.nav) === "on", side: store?.getItem(MAP_KEYS.side) === "on" },
});
query?.addEventListener("change", () => panes.set((s) => resized(s, query.matches)));

let kept = panes.get();
panes.subscribe(() => {
  const s = panes.get();
  for (const p of ["nav", "side"] as const) {
    if (s[p] !== kept[p]) store?.setItem(KEYS[p], s[p] ? "on" : "off");
    if (s.map[p] !== kept.map[p]) store?.setItem(MAP_KEYS[p], s.map[p] ? "on" : "off");
  }
  kept = s;
});

export const showingMap = (on: boolean) => panes.set((s) => onMap(s, on));
export const openPane = (p: Pane) => panes.set((s) => opened(s, p));
export const togglePane = (p: Pane) => panes.set((s) => toggled(s, p));
// Let the view show: the drawer over it goes (nothing in a wide window).
export const closeDrawer = () => panes.set(shut);
