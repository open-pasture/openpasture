// The top of the desktop herd panel: openpasture at work. The pilot says what it is doing now,
// how the herd's collars are, what it will do next and how far it may go on its own. Under it,
// only what it needs from the farmer, each ask a question with the answer it expects first; and
// what the farmer said they'd see to, watched quietly until it clears.

import { useEffect, useRef, useState } from "react";
import { api, type Alert, type Autonomy, type Collar, type Decision, type Herd, type Move, type Paddock } from "../api";
import { alertsApi } from "../api/a-engine";
import { focus as focusAlert } from "../features/a-engine/focus";
import { ageText, collarsOf, since } from "../features/a-engine/model";
import { atLabel } from "../features/b/when";
import { behindOf, collarLabels, outOf, store, useStore } from "../store";
import { opened } from "../store/m";
import { Answered } from "../features/m/Answered";
import { alerts, applyAlert } from "../store/a-engine";
import { undrawn } from "../store/live";
import { useAction } from "../store/action";
import { useCan } from "../store/me";
import { createSlice } from "../store/slice";
import { Button, HoldButton, Icon, Input, Mark, Menu } from "../ui";
import { useUnits } from "../units";
import { clock, useNow } from "../util";
import { targetPaddock, Why } from "../views/HerdPanel";
import { alertWords, asksOf, decisionAnswers, decisionAsk, inWords, minutesToCall, scheduleNext, watched, type Ask } from "./asks";
import { herdWord, SIMULATED, simulatedAlert } from "../sim";
import { useWay, WayBlocked, WayUnknown } from "../features/f/Way";
import { Held, useGate } from "../features/rules/gate";
import { ActionError } from "./ActionError";
import { addCollar, ask, mapState } from "./bus";
import { daysIn, Shape } from "./Farm";
import { MoveProgress } from "./MoveProgress";
import { openPane } from "./panes";
import { calmLine, pilotState, toneOf, vitalsOf, type PilotState } from "./pilot";
import { placeWords, whereabouts } from "./where";
import "./desk.css";

// Clicking Timer steps through these (as the phone's panel).
const TIMER_STEPS = [15, 30, 60, 120, 240, 480];
const mins = (m: number) => (m >= 60 && m % 60 === 0 ? `${m / 60} h` : `${m} m`);

// The rail's Asks button pings this to bring the asks into view.
export const asksPing = createSlice(0);

const useTz = () => useStore((s) => s.state?.farm?.timezone) ?? Intl.DateTimeFormat().resolvedOptions().timeZone;

export interface DeskProps {
  herdId: string;
  changing: boolean;
  onChange: () => void;
  onFocusCollar: (id: string) => void;
  onFocusCollars: (ids: string[]) => void;
}

export function Desk(p: DeskProps) {
  return (
    <>
      <Pilot key={p.herdId} {...p} />
      <Asks {...p} />
      <Watching herdId={p.herdId} />
    </>
  );
}

// ---- the pilot ---------------------------------------------------------------------------

function Pilot({ herdId, onFocusCollar, onFocusCollars }: DeskProps) {
  const state = useStore((s) => s.state)!;
  const decisions = useStore((s) => s.decisions);
  const bstat = useStore((s) => s.boundary[herdId]);
  const logs = useStore((s) => s.logs);
  const animals = useStore((s) => s.animals);
  const now = useNow(1000);
  const u = useUnits();
  const tend = useCan("hand");
  const { collars, pilot, begun } = usePilot(herdId, now);
  // Stop the move, Let go: busy while it goes, the reason in place if it doesn't.
  const act = useAction((f: () => Promise<unknown>) => f(), { after: () => store.refreshHerd() });
  const busy = act.busy;
  const herd = state.herds.find((h) => h.id === herdId);
  if (!herd) return null;

  const names = collarLabels(store.get().collars, animals);
  const move = bstat?.move;
  const sweeping = move?.status === "sweeping";
  const behind = behindOf(move, collars);
  const out = outOf(bstat);
  const mine = decisions.filter((d) => d.herd_id === herdId);
  const running = mine.find((d) => d.status === "running");
  const failed = mine[0]?.status === "failed" ? mine[0].error : undefined;
  const log = running ? (logs[running.id] ?? []).slice(-3) : [];

  return (
    <section className="pilot" data-tone={toneOf(pilot)} aria-label="openpasture">
      <p className="pline"><i className="pdot" aria-hidden="true" /><span><PilotLine pilot={pilot} herd={herd} move={move} now={now} /></span></p>
      {begun ? (
        <MoveProgress herdId={herdId} move={move!} collars={collars} behind={behind} away={out.map((e) => e.collar_id)} paused={pilot.k === "moving" && pilot.paused} tend={tend} busy={busy}
          onStop={() => void act.run(() => api.stopMove(herdId))} onFocus={onFocusCollars} />
      ) : <Vitals collars={collars} now={now} onFocus={onFocusCollars} />}
      <NextStep pilot={pilot} herd={herd} waiting={mine.some((d) => d.status === "proposed")} />
      {log.length > 0 && <ul className="plog mono">{log.map((l, i) => <li key={i}>{l}</li>)}</ul>}
      {out.length > 0 && (
        <ul className="pjobs">
          {out.map((e) => (
            <li key={e.id}>
              <button type="button" className="pjob" onClick={() => onFocusCollar(e.collar_id)}>
                Bringing {names.get(e.collar_id) ?? "a collar"} back{e.remaining_m >= 1 && <span className="mono"> {u.len(e.remaining_m)}</span>}
              </button>
              {tend && <Button small kind="plain" disabled={busy} onClick={() => act.run(() => api.stopEscape(e.collar_id))}>Let go</Button>}
            </li>
          ))}
        </ul>
      )}
      {sweeping && !begun && tend && (
        <div className="pjobs solo"><Button small kind="plain" disabled={busy} onClick={() => act.run(() => api.stopMove(herdId))}>Stop the move</Button></div>
      )}
      <ActionError action={act} />
      {failed && <p className="pnote" data-err>The last call didn't work. {failed}</p>}
      <Rules herd={herd} now={now} canAsk={collars.length > 0 && !sweeping && !mine.some((d) => d.status === "running" || d.status === "proposed")} />
    </section>
  );
}

// The same line by itself: the bar over a half-screen view, and the phone's herd panel (with the
// next step when nothing holds the herd).
export function PilotStatus({ herdId, next }: { herdId: string; next?: boolean }) {
  const herd = useStore((s) => s.state?.herds.find((h) => h.id === herdId));
  const move = useStore((s) => s.boundary[herdId]?.move);
  const waiting = useStore((s) => s.decisions.some((d) => d.herd_id === herdId && d.status === "proposed"));
  const now = useNow(1000);
  const { pilot } = usePilot(herdId, now);
  if (!herd) return null;
  return (
    <div className="pilot says" data-tone={toneOf(pilot)}>
      <p className="pline"><i className="pdot" aria-hidden="true" /><span><PilotLine pilot={pilot} herd={herd} move={move} now={now} /></span></p>
      {next && <NextStep pilot={pilot} herd={herd} waiting={waiting} />}
    </div>
  );
}

// The herd's collars on duty (parked ones and removed animals' are not) and what can be said of
// them, for the pilot and the line under it.
// The herd as openpasture has it now. `begun`: the move is walking, so who is across says more than
// who is inside a line that is moving.
export function usePilot(herdId: string, now: number) {
  const paddocks = useStore((s) => s.state?.paddocks ?? NONE);
  const boundary = useStore((s) => s.boundary[herdId]);
  const all = useStore((s) => s.collars);
  const collarsRead = useStore((s) => !!s.collarsRead);
  const animals = useStore((s) => s.animals);
  const decisions = useStore((s) => s.decisions);
  const list = alerts.use((s) => s.list);
  const off = undrawn(all, animals);
  const herd = all.filter((c) => c.herd_id === herdId);
  const collars = herd.filter((c) => !off.has(c.id));
  const parked = herd.filter((c) => c.parked_at).length;
  const record = useStore((s) => s.state?.herds.find((h) => h.id === herdId));
  const here = record ? whereabouts(record, paddocks, boundary, collars, decisions).here : [];
  const pilot = pilotState({ herdId, boundary, collarsRead, collars, parked, decisions, alerts: list, paddocks, here, now });
  return { collars, boundary, pilot, begun: pilot.k === "moving" && pilot.begun && !pilot.at };
}
const NONE: Paddock[] = [];

// One sentence for what openpasture is doing with the herd now.
function PilotLine({ pilot: s, herd, move, now }: { pilot: PilotState; herd: Herd; move?: Move; now: number }) {
  const paddocks = useStore((x) => x.state?.paddocks ?? NONE);
  const decisions = useStore((x) => x.decisions);
  const tz = useTz();
  const u = useUnits();
  const to = (move && targetPaddock(move.target, paddocks)) ?? "the new boundary";
  switch (s.k) {
    case "checking": return <>Checking on {herd.name}</>;
    case "no-collars": case "unfenced": return <>{herd.name} isn't fenced yet</>;
    case "parked": return <>{herd.name}'s collars are parked</>;
    case "silent": return <>Can't hear {herd.name}'s collars</>;
    case "deciding": return <>Deciding where {herd.name} goes next</>;
    case "outside": return <>{herd.name} is outside its boundary</>;
    case "moving":
      if (s.paused) return <>Waiting to hear from {herd.name}'s collars before moving on to {to}</>;
      if (s.at) return <>Moving {herd.name} to {to} at {atLabel(Date.parse(s.at), tz, now)}</>;
      if (!s.begun) return <>Getting ready to move {herd.name} to {to}</>;
      return <>Moving {herd.name} to {to}{move && move.remaining_m >= 1 && <>{" "}<span className="prem mono">{u.len(move.remaining_m)}</span></>}</>;
    case "staged": return <>{herd.name}'s boundary starts {s.at ? <>at {atLabel(Date.parse(s.at), tz, now)}</> : "soon"}{" "}<span className="prem mono">{s.n} of {s.of} collars have it</span></>;
    case "sent": {
      const where = placeWords(s.places, paddocks) ?? "its boundary";
      if (s.late) return <>{s.n} of {s.of} collars are holding {herd.name} in {where}</>;
      return <>Fencing {herd.name} in {where}{" "}<span className="prem mono">{s.n} of {s.of} collars have it</span></>;
    }
    case "holding": {
      // The day count is the stay in the paddock on record, so it shows only when that is the one.
      const day = s.places.length === 1 && s.places[0] === herd.paddock_id ? daysIn(decisions, herd, now) : undefined;
      return <>Holding {herd.name} in {placeWords(s.places, paddocks) ?? "its boundary"}{day !== undefined && <>{" "}<span className="prem mono">day {day}</span></>}</>;
    }
  }
}

// What gets a herd fenced when nothing holds it: a collar, then a boundary. The paddock the herd
// is in opens on the map, where it can be fenced as it is.
function NextStep({ pilot: s, herd, waiting }: { pilot: PilotState; herd: Herd; waiting: boolean }) {
  const paddock = useStore((x) => x.state?.paddocks.find((p) => p.id === herd.paddock_id));
  const onMap = mapState.use((v) => v.on);
  const manage = useCan("manager");
  const toMap = () => {
    if (!mapState.get().on) location.hash = "#/map";
  };
  if (s.k === "no-collars")
    return (
      <>
        <p className="pnote">It has no collars.</p>
        {manage && <div className="pnext"><Button small onClick={() => {
          // Its form is in the herd panel, which may be put away.
          openPane("side");
          setTimeout(() => addCollar.set((n) => n + 1));
        }}>Add a collar</Button></div>}
      </>
    );
  if (s.k === "parked")
    return (
      <>
        <p className="pnote">{s.n === 1 ? "Its collar is" : `All ${s.n} are`} off duty, so openpasture isn't fencing the herd.</p>
        <div className="pnext"><Button small onClick={() => (location.hash = "#/herd")}>See the collars</Button></div>
      </>
    );
  if (s.k !== "unfenced") return null;
  return (
    <>
      <p className="pnote">
        It has {s.n} {s.n === 1 ? "collar" : "collars"}, but no boundary has been sent.{manage && !waiting && !paddock && " Draw one on the map."}
      </p>
      {/* A call waiting for an answer is the next step itself. */}
      {manage && !waiting && (paddock ? (
        <div className="pnext"><Button small onClick={() => { toMap(); ask({ k: "paddock", id: paddock.id, act: true }); }}>Fence it in {paddock.name}</Button></div>
      ) : !onMap && <div className="pnext"><Button small onClick={toMap}>Open the map</Button></div>)}
    </>
  );
}

// The herd's collars as one bar.
function Vitals({ collars, now, onFocus }: { collars: Collar[]; now: number; onFocus: (ids: string[]) => void }) {
  if (!collars.length) return null;
  const sim = herdWord(collars);
  const groups = vitalsOf(collars, now);
  return (
    <div className="vitals">
      <div className="vbar" aria-hidden="true">
        {groups.map((g) => <i key={g.k} data-k={g.k} style={{ flexGrow: g.ids.length }} />)}
      </div>
      <p className="vkey mono">
        {groups.map((g) => (
          <button key={g.k} type="button" data-k={g.k} disabled={g.k === "in"} onClick={() => onFocus(g.ids)}>{g.ids.length} {g.word}</button>
        ))}
        {sim && <span className="sim">{sim}</span>}
      </p>
    </div>
  );
}

// How far openpasture may go on its own, when it next decides, and asking it to decide now
// (`canAsk`: no call is running or waiting, and there are collars to go by).
function Rules({ herd, now, canAsk }: { herd: Herd; now: number; canAsk: boolean }) {
  const settings = useStore((s) => s.state?.settings);
  const tz = useStore((s) => s.state?.farm?.timezone);
  const manage = useCan("manager");
  const left = settings?.decision_time ? minutesToCall(settings.decision_time, tz, now) : undefined;
  const words: Record<Autonomy, string> = {
    propose: "Asks before it moves",
    timer: `Moves ${mins(herd.timer_minutes)} after asking`,
    auto: "Moves on its own",
  };
  const update = useAction((patch: Partial<Herd>) => api.updateHerd(herd.id, patch), { after: () => store.refresh() });
  const set = (patch: Partial<Herd>) => void update.run(patch);
  const decide = useAction(() => api.decide(herd.id), { after: () => store.refreshHerd() });
  // A failed ask is old news, and its Try again wrong, once a call or a move is under way.
  const forget = decide.clear;
  useEffect(() => {
    if (!canAsk) forget();
  }, [canAsk, forget]);
  return (
    <>
    <div className="prules mono">
      {manage ? (
        <Menu trigger={<span className="pmode">{words[herd.autonomy]}<Icon name="chev" size={5} /></span>} items={[
          { label: "Ask before moving", current: herd.autonomy === "propose", onSelect: () => set({ autonomy: "propose" }) },
          ...TIMER_STEPS.map((m) => ({ label: `Move ${mins(m)} after asking`, current: herd.autonomy === "timer" && herd.timer_minutes === m, onSelect: () => set({ autonomy: "timer", timer_minutes: m }) })),
          { label: "Move on its own", current: herd.autonomy === "auto", onSelect: () => set({ autonomy: "auto" }) },
        ]} />
      ) : <span className="pmode">{words[herd.autonomy]}</span>}
      {left !== undefined && <span>next call {settings!.decision_time.slice(0, 5)}, {inWords(left)}</span>}
      {manage && canAsk && (
        <button type="button" className="pask" disabled={decide.busy} onClick={() => void decide.run()}
          title={herd.autonomy === "auto" ? "openpasture decides now, and moves the herd if that is its call" : "openpasture decides now what the herd should do next"}>
          {decide.busy ? "Asking" : "Ask now"}
        </button>
      )}
    </div>
    <ActionError action={update} />
    <ActionError action={decide} />
    </>
  );
}

// ---- asks --------------------------------------------------------------------------------

function Asks(p: DeskProps) {
  const decisions = useStore((s) => s.decisions);
  const list = alerts.use((s) => s.list);
  const asks = asksOf(decisions, list, p.herdId);
  const calm = useCalm(p.herdId);
  const [open, setOpen] = useState<string>();
  // A tapped notification's own question, whatever else is asked.
  const wanted = opened.use((o) => (o?.herdId === p.herdId ? o : undefined));
  useEffect(() => {
    if (!wanted?.decision) return;
    setOpen(wanted.decision);
    opened.set(undefined);
  }, [wanted]);
  // What was just answered, said back for a moment.
  const [said, setSaid] = useState<string>();
  useEffect(() => {
    if (!said) return;
    const t = setTimeout(() => setSaid(undefined), 3200);
    return () => clearTimeout(t);
  }, [said]);
  // The rail's Asks button brings them into view.
  const ping = asksPing.use((v) => v);
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!ping || !ref.current) return;
    ref.current.scrollIntoView({ block: "nearest", behavior: "smooth" });
    ref.current.classList.remove("pinged");
    void ref.current.offsetWidth;
    ref.current.classList.add("pinged");
  }, [ping]);

  const shown = asks.find((a) => a.id === open) ?? asks[0];
  if (!shown && !said && !calm && !wanted) return null;
  return (
    <section className="asks" ref={ref} aria-label="Needs you" data-none={!asks.length || undefined}>
      <Answered herdId={p.herdId} />
      {said && <p className="said">{said}</p>}
      {!shown && !said && calm && (
        <p className="calm" data-busy={!calm.rest || undefined}>{calm.rest ? <Icon name="check" size={9} accent="currentColor" /> : <Mark size={9} />}{calm.text}</p>
      )}
      {shown && <AskView key={shown.id} ask={shown} {...p} onSaid={setSaid} />}
      {asks.length > 1 && (
        <ul className="amore">
          {asks.filter((a) => a !== shown).map((a) => (
            <li key={a.id}><button type="button" onClick={() => setOpen(a.id)} data-rank={a.rank >= 4 ? "high" : undefined}><i />{headline(a)}</button></li>
          ))}
        </ul>
      )}
    </section>
  );
}

// What to say when there is nothing to answer, once the alerts and this herd's decisions have
// loaded: until then there may be.
function useCalm(herdId: string) {
  const now = useNow(1000);
  const loaded = alerts.use((s) => s.loaded);
  const read = useStore((s) => s.decisionsOf === herdId);
  const animals = useStore((s) => s.animals);
  const tz = useTz();
  const { collars, boundary, pilot } = usePilot(herdId, now);
  if (!loaded || !read) return undefined;
  const names = collarLabels(store.get().collars, animals);
  return calmLine(pilot, {
    collars, boundary, behind: pilot.k === "moving" ? behindOf(boundary?.move, collars) : [], now,
    name: (id) => names.get(id) ?? "One",
    at: pilot.k === "moving" && pilot.at ? atLabel(Date.parse(pilot.at), tz, now) : undefined,
  });
}

function headline(a: Ask): string {
  if (a.k === "alert") return a.a.title;
  const s = store.get().state;
  const herd = s?.herds.find((h) => h.id === a.herdId);
  return decisionAsk(a.d, herd?.name ?? "the herd", (id) => s?.paddocks.find((p) => p.id === id)?.name, herd?.paddock_id);
}

function AskView(p: DeskProps & { ask: Ask; onSaid: (s: string) => void }) {
  return p.ask.k === "decision" ? <DecisionAsk {...p} d={p.ask.d} /> : <AlertAsk a={p.ask.a} herdId={p.herdId} onSaid={p.onSaid} />;
}

function DecisionAsk({ d, changing, onChange, onSaid }: DeskProps & { d: Decision; onSaid: (s: string) => void }) {
  const state = useStore((s) => s.state)!;
  const manage = useCan("manager");
  const now = useNow(1000);
  const [reply, setReply] = useState("");
  const answering = useAction((f: () => Promise<unknown>) => f());
  // An approval the safety gate holds shows its findings, to send anyway by name.
  const gate = useGate();
  const busy = answering.busy;
  const herd = state.herds.find((h) => h.id === d.herd_id);
  const pad = (id?: string) => state.paddocks.find((x) => x.id === id);
  const q = decisionAsk(d, herd?.name ?? "the herd", (id) => pad(id)?.name, herd?.paddock_id);
  const { yes, no } = decisionAnswers(d);
  // A move something would stop on the way isn't offered: approving it could only fail.
  const way = useWay(d.herd_id, d.action === "MOVE" && manage ? d.geometry : undefined);
  const blocked = way.refused.length > 0;
  const from = pad(herd?.paddock_id);
  const to = d.action === "MOVE" ? pad(d.to_paddock_id) : undefined;
  const sched = scheduleNext(d);

  // Said back only once the server took it: a held approval, or one whose send failed, throws.
  const take = async (f: () => Promise<unknown>, said: string) => {
    await f();
    await store.refreshHerd();
    onSaid(said);
  };
  const answer = (f: () => Promise<unknown>, said: string) => answering.run(() => take(f, said));
  const approve = () => answering.run(() => gate.run((confirm, confirm_token) => take(() => api.respond(d.id, { action: "approve", confirm, confirm_token }),
    d.action === "MOVE" ? `Moving ${herd?.name} to ${to?.name ?? "the new boundary"}.` : d.action === "STAY" ? `${herd?.name} stays in ${from?.name ?? "place"}.` : "Done.")));
  const reject = () => answer(() => api.respond(d.id, { action: "reject" }), d.action === "NEEDS_INFO" ? "Skipped. It'll decide without that." : "OK. Nothing changes.");
  const send = () => {
    const note = reply.trim();
    if (!note) return;
    void answer(async () => {
      await api.respond(d.id, { action: "approve", note });
      setReply("");
      await api.decide(d.herd_id);
    }, "Thanks. Deciding again with that.");
  };

  // A timed call goes ahead by itself: how long it has left, as a line running down.
  const total = d.apply_at ? Date.parse(d.apply_at) - Date.parse(d.created_at) : 0;
  const left = d.apply_at ? Math.max(0, Date.parse(d.apply_at) - now) : 0;

  return (
    <article className="ask" data-kind={d.action === "NEEDS_INFO" ? "question" : "decision"}>
      <h3><Mark size={12} />{q}</h3>
      {(to || (d.action === "STAY" && from)) && (
        <div className="aroute" aria-hidden="true">
          {from && <span className="arp"><Shape poly={from.geometry} /><span className="mono">{from.name}</span></span>}
          {to && <><span className="arrow" /><span className="arp to"><Shape poly={(d.geometry ?? to.geometry)} /><span className="mono">{to.name}</span></span></>}
          {sched && <span className="mono dim">strip {sched.strip}/{sched.of}</span>}
        </div>
      )}
      {d.reasoning && <Why key={d.id} text={d.reasoning} />}
      {!gate.held && !blocked && <Held inputs={d.inputs} />}
      {d.apply_at && (
        <div className="atimer">
          <p className="mono">{d.action === "MOVE" ? "Moves" : "Goes ahead"} in {clock(left)} unless you say no</p>
          <span className="adrain"><i style={{ width: `${total > 0 ? (left / total) * 100 : 0}%` }} /></span>
        </div>
      )}
      <ActionError action={answering} className="aerr" />
      {manage && d.action === "NEEDS_INFO" ? (
        <form className="areply" onSubmit={(e) => { e.preventDefault(); send(); }}>
          <Input value={reply} onChange={(e) => setReply(e.target.value)} placeholder="Tell openpasture" aria-label="Reply" disabled={busy} />
          <div className="answers">
            <Button small kind="primary" type="submit" disabled={busy || !reply.trim()}>Send</Button>
            <Button small kind="plain" disabled={busy} onClick={reject}>{no}</Button>
          </div>
        </form>
      ) : manage && gate.held && !blocked ? gate.panel : manage ? (
        <>
        {blocked && <WayBlocked refused={way.refused} to={to?.name} />}
        {way.failed && !blocked && <WayUnknown />}
        <div className="answers">
          {!blocked && (d.action === "MOVE"
            ? <HoldButton className="sm" disabled={busy || !way.checked} onHold={() => void approve()}>{way.checked ? `Hold to ${yes.toLowerCase()}` : "Checking"}</HoldButton>
            : <Button small kind="primary" disabled={busy || !way.checked} onClick={approve}>{way.checked ? yes : "Checking"}</Button>)}
          {d.geometry && <Button small disabled={busy || changing} onClick={onChange}>Change</Button>}
          <Button small kind="plain" disabled={busy} onClick={reject}>{no}</Button>
        </div>
        </>
      ) : (
        <p className="aerr dim">A manager answers this one.</p>
      )}
    </article>
  );
}

function AlertAsk({ a, herdId, onSaid }: { a: Alert; herdId: string; onSaid: (s: string) => void }) {
  const hand = useCan("hand");
  const herds = useStore((s) => s.state?.herds ?? []);
  const all = useStore((s) => s.collars);
  const animals = useStore((s) => s.animals);
  const now = useNow(15_000);
  const answering = useAction(async (f: (id: string) => Promise<Alert>, said: string) => {
    applyAlert(await f(a.id));
    onSaid(said);
  });
  const act = (f: (id: string) => Promise<Alert>, said: string) => void answering.run(f, said);
  const busy = answering.busy;
  const back = useStore((s) => (a.herd_id ? s.boundary[a.herd_id]?.escapes : undefined));
  const about = collarsOf(a);
  const w = alertWords(a.kind, about.length > 0 && about.every((id) => back?.some((e) => e.collar_id === id && e.status === "returning")));
  const other = a.herd_id && a.herd_id !== herdId ? herds.find((h) => h.id === a.herd_id) : undefined;
  const names = collarLabels(all, animals);
  const who = about.map((id) => names.get(id) ?? "").filter(Boolean);

  // Another herd's waiting call: answered in that herd.
  if (a.kind === "decision_waiting") {
    return (
      <article className="ask" data-kind="decision">
        <h3><Mark size={12} />{a.title}</h3>
        <div className="answers"><Button small kind="primary" onClick={() => a.herd_id && store.setHerd(a.herd_id)}>Open {other?.name ?? "that herd"}</Button></div>
      </article>
    );
  }
  return (
    <article className="ask" data-kind="alert" data-sev={a.severity}>
      <h3><Mark size={12} />{other && <span className="aherd">{other.name}</span>}{a.title}{simulatedAlert(a) && <i className="sim">{SIMULATED}</i>}</h3>
      <p className="aask">{w.ask || a.body}<span className="mono"> {ageText(since(a), now)}</span></p>
      {who.length > 0 && (
        <button type="button" className="awho mono" title="Show on the map" onClick={() => focusAlert(a)}>
          {who.slice(0, 8).join("  ")}{who.length > 8 && `  +${who.length - 8}`}
        </button>
      )}
      {hand ? (
        <div className="answers">
          <Button small kind="primary" disabled={busy} onClick={() => act(alertsApi.ack, "Noted. openpasture will keep watching it.")}>{w.take}</Button>
          <Button small kind="plain" disabled={busy} onClick={() => act(alertsApi.resolve, "Resolved.")}>{w.done}</Button>
          {w.show && who.length > 0 && <Button small kind="plain" onClick={() => focusAlert(a)}>{w.show}</Button>}
        </div>
      ) : null}
      <ActionError action={answering} className="aerr" />
    </article>
  );
}

// ---- watching ----------------------------------------------------------------------------

function Watching({ herdId }: { herdId: string }) {
  const list = alerts.use((s) => s.list);
  const hand = useCan("hand");
  const resolve = useAction(async (id: string) => applyAlert(await alertsApi.resolve(id)));
  const now = useNow(15_000);
  const rows = watched(list, herdId);
  if (!rows.length) return null;
  return (
    <ul className="watch" aria-label="Watching">
      {rows.map((a) => (
        <li key={a.id} data-sev={a.severity}>
          <button type="button" className="wt" onClick={() => focusAlert(a)} title={a.acked_by?.name ? `${a.acked_by.name} is on it` : "On it"}>
            <i aria-hidden="true" />{a.title}
          </button>
          <span className="mono">{ageText(since(a), now)}</span>
          {hand && <button type="button" className="wr mono" disabled={resolve.busy} onClick={() => void resolve.run(a.id)}>resolve</button>}
        </li>
      ))}
      {resolve.error && <li><ActionError action={resolve} /></li>}
    </ul>
  );
}
