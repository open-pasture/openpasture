// The desktop shell's two side panes: the sidebar ([) and the herd panel (]). A wide window shows
// them beside the view, each open or put away as the farmer left it, kept across reloads. In a
// window too narrow for all three (NARROW) the view keeps the full width and a pane is a drawer
// over it, one at a time, closed to begin with: opening one there never changes what a wide window
// remembers.

import { createSlice } from "../store/slice";

export type Pane = "nav" | "side";
export interface Panes {
  // What a wide window shows.
  nav: boolean;
  side: boolean;
  narrow: boolean;
  // The pane over the view in a narrow window.
  drawer?: Pane;
}

// ---- the rules -----------------------------------------------------------------------------

export const showing = (s: Panes, p: Pane) => (s.narrow ? s.drawer === p : s[p]);
export const opened = (s: Panes, p: Pane): Panes => (showing(s, p) ? s : toggled(s, p));
export const toggled = (s: Panes, p: Pane): Panes =>
  s.narrow ? { ...s, drawer: s.drawer === p ? undefined : p } : { ...s, [p]: !s[p] };
export const shut = (s: Panes): Panes => (s.drawer ? { ...s, drawer: undefined } : s);
// The window crossed the line between narrow and wide: no drawer either way.
export const resized = (s: Panes, narrow: boolean): Panes => (s.narrow === narrow ? s : { ...s, narrow, drawer: undefined });

// ---- on the window -------------------------------------------------------------------------

// bench.css uses the same widths.
const NARROW = "(min-width: 760px) and (max-width: 1099px)";
const KEYS: Record<Pane, string> = { nav: "op.nav", side: "op.side" };
const store = typeof localStorage === "undefined" ? undefined : localStorage;
const query = typeof matchMedia === "function" ? matchMedia(NARROW) : undefined;

export const panes = createSlice<Panes>({
  nav: store?.getItem(KEYS.nav) !== "off",
  side: store?.getItem(KEYS.side) !== "off",
  narrow: !!query?.matches,
});
query?.addEventListener("change", () => panes.set((s) => resized(s, query.matches)));

let kept = panes.get();
panes.subscribe(() => {
  const s = panes.get();
  for (const p of ["nav", "side"] as const) if (s[p] !== kept[p]) store?.setItem(KEYS[p], s[p] ? "on" : "off");
  kept = s;
});

export const openPane = (p: Pane) => panes.set((s) => opened(s, p));
export const togglePane = (p: Pane) => panes.set((s) => toggled(s, p));
// Let the view show: the drawer over it goes (nothing in a wide window).
export const closeDrawer = () => panes.set(shut);
