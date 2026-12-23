// Setup's words and choices, without the map or React (setup.test.ts).

import { ApiError, type AppState, type LonLat, type Polygon } from "../api";
import { signedDistance } from "../geo";

export type Step = "name" | "place" | "paddock" | "herd";
export const STEPS: Step[] = ["name", "place", "paddock", "herd"];
export const STEP_NAME: Record<Step, string> = { name: "Name", place: "Place", paddock: "First paddock", herd: "Herd" };

// Where setup picks up on a load: the first thing the server doesn't have yet.
export function firstStep(s: Pick<AppState, "farm" | "paddocks">): Step {
  if (!s.farm) return "name";
  // The farm was moved away from its only paddock, and the new outline never saved.
  const lost = s.paddocks.length === 1 && farFrom(s.farm.center, s.paddocks[0].geometry);
  return !s.paddocks.length || lost ? "paddock" : "herd";
}

export const stepBefore = (s: Step): Step | undefined => STEPS[STEPS.indexOf(s) - 1];

// Escape while corners are down starts the drawing over; anywhere else it goes back.
export const escapeDoes = (step: Step, corners: number): "restart" | "back" | undefined =>
  step === "paddock" && corners > 0 ? "restart" : stepBefore(step) && "back";

// Zoomed out further than this a click can be miles off, so it moves the map closer instead of
// putting the farm there.
export const PIN_ZOOM = 13;
export const closerZoom = (zoom: number) => Math.min(14, zoom + 4);

export function placeHint(o: { zoom: number; found: boolean; pin: "none" | "seen" | "off"; touch: boolean }): string {
  const click = o.touch ? "Tap" : "Click";
  if (o.pin === "seen") return "The farm goes at the pin. Drag it to move it.";
  if (o.zoom >= PIN_ZOOM) return o.pin === "off" ? `The pin is out of view. ${click} your farm to move it here.` : `${click} your farm on the map.`;
  if (o.found) return `${click} near your farm to get closer.`;
  return `Search a town or address, then ${click.toLowerCase()} your farm on the map.`;
}

// With the map itself focused, keys do what a click does, at a cross in its middle.
export const keysHint = (step: "place" | "paddock"): string =>
  "Arrow keys move the map, + and − zoom. " + (step === "place" ? "Enter puts the pin at the cross." : "Space puts a corner at the cross, Enter finishes.");

// The farm was moved so far from its paddock that the outline is no use there any more.
export const farFrom = (center: LonLat, paddock: Polygon) => signedDistance(center, paddock) < -5000;

// Whole head, at least one.
export function headCount(typed: string): number | undefined {
  const n = /^\d{1,5}$/.test(typed.trim()) ? Number(typed) : 0;
  return n > 0 ? n : undefined;
}

export type Box = [w: number, s: number, e: number, n: number];

// A search that didn't answer: its message is for the farmer.
export class SearchError extends Error {}

const SEARCH_WAIT_MS = 15_000;

// One request to the public Nominatim service, for one submit (its rules: no as-you-type).
export async function findPlace(q: string, lang: string, signal: AbortSignal, ask: typeof fetch = fetch): Promise<Box> {
  const ac = new AbortController();
  const stop = () => ac.abort();
  const timer = setTimeout(stop, SEARCH_WAIT_MS);
  signal.addEventListener("abort", stop, { once: true });
  let hits: { boundingbox: string[] }[];
  try {
    const r = await ask(`https://nominatim.openstreetmap.org/search?format=json&limit=1&q=${encodeURIComponent(q)}`, {
      headers: { "Accept-Language": lang },
      signal: ac.signal,
    });
    if (r.status === 429) throw new SearchError("The map search is busy. Wait a minute and try again.");
    if (!r.ok) throw new SearchError("The map search isn't working right now. You can still find your farm by moving the map.");
    hits = await r.json();
  } catch (e) {
    if (e instanceof SearchError || signal.aborted) throw e;
    throw new SearchError("Couldn't reach the map search. Check the internet connection, or find your farm by moving the map.");
  } finally {
    clearTimeout(timer);
    signal.removeEventListener("abort", stop);
  }
  if (!hits.length) throw new SearchError(`Nothing found for “${q}”. Try the nearest town.`);
  const [s, n, w, e] = hits[0].boundingbox.map(Number);
  return [w, s, e, n];
}

// The record an earlier try saved when its answer got lost: one that is exactly what a try sent. Any
// other was made on another screen, and is not this setup's to change; nor are two just alike, when
// there is no telling which.
export function savedByTry<T extends { id: string }>(saved: readonly T[], tries: readonly Partial<T>[]): T | undefined {
  const same = saved.filter((r) => tries.some((t) => (Object.keys(t) as (keyof T)[]).every((k) => JSON.stringify(r[k]) === JSON.stringify(t[k]))));
  return same.length === 1 ? same[0] : undefined;
}

// Why a token typed at sign-in didn't get in.
export function tokenError(e: unknown): string {
  if (e instanceof ApiError && e.status === 401) return "That token wasn't accepted. Check it and try again.";
  if (e instanceof ApiError && e.status > 0 && e.status < 500) return e.message;
  return "Couldn't reach the farm's server. Check that openpasture is running, then try again.";
}

// Something no token has in it (a space, a curly quote): it can't even be sent.
export const cantBeToken = (typed: string) => /[^\x21-\x7e]/.test(typed);
