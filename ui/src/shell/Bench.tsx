// The desktop app: a rail of views down the left, the view's sidebar beside it (the farm's
// paddocks unless the view brings its own), the open views as tabs over the one showing, the herd
// panel on the right and a status line along the foot. A window too narrow for all of it keeps the
// view full width, with the sidebar and the herd panel sliding over it (panes.ts). The map is home:
// the farm fills the window, with a card over it for the herd panel's part (Home.tsx). Phones keep the
// one-column shell in App.

import { Suspense, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type MouseEvent } from "react";
import { guarded, keyOwner, shortcuts, sidebars, topbar, type ViewItem } from "../registry";
import { store, useStore } from "../store";
import { ackLine } from "../store/boundary";
import { summarize, undrawn } from "../store/live";
import { useMe } from "../store/me";
import { pageHash, pageKeys } from "../features/k-animals/herd";
import { isPhone } from "../features/m/phone";
import { age, typing, useNow } from "../util";
import { Icon, Mark } from "../ui";
import { ackWords } from "../views/ack";
import { HerdPanel } from "../views/HerdPanel";
import { ask, mapState } from "./bus";
import { alerts, loadAlerts } from "../store/a-engine";
import { asksOf } from "./asks";
import { vitalsOf, type Vital } from "./pilot";
import { asksPing, Desk, PilotStatus } from "./Desk";
import { FarmHead, FarmSidebar, HerdSwitch } from "./Farm";
import { closeDrawer, openPane, panes, showing, showingMap, togglePane, type Pane } from "./panes";
import { close, hashOf, prune, tabs, visit, type Tab } from "./tabs";
import { UpdateButton } from "./UpdateButton";
import { allSimulated, collarCount } from "../sim";
import "../styles/bench.css";

// Either side shown or put away: [ the sidebar, ] the herd panel (on a view that has one).
const hasPanel = () => !!document.getElementById(PANE_ID.side) || !panes.get().narrow;
shortcuts.register({ id: "bench-nav", key: "[", when: () => !isPhone(), run: () => togglePane("nav") });
shortcuts.register({ id: "bench-side", key: "]", when: () => !isPhone() && hasPanel(), run: () => togglePane("side") });

const PANE_ID: Record<Pane, string> = { nav: "pane-nav", side: "pane-side" };
const TOGGLE_ID: Record<Pane, string> = { nav: "toggle-nav", side: "toggle-side" };

export function Bench({ nav, cur, view, rest }: { nav: ViewItem[]; cur: ViewItem | undefined; view: string; rest: string }) {
  const shownRest = cur?.id === view ? rest : "";
  const navKey = nav.map((v) => v.id).join();
  useEffect(() => {
    if (cur) visit(cur.id, shownRest);
  }, [cur?.id, shownRest]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (nav.length) prune((id) => nav.some((v) => v.id === id));
  }, [navKey]); // eslint-disable-line react-hooks/exhaustive-deps
  // Once the app has drawn, every view's and sidebar's code comes down while nothing else is
  // asked of it: a tab then opens at once, not behind slow requests the open view made.
  useEffect(() => {
    const idle = (f: () => void) => ("requestIdleCallback" in window ? requestIdleCallback(f, { timeout: 4000 }) : setTimeout(f, 1500));
    idle(() => [...nav, ...sidebars.list()].forEach((x) => void x.preload?.().catch(() => {})));
  }, [navKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const open = panes.use((s) => showing(s, "side"));
  const navOpen = panes.use((s) => showing(s, "nav"));
  const narrow = panes.use((s) => s.narrow);
  const drawer = panes.use((s) => s.drawer);
  const panel = !!cur && cur.side !== false;
  const home = cur?.id === "map";
  useLayoutEffect(() => showingMap(home), [home]);
  // One view open and nothing beside it: no tabs to choose from, so no bar for them.
  const bare = tabs.use((l) => l.length < 2) && home && (narrow || (!navOpen && !open));
  useDrawer(drawer);
  // Going anywhere, from a drawer or past it, shows the place (or the asks someone came for).
  useEffect(() => {
    if (asksNext && !home) openPane("side");
    else closeDrawer();
    asksNext = false;
  }, [cur?.id, shownRest]);

  // In a narrow window both panes stay mounted, out of sight and out of reach, so they can slide.
  return (
    <div className="bench" data-home={home || undefined} data-bare={bare || undefined}>
      <Rail nav={nav} cur={cur} />
      {(navOpen || narrow) && cur && <Sidebar view={cur} rest={shownRest} away={!navOpen} />}
      <div className="bmain">
        {!bare && <Tabs nav={nav} cur={cur} panel={panel} />}
        {narrow && panel && !home && <NowBar covered={!!drawer} />}
        <main inert={!!drawer}>
          <Suspense fallback={null}>
            {cur && <div key={cur.id} className="bview">{guarded(cur.id, <cur.View rest={shownRest} />)}</div>}
          </Suspense>
        </main>
      </div>
      {narrow && <div className="bscrim" data-on={drawer ? "" : undefined} onClick={closeDrawer} aria-hidden="true" />}
      {panel && (open || narrow) && <Side away={!open} />}
      <Status home={home} />
    </div>
  );
}

// A drawer takes the focus when it opens and gives it back when it goes. Esc leaves a text field
// first, then closes the drawer, before anything under it hears the key; a map tool's key starts
// the tool, so the drawer gets out of its way.
function useDrawer(drawer: Pane | undefined) {
  useEffect(() => {
    if (!drawer) return;
    const pane = document.getElementById(PANE_ID[drawer]);
    const from = document.activeElement;
    pane?.focus({ preventScroll: true });
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        if (typing(e)) pane?.focus({ preventScroll: true });
        else closeDrawer();
      } else if (!typing(e) && !e.ctrlKey && !e.metaKey && !e.altKey && keyOwner(e.key)?.startsWith("tools ")) closeDrawer();
    };
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("keydown", key);
      const at = document.activeElement;
      // Focus has already gone somewhere on purpose (search, the view's link in the rail).
      if (at && at !== document.body && !pane?.contains(at)) return;
      const to = from instanceof HTMLElement && from !== document.body && from.isConnected && !from.closest("[inert]") ? from : document.getElementById(TOGGLE_ID[drawer]);
      to?.focus({ preventScroll: true });
    };
  }, [drawer]);
}

// ---- sidebar ----------------------------------------------------------------------------

// The view's own sidebar, else the farm's, under the herd it is about (or the farm's name, over a
// view that isn't about one herd).
function Sidebar({ view, rest, away }: { view: ViewItem; rest: string; away: boolean }) {
  const own = sidebars.use().find((s) => s.id === view.id);
  return (
    <aside className="bside" id={PANE_ID.nav} tabIndex={-1} inert={away} data-away={away || undefined} aria-label={`${view.label} sidebar`}>
      {view.side === false ? <FarmHead /> : <HerdSwitch />}
      <div key={view.id} className="bsbody">
        <Suspense fallback={null}>
          {own ? guarded(`sidebar:${view.id}`, <own.Sidebar rest={rest} />) : guarded("sidebar:farm", <FarmSidebar />)}
        </Suspense>
      </div>
    </aside>
  );
}

// ---- rail -------------------------------------------------------------------------------

function Rail({ nav, cur }: { nav: ViewItem[]; cur: ViewItem | undefined }) {
  const list = tabs.use((v) => v);
  const items = topbar.use().filter((t) => !t.at);
  // A view goes back to where its tab was; the view showing goes back to its start.
  const href = (v: ViewItem) => {
    const t = list.find((t) => t.view === v.id);
    return t && v.id !== cur?.id ? hashOf(t) : `#/${v.id}`;
  };
  const at = nav.findIndex((v) => v.id === cur?.id);
  return (
    <nav className="rail" aria-label="Views">
      <a className="rmark" href="#/map" title="openpasture" aria-label="openpasture"><Mark size={18} /></a>
      {/* The marker glides to the view showing. */}
      {at >= 0 && <i className="rind" style={{ "--at": at } as CSSProperties} aria-hidden="true" />}
      {nav.map((v) => (
        <a key={v.id} href={href(v)} className="ritem" aria-current={cur?.id === v.id ? "page" : undefined}
          title={`${v.label} (${v.key.toUpperCase()})`}>
          {v.icon ? <Icon name={v.icon} size={20} accent="currentColor" /> : <span className="rletter" aria-hidden="true">{v.label.slice(0, 1)}</span>}
          <span className="rlabel">{v.label}</span>
        </a>
      ))}
      <div className="rtools">
        {items.map((t) => guarded(t.id, <t.Item />))}
        <AsksButton here={!!cur && cur.side !== false} />
        <You />
      </div>
    </nav>
  );
}

// What openpasture needs from the farmer: how many asks, and whether one is pressing.
function useAsks() {
  const decisions = useStore((s) => s.decisions);
  const herdId = useStore((s) => s.herdId);
  const list = alerts.use((s) => s.list);
  const asks = asksOf(decisions, list, herdId);
  const n = asks.length;
  return { n, high: asks.some((a) => a.rank >= 4), title: `${n} ${n === 1 ? "thing needs" : "things need"} you` };
}

// The herd panel, opened if it was put away, at its asks. From a view without one, on the map.
let asksNext = false;
function showAsks(here: boolean) {
  // On the map its card has them, unless the panel is open, or something being drawn has put the
  // card away.
  if (here) {
    if (!panes.get().map.on || mapState.get().drawing) openPane("side");
  }
  else {
    asksNext = true;
    location.hash = "#/map";
  }
  asksPing.set((n) => n + 1);
}

// The count in the rail; a click brings the asks into view. A new ask makes it beat once.
function AsksButton({ here }: { here: boolean }) {
  const { n, high, title } = useAsks();
  const up = useStore((s) => s.up);
  // Alerts load when the app shows and again whenever the live feed comes back (events were
  // missed), as the phone's alert list does.
  useEffect(() => {
    void loadAlerts();
  }, [up]);
  const [beat, setBeat] = useState(0);
  const seen = useRef(n);
  useEffect(() => {
    if (n > seen.current) setBeat((b) => b + 1);
    seen.current = n;
  }, [n]);
  if (!n) return null;
  return (
    <button type="button" key={beat} className={"rasks" + (beat ? " beat" : "")} data-high={high || undefined} title={title} aria-label={title} onClick={() => showAsks(here)}>
      <i aria-hidden="true" /><span className="mono">{n}</span><span className="rlabel">Needs you</span>
    </button>
  );
}

// In a narrow window, over the view: the herd panel's own first line, so what openpasture is doing
// shows without opening the panel, and how much needs the farmer. Anywhere on it opens the panel.
function NowBar({ covered }: { covered: boolean }) {
  const herdId = useStore((s) => s.herdId);
  const { n, high, title } = useAsks();
  if (!herdId) return null;
  return (
    <div className="bnow" inert={covered}>
      <PilotStatus herdId={herdId} />
      {n > 0 && <span className="bneeds" data-high={high || undefined} aria-hidden="true">{n === 1 ? "1 needs you" : `${n} need you`}</span>}
      <Icon name="chev" size={7} accent="currentColor" />
      <button type="button" className="bnowopen" aria-expanded={false} aria-controls={PANE_ID.side}
        aria-label={n > 0 ? `Open the herd panel, ${title}` : "Open the herd panel"} title="Open the herd panel (])"
        onClick={() => (n > 0 ? showAsks(true) : openPane("side"))} />
    </div>
  );
}

// Who is reading: their initial, opening Settings. The phone's top bar has it too.
export function You() {
  const m = useMe();
  if (!m) return null;
  const role = m.role.slice(0, 1).toUpperCase() + m.role.slice(1);
  const name = m.user?.name ?? role;
  return (
    <a className="ryou" href="#/settings" title={m.user ? `${name}, ${role.toLowerCase()}` : name} aria-label={`${name}, settings`}>
      <span aria-hidden="true">{name.slice(0, 1).toUpperCase()}</span>
    </a>
  );
}

// ---- tabs -------------------------------------------------------------------------------

function Tabs({ nav, cur, panel }: { nav: ViewItem[]; cur: ViewItem | undefined; panel: boolean }) {
  const list = tabs.use((v) => v);
  const open = panes.use((s) => showing(s, "side"));
  const left = panes.use((s) => showing(s, "nav"));
  const label = useTabLabel(nav);
  const shut = (e: MouseEvent, t: Tab) => {
    e.preventDefault();
    e.stopPropagation();
    close(t.view, cur?.id ?? "");
  };
  return (
    <div className="btabs">
      <button type="button" className="tnav" id={TOGGLE_ID.nav} aria-expanded={left} aria-controls={PANE_ID.nav} title={left ? "Hide the sidebar ([)" : "Show the sidebar ([)"}
        aria-label="Sidebar" onClick={() => togglePane("nav")}>
        <Icon name="navside" size={16} accent="currentColor" style={{ transform: "scaleX(-1)" }} />
      </button>
      <div className="tlist" role="tablist" aria-label="Open views">
        {list.map((t) => {
          const v = nav.find((v) => v.id === t.view);
          if (!v) return null;
          const on = cur?.id === t.view;
          return (
            <a key={t.view} href={hashOf(t)} role="tab" aria-selected={on} className="tab"
              onAuxClick={(e) => e.button === 1 && shut(e, t)}>
              {v.icon && <Icon name={v.icon} size={13} accent="currentColor" />}
              <span className="tl">{label(t, v)}</span>
              {list.length > 1 && (
                <button type="button" className="tx" aria-label={`Close ${v.label}`} title="Close" onClick={(e) => shut(e, t)}>
                  <Icon name="none" size={8} accent="currentColor" />
                </button>
              )}
            </a>
          );
        })}
      </div>
      {panel && (
        <button type="button" className="tside" id={TOGGLE_ID.side} aria-expanded={open} aria-controls={PANE_ID.side} title={open ? "Hide the herd panel (])" : "Show the herd panel (])"}
          aria-label="Herd panel" onClick={() => togglePane("side")}>
          <Icon name="navside" size={16} accent="currentColor" />
        </button>
      )}
    </div>
  );
}

// A tab is its view's name, or what it shows inside the view: an animal's tag or name.
function useTabLabel(nav: ViewItem[]) {
  const animals = useStore((s) => s.animals);
  const collars = useStore((s) => s.collars);
  return (t: Tab, v: ViewItem) => {
    if (t.view !== "herd" || !t.rest || t.rest.startsWith("?")) return v.label;
    const key = decodeURIComponent(t.rest.split("/")[0]);
    const a = animals.find((a) => a.tag === key || a.id === key);
    const c = a ? undefined : collars.find((c) => c.id === key);
    return a ? (a.name ? `${a.tag} ${a.name}` : a.tag) : c?.name ?? nav.find((n) => n.id === "herd")?.label ?? v.label;
  };
}

// ---- herd panel -------------------------------------------------------------------------

// The herd panel beside the view. On the map it points the map; elsewhere an animal opens its
// page and a group opens the Herd table with them selected.
function changeProposal() {
  if (!mapState.get().on) location.hash = "#/map";
  ask({ k: "change" });
}

function Side({ away }: { away: boolean }) {
  const changing = mapState.use((v) => v.changing);
  const herdId = useStore((s) => s.herdId);
  return (
    <div className="bright" id={PANE_ID.side} role="group" aria-label="Herd panel" tabIndex={-1} inert={away} data-away={away || undefined}>
      <HerdPanel
        desk={herdId && <Desk herdId={herdId} changing={changing} onChange={changeProposal} onFocusCollar={focusOne} onFocusCollars={focus} />}
        changing={changing}
        onChange={changeProposal}
        onFocusCollar={focusOne}
        onFocusCollars={focus}
        onHoverCollar={(id) => mapState.get().on && ask({ k: "hover", id })}
      />
    </div>
  );
}

// A group of collars: on the map, the map goes to them; elsewhere the Herd table opens with them
// selected (one opens its animal's page).
function focus(ids: string[]) {
  if (mapState.get().on) return ask({ k: "collars", ids });
  if (ids.length === 1) return focusOne(ids[0]);
  location.hash = `#/herd?select=${ids.map(encodeURIComponent).join(",")}`;
}

function focusOne(id: string) {
  if (mapState.get().on) return ask({ k: "collar", id });
  const { animals, collars } = store.get();
  const c = collars.find((x) => x.id === id);
  const a = animals.find((x) => x.collar_id === id || (c?.animal_id && x.id === c.animal_id));
  location.hash = pageHash(pageKeys(animals)(a, c));
}

// ---- status -----------------------------------------------------------------------------

// `home`: over the map, only what is out of the ordinary.
function Status({ home }: { home: boolean }) {
  const up = useStore((s) => s.up);
  // Something the farmer waits on has gone unanswered for a few seconds.
  const slow = useStore((s) => !!s.slow);
  const farm = useStore((s) => s.state?.farm);
  const herdId = useStore((s) => s.herdId);
  const collars = useStore((s) => s.collars);
  const bstat = useStore((s) => (s.herdId ? s.boundary[s.herdId] : undefined));
  const items = topbar.use().filter((t) => t.at === "status");
  // The same second and the same collars as the herd's panel, so the counts agree.
  const now = useNow(1000);
  const off = undrawn(collars, useStore((s) => s.animals));
  const mine = collars.filter((c) => c.herd_id === herdId);
  const newest = mine.reduce<string | undefined>((m, c) => (c.last_seen && (!m || c.last_seen > m) ? c.last_seen : m), undefined);
  const line = ackLine(bstat, new Set(mine.filter((c) => !c.parked_at).map((c) => c.id)));
  const on = mine.filter((c) => !off.has(c.id));
  const low = summarize(on).low;
  const at = (k: Vital["k"]) => vitalsOf(on, now).find((v) => v.k === k)?.ids ?? [];
  const [outside, near] = [at("out"), at("near")];
  // The dot blinks as reports land, at most about once a second.
  const [beat, setBeat] = useState(0);
  const last = useRef(0);
  useEffect(() => store.onPositions(() => {
    const t = Date.now();
    if (t - last.current < 900) return;
    last.current = t;
    setBeat((b) => b + 1);
  }), []);
  const time = farm?.timezone
    ? new Date(now).toLocaleTimeString(undefined, { timeZone: farm.timezone, hour: "2-digit", minute: "2-digit", timeZoneName: "short" })
    : undefined;
  if (home) return (
    <footer className="bstatus">
      {(!up || slow) && <span className={"bconn" + (up ? " up" : "")}><i />{up ? "slow" : "offline"}</span>}
      {items.map((t) => guarded(t.id, <t.Item />))}
      {outside.length > 0 && <button type="button" className="bwarn" onClick={() => focus(outside)}>{outside.length} out</button>}
      {low.length > 0 && <button type="button" className="bwarn" onClick={() => focus(low)}>{low.length} low battery</button>}
      <UpdateButton />
    </footer>
  );
  return (
    <footer className="bstatus">
      <span className={"bconn" + (up ? " up" : "")}><i key={beat} className={beat ? "beat" : undefined} />{up ? (slow ? "slow" : "connected") : "offline"}</span>
      {allSimulated(collars) && <span className="bsim" title="Every collar on this farm is run by the simulator">Simulated collars</span>}
      {items.map((t) => guarded(t.id, <t.Item />))}
      {mine.length > 0 && <span>{collarCount(mine)}{newest && `, last report ${age(newest, now)} ago`}</span>}
      {outside.length > 0 && <button type="button" className="bwarn" onClick={() => focus(outside)}>{outside.length} out</button>}
      {near.length > 0 && <button type="button" className="bwarn" onClick={() => focus(near)}>{near.length} near</button>}
      {low.length > 0 && <button type="button" className="bwarn" onClick={() => focus(low)}>{low.length} low battery</button>}
      {line && <span className={line.n >= line.of ? "ok" : undefined} title={`Boundary version ${line.version}, as the collars confirmed it`}>{ackWords(line)}</span>}
      <span className="bgap" />
      {time && <span className="bclock" title={farm?.timezone}>{time}</span>}
      <UpdateButton />
    </footer>
  );
}
