// The check the open tool last got back, for the map to draw, and the map's context while it is
// up, so a sentence can fly to its cause.

import type { Finding, Polygon } from "../../api";
import type { CheckResult } from "../../api/f";
import type { OverlayCtx } from "../../map/overlays";
import type { ToolFooterProps } from "../../registry";
import { createSlice } from "../../store/slice";
import { causeOf, collarsOf } from "./model";

// `error` when the check couldn't be had: a sender that waits for it stops waiting.
// `key` names the send it is about (presendKey): after a change the old answer stays on the map
// until the new one is in, but it is not an answer to what would go now.
export const presend = createSlice<{ key?: string; result?: CheckResult; error?: string }>({});

export const presendKey = (herdId: string, geometry: Polygon, opts: ToolFooterProps["opts"]) =>
  JSON.stringify([herdId, geometry.coordinates, opts.warn_m ?? null, opts.effective_at ?? null]);

// Whether a send named `key` may go: its own check is in and nothing in it forbids it, or it
// couldn't be had. For the send itself as well as its button: Try again has no button to disable.
export const mayGo = (p: { key?: string; result?: CheckResult; error?: string }, key: string): boolean =>
  p.key === key && (!!p.error || (!!p.result && !p.result.gate?.never.length && !p.result.sweep?.refused?.length));

let map: OverlayCtx | null = null;
let clear: ReturnType<typeof setTimeout> | undefined;

export function attach(ctx: OverlayCtx) {
  map = ctx;
}

export function detach() {
  map = null;
  clearTimeout(clear);
}

// Fly to what a finding is about and ring its animals for a few seconds.
export function flyToCause(f: Finding) {
  const ctx = map;
  if (!ctx) return;
  const pos = ctx.positions();
  const to = causeOf(f, (id) => pos.get(id)?.fix.point);
  if (to) ctx.flyTo(to);
  const ids = collarsOf(f);
  if (!ids.length) return;
  ctx.highlight(ids, f.severity === "critical" ? "red" : "warn");
  clearTimeout(clear);
  clear = setTimeout(() => ctx.highlight([]), 6000);
}
