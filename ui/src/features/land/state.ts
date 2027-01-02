// What land data the farm has, kept current while it imports, and the land layer the map shows now.

import { land, type LandData, type LandSource } from "../../api/land";
import { store } from "../../store";
import { createSlice } from "../../store/slice";
import type { Step } from "./cells";

export const landData = createSlice<LandData | null>(null);

// The key beside the Layers button while a land layer is on.
export interface LandKey {
  id: string;
  title: string;
  steps: Step[];
  strip?: [from: string, to: string]; // many steps of one scale, side by side, and what its ends are; otherwise a named line each
  note?: string;
  days?: string[]; day?: string; pick?(day: string): Promise<void>;
  today?: string; // the days after it are a forecast
  error?: string;
}
export const landKey = createSlice<LandKey | null>(null);
// What the cell under the pointer (or the last tap) says.
export const landHere = createSlice("");

// What a layer is drawn from: a source's import, or the grass modelled from them.
export type From = LandSource["source"] | "grass";

// Stored and usable, also while a newer copy imports.
export const stored = (d: LandData | null, source: From): boolean => {
  if (!d?.grid) return false;
  if (source === "grass") return !!d.grass;
  return source === "satellite" ? d.satellite.passes > 0 : d.sources.some((s) => s.source === source && !!s.updated_at);
};

let loading: Promise<void> | undefined;
export const loadLand = () =>
  (loading ??= land.status().then((d) => landData.set(d), () => {
    /* offline or no token yet: the next look has it */
  }).finally(() => {
    loading = undefined;
  }));

const TICK_MS = 10_000;
const SETTLED_TICKS = 60;

let started = false;
export function startLand() {
  if (started) return;
  started = true;
  let had = false;
  store.subscribe(() => {
    const have = store.get().ready && !!store.get().state?.farm;
    if (have && !had) void loadLand();
    had = have;
  });
  let ticks = 0;
  setInterval(() => {
    if (!had || document.visibilityState === "hidden") return;
    const d = landData.get();
    const moving = !d || !d.boundary || d.sources.some((s) => s.status === "pending" || s.status === "importing");
    if (moving || ++ticks >= SETTLED_TICKS) {
      ticks = 0;
      void loadLand();
    }
  }, TICK_MS);
}
