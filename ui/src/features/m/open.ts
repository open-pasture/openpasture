// A notification opens the app at "#/map?alert=<id>": the map, flown to that alert and its herd once
// the alert list has it. The service worker hands the URL to an open window the same way.

import type { Alert } from "../../api";
import { alertsApi } from "../../api/a-engine";
import { alerts } from "../../store/a-engine";
import { store } from "../../store";
import { answerFor, opened, sheet } from "../../store/m";
import { mapState } from "../../shell/bus";
import { asksPing } from "../../shell/Desk";
import { openPane } from "../../shell/panes";
import { focus } from "../a-engine/focus";
import { alertOfNotice, decisionOf, stillAsks } from "./answer";
import { alertOfHash } from "./links";
import { isPhone } from "./phone";

// Long enough for the map to come up on a slow phone.
const ANSWER_MS = 10_000;
// Long enough to sign in first. After it, whoever is here has gone on to something else.
const WAIT_MS = 10 * 60_000;

// Only the last notification tapped counts.
let turn = 0;

// Runs `look` now and at each change until it says it is done, a newer tap comes, or too long.
function until(subscribe: (f: () => void) => () => void, look: () => boolean) {
  const mine = turn;
  if (look()) return;
  let over = false;
  const off = subscribe(() => {
    if (over || (mine === turn && !look())) return;
    end();
  });
  const t = setTimeout(() => end(), WAIT_MS);
  function end() {
    over = true;
    clearTimeout(t);
    off();
  }
}

// A call waiting for an answer opens at its answer, not at a place: the phone's sheet comes up to
// it, and the desktop brings the asks into view. That very call: one answered meanwhile says so.
async function show(a: Alert) {
  if (a.kind !== "decision_waiting" || !a.herd_id) return focus(a);
  const herdId = a.herd_id;
  const mine = turn;
  if (!location.hash.startsWith("#/map")) location.hash = "#/map";
  answerFor.set({ herdId, until: Date.now() + ANSWER_MS });
  if (store.get().herdId !== herdId) store.setHerd(herdId);
  sheet.patch({ state: "half" });
  // What is on screen can be from before the question was asked.
  await store.refreshHerd();
  if (mine !== turn) return;
  until(store.subscribe, () => {
    // Gone to another herd since: leave them there.
    if (store.get().herdId !== herdId) return true;
    const asks = stillAsks(a, store.get());
    if (asks === undefined) return false;
    opened.set({ herdId, decision: asks ? decisionOf(a) : undefined });
    // Something being drawn has put the map's card away.
    if (!isPhone() && mapState.get().drawing) openPane("side");
    asksPing.set((n) => n + 1);
    return true;
  });
}

function openAlert(id: string) {
  turn++;
  const mine = turn;
  history.replaceState(null, "", "#/map");
  const found = () => alerts.get().list.find((a) => a.id === id);
  // Not loaded yet, or not signed in: wait for the list. Loaded without it: it is over, but the
  // alert itself still says which herd and question it was.
  until(alerts.subscribe, () => {
    const a = found();
    if (a) return void show(a), true;
    if (!alerts.get().loaded) return false;
    alertsApi.get(id).then((a) => (mine === turn ? show(a) : undefined), () => {});
    return true;
  });
}

// A notification still up about something that is over comes down, as far as this browser can: when
// the app hears of it, or next opens.
async function takeDown(over: (alertId: string) => boolean) {
  const reg = await navigator.serviceWorker.getRegistration("/");
  for (const n of (await reg?.getNotifications?.()) ?? []) {
    const id = alertOfNotice(n.data);
    if (id && over(id)) n.close();
  }
}

function startTakingDown() {
  let had: Set<string> | undefined;
  alerts.subscribe(() => {
    const { loaded, list } = alerts.get();
    if (!loaded) return;
    const now = new Set(list.map((a) => a.id));
    const before = had;
    had = now;
    // After the first load, only what was here and went: a new alert's notification can come before
    // the alert itself does.
    if (!before || [...before].some((id) => !now.has(id))) takeDown((id) => !now.has(id) && (!before || before.has(id))).catch(() => {});
  });
}

export function startOpen() {
  const check = () => {
    const id = alertOfHash(location.hash);
    if (id) openAlert(id);
  };
  addEventListener("hashchange", check);
  check();
  if ("serviceWorker" in navigator) {
    startTakingDown();
    navigator.serviceWorker.addEventListener("message", (e: MessageEvent) => {
      const d = e.data as { type?: string; url?: string } | null;
      if (d?.type !== "open" || !d.url) return;
      const u = new URL(d.url, location.origin);
      if (u.origin === location.origin) location.hash = u.hash.replace(/^#/, "");
    });
  }
}
