// What a tapped notification turns out to be about, and which notifications are over. Pure.

import type { Alert, Decision } from "../../api";
import { alertOfHash } from "./links";

// The decision a "waiting for an answer" alert asks about.
export const decisionOf = (a: Alert): string | undefined => a.targets.find(([k]) => k === "decision")?.[1];

// Whether that very decision still waits, going by its herd's decisions; undefined until those are
// the ones read. Another herd's question, or a newer one of the same herd, is not the one asked.
export function stillAsks(a: Alert, s: { herdId?: string; decisionsOf?: string; decisions: readonly Decision[] }): boolean | undefined {
  if (!a.herd_id || s.herdId !== a.herd_id || s.decisionsOf !== a.herd_id) return undefined;
  const id = decisionOf(a);
  return !!id && s.decisions.find((d) => d.herd_id === a.herd_id && d.status === "proposed")?.id === id;
}

// The alert a shown notification is about, from the link it opens (public/sw.js).
export function alertOfNotice(data: unknown): string | undefined {
  const url = (data as { url?: unknown } | null | undefined)?.url;
  return typeof url === "string" && url.includes("#") ? alertOfHash(url.slice(url.indexOf("#"))) : undefined;
}
