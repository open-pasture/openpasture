// What openpasture can truthfully say it is doing with a herd, from what the collars and the
// server report. Holding needs a boundary in effect and every collar on duty applying it; anything
// short of that has its own words. Pure: no React, no store.

import type { Alert, BoundaryStatus, Collar, Decision, Move, Paddock } from "../api";
import { inside } from "../geo";
import { ackLine, nextStaged } from "../store/boundary";
import { movesAt, spans } from "./where";

// A collar that hasn't reported in this long reads as quiet.
export const QUIET_MS = 60 * 60_000;
// A move waits while half the herd's collars have sent nothing for this long (docs/API.md, Moves).
const FRESH_MS = 10 * 60_000;
const DAY_MS = 24 * 3600_000;
// A boundary some collars still don't have after this long is no longer just on its way.
const SENT_MS = 10 * 60_000;
// Past then, a boundary this share of the collars apply is holding the herd but for a collar or two.
const MOST = 0.8;

export type PilotState =
  // What the collars hold hasn't loaded, so nothing is said of it.
  | { k: "checking" }
  | { k: "no-collars" }
  | { k: "parked"; n: number }
  | { k: "silent" }
  // `at`: sent for later. `begun`: its first step has gone out. `paused`: half the collars or more
  // are silent, so the move waits for them.
  | { k: "moving"; at?: string; begun: boolean; paused: boolean }
  | { k: "deciding" }
  | { k: "unfenced"; n: number }
  // The first boundary, sent for later: `n` of `of` collars have it stored.
  | { k: "staged"; at?: string; n: number; of: number }
  // In effect, but only `n` of `of` collars apply it. `late`: for some time now.
  | { k: "sent"; n: number; of: number; places: string[]; late: boolean }
  // The collars apply it, but most of the herd is outside it.
  | { k: "outside"; n: number }
  | { k: "holding"; places: string[] };

export interface PilotFacts {
  herdId: string;
  // The herd's boundary status, undefined until it has loaded; `collarsRead` the same for collars.
  boundary: BoundaryStatus | undefined;
  collarsRead: boolean;
  // The herd's collars, parked ones and removed animals' left out, and how many are parked.
  collars: readonly Collar[];
  parked: number;
  decisions: readonly Decision[];
  alerts: readonly Alert[];
  paddocks: readonly Paddock[];
  // The paddocks its collars put it in (shell/where.ts).
  here: readonly string[];
  now: number;
}

const heardWithin = (c: Collar, ms: number, now: number) => !!c.last_seen && now - Date.parse(c.last_seen) <= ms;

const fixedWithin = (c: Collar, ms: number, now: number) => !!c.last_fix && now - Date.parse(c.last_fix.at) <= ms;

export function pilotState(f: PilotFacts): PilotState {
  const { boundary: b, collars, now } = f;
  if (!f.collarsRead || !b) return { k: "checking" };
  if (!collars.length) return f.parked ? { k: "parked", n: f.parked } : { k: "no-collars" };
  // A collar out on its own boundary doesn't hold the herd's until its animal is back.
  const away = new Set((b.escapes ?? []).filter((e) => e.status === "returning").map((e) => e.collar_id));
  const reported = collars.some((c) => c.last_seen);
  if (f.alerts.some((a) => a.kind === "herd_silent" && a.herd_id === f.herdId && a.status !== "resolved")) return { k: "silent" };
  if (reported && !collars.some((c) => heardWithin(c, QUIET_MS, now))) return { k: "silent" };
  if (b.move?.status === "sweeping") {
    // As the server counts them (op-ingest moves.rs): by position, over the collars still with the
    // move, without the ones it left behind or that are being walked back.
    const move = b.move;
    // With the move: a fix no older than a day when it started, however long ago that was.
    const since = now - Date.parse(move.started_at) + DAY_MS;
    const with_it = collars.filter((c) => !away.has(c.id) && !move.stragglers.includes(c.id) && fixedWithin(c, since, now));
    const quiet = with_it.filter((c) => !fixedWithin(c, FRESH_MS, now)).length;
    return { k: "moving", at: movesAt(b, now), begun: move.step > 0, paused: quiet > 0 && quiet * 2 >= with_it.length };
  }
  if (f.decisions.some((d) => d.status === "running" && d.herd_id === f.herdId)) return { k: "deciding" };

  const held = collars.filter((c) => !away.has(c.id));
  const line = ackLine(b, new Set(held.map((c) => c.id)));
  if (!b.active) {
    const next = nextStaged(b);
    return next ? { k: "staged", at: next.effective_at, n: line?.n ?? 0, of: held.length } : { k: "unfenced", n: collars.length };
  }
  // Every animal is out, each being walked back on its own.
  if (!held.length) return { k: "outside", n: collars.length };
  // What the boundary covers, and where the herd is in it when that is a small end of it.
  const places = [...new Set([...spans(b.active.geometry, f.paddocks), ...f.here])];
  const since = Date.parse(b.active.effective_at ?? b.active.created_at);
  if (!line || line.n < line.of) return { k: "sent", n: line?.n ?? 0, of: held.length, places, late: now - since > SENT_MS };
  const out = collars.filter((c) => c.state === "outside").length;
  if (out * 2 > collars.length) return { k: "outside", n: out };
  return { k: "holding", places };
}

// The dot beside the line. live: the fence is up. busy: something is under way. warn: it needs a
// look. idle: nothing is being held.
export type Tone = "live" | "busy" | "warn" | "idle";
export function toneOf(s: PilotState): Tone {
  switch (s.k) {
    case "holding": return "live";
    case "moving": return s.paused ? "warn" : "busy";
    case "deciding": return "busy";
    case "sent": return !s.late ? "busy" : s.n >= s.of * MOST ? "live" : "warn";
    case "silent": case "outside": return "warn";
    default: return "idle";
  }
}

// ---- the herd's bar ---------------------------------------------------------------------

export interface Vital { k: "in" | "near" | "out" | "heard" | "quiet"; word: string; ids: string[] }

// The herd's collars as groups: inside, near the edge, outside, reporting with no fence to be
// inside of (or no fix since it changed), and quiet (not heard from).
export function vitalsOf(collars: readonly Collar[], now: number): Vital[] {
  const out: Vital[] = [
    { k: "in", word: "in", ids: [] }, { k: "near", word: "near", ids: [] }, { k: "out", word: "out", ids: [] },
    { k: "heard", word: "reporting", ids: [] }, { k: "quiet", word: "quiet", ids: [] },
  ];
  const at = { inside: 0, warning: 1, outside: 2, unknown: 3 } as const;
  for (const c of collars) out[heardWithin(c, QUIET_MS, now) ? at[c.state] : 4].ids.push(c.id);
  return out.filter((g) => g.ids.length > 0);
}

// ---- a move under way --------------------------------------------------------------------

// The herd's collars by where the move has them: inside where it is going, still on the way, or
// not known (`quiet`: no fix as fresh as the server moves the herd on). One left behind (`behind`)
// or being walked back on its own (`away`) isn't in any of them: neither is with the move.
export function crossing(move: Pick<Move, "target">, collars: readonly Collar[], behind: readonly string[], away: readonly string[], now: number): { across: string[]; walking: string[]; quiet: string[] } {
  const across: string[] = [], walking: string[] = [], quiet: string[] = [];
  for (const c of collars) {
    if (behind.includes(c.id) || away.includes(c.id)) continue;
    (!fixedWithin(c, FRESH_MS, now) ? quiet : inside(c.last_fix!.point, move.target) ? across : walking).push(c.id);
  }
  return { across, walking, quiet };
}

// ---- when nothing is asked ---------------------------------------------------------------

// The line under the pilot when there is nothing for the farmer to answer. `at` has the clock time
// a move is sent for. Undefined where the pilot line already says what is wrong or what comes next.
export function calmLine(s: PilotState, f: {
  collars: readonly Collar[]; boundary: BoundaryStatus | undefined; behind: readonly string[];
  name: (collarId: string) => string; at?: string; now: number;
}): { text: string; rest: boolean } | undefined {
  if (toneOf(s) === "warn" || (toneOf(s) === "idle" && s.k !== "staged")) return undefined;
  const say = (text: string) => ({ text, rest: false });
  const by = new Map(f.collars.map((c) => [c.id, c] as const));
  const returning = (f.boundary?.escapes ?? []).filter((e) => e.status === "returning" && by.has(e.collar_id)).map((e) => e.collar_id);
  const lost = returning.filter((id) => !heardWithin(by.get(id)!, FRESH_MS, f.now));
  if (lost.length) return say(`Can't hear ${lost.length === 1 ? `${f.name(lost[0])}'s collar` : `${lost.length} of the collars that are out`} right now.`);
  // Outside, and neither left behind by the move nor being brought back.
  const outside = f.collars.filter((c) => c.state === "outside" && heardWithin(c, QUIET_MS, f.now) && !returning.includes(c.id) && !f.behind.includes(c.id));
  if (outside.length) return say(`${outside.length === 1 ? `${f.name(outside[0].id)} is` : `${outside.length} are`} outside the boundary. openpasture is watching.`);
  const back = returning.length ? `bringing ${returning.length === 1 ? f.name(returning[0]) : returning.length} back` : undefined;
  if (s.k === "moving") {
    if (s.at && !back) return { text: `Nothing needs you. The move starts at ${f.at ?? "its time"}.`, rest: true };
    if (!s.begun && !back) return say("Getting the move ready. Nothing to do yet.");
    if (f.behind.length) return say(`${f.behind.length} left behind. openpasture is moving the rest.`);
    if (s.begun && !s.at) return say(`openpasture is moving them${back ? ` and ${back}` : " along"}. Nothing to do yet.`);
  }
  if (back) return say(`openpasture is ${back}. Nothing to do yet.`);
  if (s.k === "sent") {
    const missing = s.of - s.n;
    return say(s.late ? `${missing} ${missing === 1 ? "collar hasn't" : "collars haven't"} taken the boundary yet.` : "The boundary is on its way to the collars. Nothing to do yet.");
  }
  return { text: "Nothing needs you", rest: true };
}
