// Between the desktop shell and the map. The herd panel and the paddock list sit outside the map
// view, so they ask it for things here; the map answers when it is showing, or when it next
// loads, and says here what it is doing.

import { createSlice } from "../store/slice";
import { closeDrawer } from "./panes";

export type MapAsk =
  // `act`: with its question open (fence the herd there), not only its sheet. `still`: the map stays
  // where it is (the paddock was just drawn there).
  | { k: "paddock"; id: string; act?: boolean; still?: boolean }
  | { k: "collar"; id: string }
  | { k: "collars"; ids: string[] }
  | { k: "hover"; id?: string }
  | { k: "hoverPaddock"; id?: string }
  | { k: "change" };

// The newest ask, numbered so the same one twice is two asks. The map clears it once done.
export const mapAsk = createSlice<{ n: number; ask: MapAsk } | null>(null);
let n = 0;
export const ask = (a: MapAsk) => {
  mapAsk.set({ n: ++n, ask: a });
  // What was asked for shows on the map, so a pane over it goes. Hovering only lights things.
  if (a.k !== "hover" && a.k !== "hoverPaddock") closeDrawer();
};

// Pinged to open the herd panel's Add collar form (its name field), from wherever says a herd has
// no collars.
export const addCollar = createSlice(0);

// What the map tells the shell: whether it is mounted, whether a proposal is being changed, the
// paddock whose sheet is open and the one under the pointer. `drawing`: a tool, a changed proposal
// or a reshaped paddock has the map.
export const mapState = createSlice<{ on: boolean; changing: boolean; drawing: boolean; paddock?: string; hoverPaddock?: string }>({ on: false, changing: false, drawing: false });
