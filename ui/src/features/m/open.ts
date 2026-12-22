// A notification opens the app at "#/map?alert=<id>": the map, flown to that alert and its herd once
// the alert list has it. The service worker hands the URL to an open window the same way.

import type { Alert } from "../../api";
import { alerts } from "../../store/a-engine";
import { store } from "../../store";
import { answerUntil, sheet } from "../../store/m";
import { asksPing } from "../../shell/Desk";
import { focus } from "../a-engine/focus";
import { alertOfHash } from "./links";

// Long enough for the map to come up on a slow phone.
const ANSWER_MS = 10_000;

// A call waiting for an answer opens at its answer, not at a place: the phone's sheet comes up to
// it, and the desktop brings the asks into view.
function show(a: Alert) {
  if (a.kind !== "decision_waiting") return focus(a);
  if (a.herd_id && store.get().herdId !== a.herd_id) store.setHerd(a.herd_id);
  answerUntil.set(Date.now() + ANSWER_MS);
  sheet.patch({ state: "half" });
  asksPing.set((n) => n + 1);
}

function openAlert(id: string) {
  history.replaceState(null, "", "#/map");
  const found = () => alerts.get().list.find((a) => a.id === id);
  const now = found();
  if (now) return show(now);
  // Not loaded yet: wait for the list, a little while.
  const off = alerts.subscribe(() => {
    const a = found();
    if (!a) return;
    off();
    clearTimeout(t);
    show(a);
  });
  const t = setTimeout(off, 15_000);
}

export function startOpen() {
  const check = () => {
    const id = alertOfHash(location.hash);
    if (id) openAlert(id);
  };
  addEventListener("hashchange", check);
  check();
  if ("serviceWorker" in navigator)
    navigator.serviceWorker.addEventListener("message", (e: MessageEvent) => {
      const d = e.data as { type?: string; url?: string } | null;
      if (d?.type !== "open" || !d.url) return;
      const u = new URL(d.url, location.origin);
      if (u.origin === location.origin) location.hash = u.hash.replace(/^#/, "");
    });
}
