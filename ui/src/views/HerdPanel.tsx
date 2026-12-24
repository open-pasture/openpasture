import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { api, type Autonomy, type Decision, type Herd, type NewCollar, type Paddock, type Polygon } from "../api";
import { areaHa, inside, interiorPoint } from "../geo";
import { guarded, HERD_PANEL, herdMenu, herdPanel, interleave, sectionNodes, useSections } from "../registry";
import { behindOf, collarLabels, outOf, store, useStore } from "../store";
import { Answered } from "../features/m/Answered";
import { useCan } from "../store/me";
import { useWay, WayBlocked, WayUnknown } from "../features/f/Way";
import { decisionAnswers, decisionAsk } from "../shell/asks";
import { PilotStatus, usePilot } from "../shell/Desk";
import { vitalsOf, type Vital } from "../shell/pilot";
import { MoveProgress } from "../shell/MoveProgress";
import { ackLine } from "../store/boundary";
import { ackWords } from "./ack";
import { summarize, undrawn } from "../store/live";
import { Button, Copy, HoldButton, Input, Menu, Segmented } from "../ui";
import { useUnits } from "../units";
import { age, clock, useNow } from "../util";
import { collarCount, SIMULATED } from "../sim";
import { Held, useGate } from "../features/rules";
import { addCollar } from "../shell/bus";

// Tapping the wait again steps through these.
const TIMER_STEPS = [15, 30, 60, 120, 240, 480];
// Above this many collars the panel shows one summary line; the Herd view has every row.
export const LIST_UP_TO = 30;
const mins = (m: number) => (m >= 60 && m % 60 === 0 ? `${m / 60} h` : `${m} min`);

// `desk`: the desktop shell's top (shell/Desk.tsx: what openpasture is doing, what it needs) in
// place of the decision, the escapes and the alert rows, and the herd's name, which the sidebar
// shows there.
export function HerdPanel({ onChange, changing, onFocusCollar, onFocusCollars, onHoverCollar, desk }: {
  onChange: () => void; changing: boolean; onFocusCollar: (id: string) => void; onFocusCollars: (ids: string[]) => void;
  onHoverCollar: (id?: string) => void; desk?: ReactNode;
}) {
  const state = useStore((s) => s.state)!;
  const herdId = useStore((s) => s.herdId);
  const decisions = useStore((s) => s.decisions);
  const bstat = useStore((s) => (s.herdId ? s.boundary[s.herdId] : undefined));
  const logs = useStore((s) => s.logs);
  const animals = useStore((s) => s.animals);
  // As everything else on screen reads them this second.
  const all = useStore((s) => s.collars);
  const now = useNow(1000);
  const u = useUnits();
  const [busy, setBusy] = useState(false);
  const [reply, setReply] = useState("");
  const [err, setErr] = useState<string>();
  // An approval the safety gate holds shows its findings, to send anyway by name.
  // Only for the decision on screen: a new one drops it.
  const gate = useGate(decisions[0]?.id);
  // The herd menu entry open under the name, if any.
  const [openItem, setOpenItem] = useState<string>();
  const menu = herdMenu.use();
  const panelProps = { herdId: herdId ?? "" };
  // The desk asks about alerts itself.
  const sections = useSections(herdPanel, panelProps).filter((x) => !(desk && x.id === "alerts"));
  useEffect(() => setOpenItem(undefined), [herdId]);
  // Controls show only to roles that may use them: hands stop moves and let animals go,
  // managers decide, answer and set up.
  const manage = useCan("manager");
  const tend = useCan("hand");

  // On the phone the move is answered here (the desktop's panel is shell/Desk.tsx): one that something
  // would stop on the way isn't offered.
  const asked = !desk && manage && decisions[0]?.status === "proposed" && decisions[0].action === "MOVE" ? decisions[0].geometry : undefined;
  const way = useWay(herdId ?? "", asked);
  const blocked = way.refused.length > 0;

  const { pilot, begun } = usePilot(herdId ?? "", now);

  // Fix ages step every five seconds, so twelve rows don't tick at once.
  const calm = Math.ceil(now / 5000) * 5000;
  const herd = state.herds.find((h) => h.id === herdId);
  if (!herd) return <aside className="panel" />;
  const names = collarLabels(all, animals);
  // Parked collars and removed animals' are off duty: not on the map, not counted here.
  const off = undrawn(all, animals);
  const collars = all.filter((c) => c.herd_id === herd.id && !off.has(c.id))
    .map((c) => ({ ...c, label: names.get(c.id) ?? c.name }));
  const byId = new Map(collars.map((c) => [c.id, c] as const));
  const latest = decisions[0];
  const live = latest && (latest.status === "running" || latest.status === "proposed") ? latest : undefined;

  const pad = (id?: string) => state.paddocks.find((p) => p.id === id)?.name;
  const move = bstat?.move;
  const sweeping = move?.status === "sweeping";
  const behind = behindOf(move, collars);
  const out = outOf(bstat);
  const behindSet = new Set([...behind, ...out.map((e) => e.collar_id)]);
  // Where the move goes: the paddock the target mostly covers, if any.
  const moveTo = move && targetPaddock(move.target, state.paddocks);
  // The question and its answers, in the desktop's words.
  const sentence = (d: Decision) => decisionAsk(d, herd.name, pad, herd.paddock_id);
  const answers = live && decisionAnswers(live);

  const act = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setErr(undefined);
    try {
      await f();
      await store.refreshHerd();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const approve = () => live && act(() => gate.run(async (confirm, confirm_token) => void (await api.respond(live.id, { action: "approve", confirm, confirm_token }))));

  const setAutonomy = (autonomy: Autonomy) => act(async () => {
    // The wait again: the next length.
    const patch: Partial<Herd> = autonomy === "timer" && herd.autonomy === "timer"
      ? { timer_minutes: TIMER_STEPS.find((m) => m > herd.timer_minutes) ?? TIMER_STEPS[0] }
      : { autonomy };
    await api.updateHerd(herd.id, patch);
    await store.refresh();
  });

  // The boundary in effect and how many collars apply it; what's staged next shows dashed on the map.
  const line = ackLine(bstat, new Set(byId.keys()));
  const item = menu.find((m) => m.id === openItem);

  const decision = collars.length > 0 && <>
      {manage && <div className="auto">
        {/* The desktop's words for the same three (shell/Desk.tsx). */}
        <Segmented label="How openpasture moves the herd" value={herd.autonomy} onChange={setAutonomy} options={[
          { value: "propose", label: "Ask first", title: "Asks before it moves" },
          { value: "timer", label: herd.autonomy === "timer" ? `After ${mins(herd.timer_minutes)}` : "After a wait",
            title: herd.autonomy === "timer" ? `Moves ${mins(herd.timer_minutes)} after asking. Tap to change the wait` : "Moves a while after asking" },
          { value: "auto", label: "On its own", title: "Moves on its own" },
        ]} />
      </div>}

      <section className="dec">
        {!desk && <Answered herdId={herd.id} />}
        {sweeping && (begun ? (
          <MoveProgress herdId={herd.id} move={move} collars={collars} behind={behind} away={out.map((e) => e.collar_id)} paused={pilot.k === "moving" && pilot.paused} tend={tend} busy={busy}
            onStop={() => void act(() => api.stopMove(herd.id))} onFocus={onFocusCollars} />
        ) : tend && (
          <div className="acts">
            <Button small kind="plain" className="stop" disabled={busy} onClick={() => act(() => api.stopMove(herd.id))}>Stop the move</Button>
          </div>
        ))}
        {!sweeping && <>
        {live?.status === "running" && (
          <>
            <ul className="log mono">{(logs[live.id] ?? []).map((l, i) => <li key={i}>{l}</li>)}</ul>
          </>
        )}
        {live?.status === "proposed" && live.action === "NEEDS_INFO" && (
          <>
            <p className="call">{sentence(live)}</p>
            {live.reasoning && <Why key={live.id} text={live.reasoning} />}
            {/* The answer goes back as the farmer's note, then the brain decides again with it. */}
            {manage && <form className="reply" onSubmit={(e) => {
              e.preventDefault();
              const note = reply.trim();
              if (!note) return;
              void act(async () => {
                await api.respond(live.id, { action: "approve", note });
                setReply("");
                await api.decide(herd.id);
              });
            }}>
              <Input className="sm" value={reply} onChange={(e) => setReply(e.target.value)} placeholder="Reply" aria-label="Reply" disabled={busy || gate.busy} />
              <div className="acts">
                <Button small kind="plain" disabled={busy || gate.busy} onClick={() => act(() => api.respond(live.id, { action: "reject" }))}>{answers!.no}</Button>
                <Button small kind="primary" type="submit" disabled={busy || !reply.trim()}>Send</Button>
              </div>
            </form>}
          </>
        )}
        {live?.status === "proposed" && live.action !== "NEEDS_INFO" && (
          <>
            <p className="call">{sentence(live)}</p>
            {live.reasoning && <Why key={live.id} text={live.reasoning} />}
            {live.apply_at && <p className="clock">{clock(Date.parse(live.apply_at) - now)}</p>}
            {!blocked && <Held inputs={live.inputs} />}
            {way.failed && !blocked && <WayUnknown />}
            {blocked && <WayBlocked refused={way.refused} to={pad(live.to_paddock_id)} />}
            {manage && <div className="acts">
              <Button small kind="plain" disabled={busy || gate.busy} onClick={() => act(() => api.respond(live.id, { action: "reject" }))}>{answers!.no}</Button>
              {live.geometry && <Button small disabled={busy || gate.busy || changing} onClick={onChange}>Change</Button>}
              {!blocked && (live.action === "MOVE"
                ? <HoldButton key={live.id} className="sm" disabled={busy || gate.busy || !way.checked} onHold={() => void approve()}>{way.checked ? `Hold to ${answers!.yes.toLowerCase()}` : "Checking"}</HoldButton>
                : <Button small kind="primary" disabled={busy || gate.busy || !way.checked} onClick={approve}>{way.checked ? answers!.yes : "Checking"}</Button>)}
            </div>}
            {!blocked && gate.panel}
          </>
        )}
        {!live && move?.status === "done" ? (
          <p className="call dim">{moveTo ? `Moved to ${moveTo}.` : "Moved."}</p>
        ) : !live && latest?.status === "applied" && latest.source !== "farmer" && latest.action === "MOVE" && (
          <p className="call dim">Moved to {pad(latest.to_paddock_id) ?? "the new boundary"}.</p>
        )}
        {!live && latest?.status === "failed" && latest.error && !err && <p className="why err">{latest.error}</p>}
        {err && <p className="why err">{err}</p>}
        {!live && (manage || behind.length > 0) && (
          <div className="acts">
            {manage && <Button small disabled={busy || gate.busy} onClick={() => act(() => api.decide(herd.id))}>Ask now</Button>}
            {behind.length > 0 && (
              <button type="button" className="behind mono end" onClick={() => onFocusCollars(behind)}>{behind.length} behind</button>
            )}
          </div>
        )}
        </>}
      </section>
      </>;

  const escapes = collars.length > 0 && out.length > 0 && (
        <section className="esc" aria-label="Out">
          {out.map((e) => (
            <div key={e.id} className="acts">
              <button type="button" className="behind" onClick={() => onFocusCollar(e.collar_id)}>
                {byId.get(e.collar_id)?.label ?? "Collar"} out
              </button>
              {e.remaining_m >= 1 && <span className="rem mono" title="To the herd's boundary">{u.len(e.remaining_m)}</span>}
              {tend && <Button small kind="plain" className="stop" disabled={busy || gate.busy} onClick={() => act(() => api.stopEscape(e.collar_id))}>Let go</Button>}
            </div>
          ))}
        </section>
      );

  // Out and near as the status bar counts them: a collar not heard from in an hour is quiet, not out.
  const vital = (k: Vital["k"]) => vitalsOf(collars, now).find((v) => v.k === k)?.ids ?? [];
  const summary = collars.length > LIST_UP_TO ? { outside: vital("out"), warning: vital("near"), low: summarize(collars).low } : undefined;
  const rows = summary ? [] : collars.sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true }));
  const list = (
      <ul className="collars" onMouseLeave={() => onHoverCollar(undefined)}>
        {line && (
          <li className={"acks" + (line.n >= line.of ? " ok" : "")} title={`Boundary version ${line.version}, as the collars confirmed it`}>{ackWords(line)}</li>
        )}
        {summary && (
          <li className="sum mono">
            <span>{collarCount(collars)}</span>
            {summary.outside.length > 0 && <button type="button" title="Outside the boundary" onClick={() => onFocusCollars(summary.outside)}>{summary.outside.length} out</button>}
            {summary.warning.length > 0 && <button type="button" title="In the warning band" onClick={() => onFocusCollars(summary.warning)}>{summary.warning.length} near</button>}
            {summary.low.length > 0 && <button type="button" title="Battery under 20%" onClick={() => onFocusCollars(summary.low)}>{summary.low.length} low</button>}
          </li>
        )}
        {rows.map((c) => (
          <li key={c.id} data-state={c.state} data-behind={behindSet.has(c.id) || undefined}
            data-heard={heard(c.last_seen, calm)} style={{ "--b": c.battery ?? 0 } as CSSProperties}>
            <button type="button" onClick={() => onFocusCollar(c.id)} onMouseEnter={() => onHoverCollar(c.id)}
              onFocus={() => onHoverCollar(c.id)} onBlur={() => onHoverCollar(undefined)}>
              <span className="cn">{c.label}{c.simulated && <i className="sim">{SIMULATED}</i>}</span>
              <span className={c.battery !== undefined && c.battery < 0.2 ? "low" : undefined}>{c.battery !== undefined ? `${Math.round(c.battery * 100)}%` : "–"}</span>
              <span>{age(c.last_seen, calm)}</span>
            </button>
          </li>
        ))}
      </ul>
  );

  if (desk) return (
    <aside className="panel desk" aria-label="Herd">
      {menu.length > 0 && (
        <div className="pmenu">
          <Menu align="right" trigger={<span className="pdots" aria-label="Herd menu">···</span>}
            items={menu.map((m) => ({ label: m.label, current: m.id === openItem, onSelect: () => setOpenItem(m.id === openItem ? undefined : m.id) }))} />
        </div>
      )}
      {interleave([
        { key: "desk", order: 0, node: desk },
        { key: "collars", order: HERD_PANEL.collars, node: list },
        { key: "addCollar", order: HERD_PANEL.addCollar, node: manage && <AddCollar herdId={herd.id} /> },
      ], [...(item ? [{ key: "item", order: 1, node: <div className="hitem">{guarded(item.id, <item.Item herdId={herd.id} />)}</div> }] : []), ...sectionNodes(sections, panelProps)])}
    </aside>
  );
  return (
    <aside className="panel" aria-label="Herd">
      {(state.herds.length > 1 || menu.length > 0) && (
        <div className="ph">
          <Menu trigger={<span className="hname">{herd.name}</span>}
            items={[
              ...(state.herds.length > 1 ? state.herds.map((h) => ({ label: h.name, current: h.id === herd.id, onSelect: () => store.setHerd(h.id) })) : []),
              ...menu.map((m) => ({ label: m.label, current: m.id === openItem, onSelect: () => setOpenItem(m.id === openItem ? undefined : m.id) })),
            ]} />
        </div>
      )}
      {item && <div className="hitem">{guarded(item.id, <item.Item herdId={herd.id} />)}</div>}
      <PilotStatus herdId={herd.id} next />
      {interleave([
        { key: "decision", order: HERD_PANEL.decision, node: decision },
        { key: "escapes", order: HERD_PANEL.escapes, node: escapes },
        { key: "collars", order: HERD_PANEL.collars, node: list },
        { key: "addCollar", order: HERD_PANEL.addCollar, node: manage && <AddCollar herdId={herd.id} /> },
      ], sectionNodes(sections, panelProps))}
    </aside>
  );
}

// How lately a collar was heard: "now" within ten minutes, "lately" within the hour, else "long".
function heard(lastSeen: string | undefined, now: number): "now" | "lately" | "long" {
  const ms = lastSeen ? now - Date.parse(lastSeen) : Infinity;
  return ms < 10 * 60_000 ? "now" : ms < 60 * 60_000 ? "lately" : "long";
}

export function targetPaddock(target: Polygon, paddocks: Paddock[]) {
  const c = interiorPoint(target);
  const p = paddocks.find((p) => inside(c, p.geometry));
  return p && areaHa(target) >= areaHa(p.geometry) / 2 ? p.name : undefined;
}

// The reasoning, two lines until clicked.
export function Why({ text }: { text: string }) {
  const ref = useRef<HTMLParagraphElement>(null);
  const [open, setOpen] = useState(false);
  const [more, setMore] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && !open) setMore(el.scrollHeight > el.clientHeight + 1);
  }, [text, open]);
  const toggle = () => more && setOpen(!open);
  return (
    <p ref={ref} className={"why" + (open ? " open" : "") + (more ? " more" : "")} onClick={toggle}
      role={more ? "button" : undefined} tabIndex={more ? 0 : undefined} aria-expanded={more ? open : undefined}
      onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), toggle())}>
      {text}
    </p>
  );
}

// Name a collar, then show what the device needs: endpoint, its key (only now), our public key.
function AddCollar({ herdId }: { herdId: string }) {
  const [step, setStep] = useState<"idle" | "name">("idle");
  const [name, setName] = useState("");
  const [made, setMade] = useState<NewCollar>();
  const [err, setErr] = useState<string>();
  // The pilot's "Add a collar" opens the name field here.
  const asked = addCollar.use((n) => n);
  const first = useRef(asked);
  useEffect(() => {
    if (asked !== first.current) setStep("name");
  }, [asked]);
  const create = async () => {
    setErr(undefined);
    try {
      setMade(await api.createCollar({ herd_id: herdId, name: name.trim() || undefined }));
      setStep("idle");
      setName("");
      await store.refreshHerd();
    } catch (e) {
      setErr((e as Error).message);
    }
  };
  if (made)
    return (
      <div className="addcollar">
        {made.endpoint ? <Copy label="endpoint" value={made.endpoint} /> : <p className="dim nocollar">{made.no_endpoint} <a href="#/settings/server">Settings</a></p>}
        <Copy label="key" value={made.key} />
        <Copy label="public key" value={made.public_key} />
        <Button small kind="plain" onClick={() => setMade(undefined)}>Done</Button>
      </div>
    );
  if (step === "name")
    return (
      <form className="addcollar row" onSubmit={(e) => { e.preventDefault(); void create(); }}>
        <Input autoFocus className="sm" placeholder="Name" aria-label="Collar name" value={name} onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.stopPropagation();
            setStep("idle");
          }} />
        <Button small kind="primary" type="submit">Add</Button>
        {err && <span className="mono err">{err}</span>}
      </form>
    );
  return (
    <div className="addcollar">
      <Button small onClick={() => setStep("name")}>Add collar</Button>
    </div>
  );
}
