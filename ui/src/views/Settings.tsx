import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { api, type Brain, type BrainTest, type CollarAddressCheck, type CollarAddressStep, type HostedKey, type NewHostedKey, type SecretName, type SecretStatus, type Settings } from "../api";
import { guarded, SETTINGS, settingsSections, type SettingsGroup } from "../registry";
import { useAction } from "../store/action";
import { useCan } from "../store/me";
import { useRead } from "../store/reads";
import { loadServer, useServer } from "../store/server";
import { useStore } from "../store";
import { ActionError } from "../shell/ActionError";
import { isDesktop } from "../shell/desktop";
import { Button, Copy, Input } from "../ui";
import { AppToken } from "../features/rules/AppToken";
import { ENGINE_ABOUT, engineState, grouped, isAddress, SECRET_LABEL, slug, testWords } from "./settings-model";
import "./settings.css";

// #/settings: a few plain groups (registry.ts SETTINGS_GROUPS), everyday ones first, each row
// saying what it is for. #/settings/<label>, like #/settings/server, opens on that row.
interface Row { id: string; group: SettingsGroup; label: string; about?: ReactNode; order: number; node: ReactNode }

export function SettingsView({ rest }: { rest: string }) {
  // The built-in rows write owner-only settings and secrets.
  const owner = useCan("owner");
  const [settings, setSettings] = useState<Settings>();
  const [secrets, setSecrets] = useState<SecretStatus[]>([]);
  const reload = async () => {
    const [s, k] = await Promise.all([api.settings(), api.secrets()]);
    setSettings(s);
    setSecrets(k);
  };
  useEffect(() => {
    if (owner) void reload();
  }, [owner]);
  const added = settingsSections.use().map((s): Row => ({ ...s, node: guarded(s.id, <s.Section />) }));
  const box = useRef<HTMLDivElement>(null);
  const loaded = !owner || !!settings;
  useOpenOn(box, loaded ? rest : "");
  const isSet = (n: SecretName) => secrets.some((s) => s.name === n && s.set);
  if (!loaded) return <div className="settings" />;

  const core: Row[] = settings && owner ? [
    {
      id: "daily", group: "Farm", label: "Daily decision", order: SETTINGS.daily,
      about: "At this time each day, openpasture decides for every herd with collars: stay, move, or ask you something. A move waits for your OK unless you set that herd to move on its own.",
      node: <Daily key={settings.decision_time} settings={settings} onSaved={setSettings} />,
    },
    {
      id: "land", group: "Farm", label: "Land data", order: SETTINGS.land,
      about: "Weather, soils, flood zones and greenness come without a key. A Firecrawl key adds weather alerts, drought, rain since 1895, satellite photos and research to Land, to the daily decision and for your agents.",
      node: <Secret name="firecrawl_api_key" set={isSet("firecrawl_api_key")} onSaved={reload} />,
    },
    {
      id: "engine", group: "Advanced", label: "Decision engine", order: SETTINGS.engine,
      about: "What decides each day whether a herd stays or moves. Pick one: it is used from the next decision on.",
      node: <Engines settings={settings} isSet={isSet} onSaved={reload} />,
    },
    {
      id: "server", group: "Advanced", label: "Server", order: SETTINGS.server,
      about: "The openpasture program on this farm's computer, and the addresses phones and collars reach it at.",
      node: <Server settings={settings} onSaved={setSettings} />,
    },
    {
      id: "keys", group: "Advanced", label: "Keys for other farms", order: SETTINGS.keys,
      about: "Lets another openpasture server use this one's decision engine. Make a key for it here, then enter it there under Decision engine, openpasture. It can't share Codex.",
      node: <HostedKeys />,
    },
  ] : [];

  return (
    <div className="settings" ref={box}>
      {grouped([...core, ...added]).map((g) => {
        // A row named like its group (People) goes by the group's heading alone.
        const alone = g.rows.length === 1 && g.rows[0].label === g.group;
        return (
          <section key={g.group} className="setg" data-outline={g.group} data-slug={slug(g.group)} aria-label={g.group}>
            <h2>{g.group}</h2>
            {g.rows.map((r) => (
              // A section renders straight into .setbody, so one with nothing to show leaves it
              // empty, and its row hides (settings.css).
              <section key={r.id} className="srow" data-slug={slug(r.label)} aria-label={r.label}>
                <div className="sethead">
                  {!alone && <h3>{r.label}</h3>}
                  {r.about && <p>{r.about}</p>}
                </div>
                <div className="setbody">{r.node}</div>
              </section>
            ))}
          </section>
        );
      })}
    </div>
  );
}

// How long a link's row is kept in place while the rows above it load.
const SETTLE_MS = 2500;

// Open on the row (or group) the link names, and hold it there while the rest fills in, until the
// reader scrolls.
function useOpenOn(box: { current: HTMLDivElement | null }, rest: string) {
  useEffect(() => {
    const el = box.current;
    const want = slug(decodeURIComponent(rest));
    if (!el || !want) return;
    const go = () => {
      const all = [...el.querySelectorAll<HTMLElement>("[data-slug]")];
      all.find((x) => x.dataset.slug === want && x.offsetHeight > 0)?.scrollIntoView({ block: "start" });
    };
    const ro = new ResizeObserver(go);
    const stop = () => ro.disconnect();
    [...el.children].forEach((c) => ro.observe(c));
    go();
    const t = setTimeout(stop, SETTLE_MS);
    const HANDS = ["wheel", "touchmove", "pointerdown", "keydown"] as const;
    HANDS.forEach((e) => window.addEventListener(e, stop, { passive: true }));
    return () => {
      stop();
      clearTimeout(t);
      HANDS.forEach((e) => window.removeEventListener(e, stop));
    };
  }, [rest]); // eslint-disable-line react-hooks/exhaustive-deps
}

// ---- the decision engine --------------------------------------------------------

function Engines({ settings, isSet, onSaved }: { settings: Settings; isSet: (n: SecretName) => boolean; onSaved: () => void }) {
  const [brains, setBrains] = useState<Brain[] | null>(null);
  const [test, setTest] = useState<BrainTest | "running">();
  const load = () => api.brains().then(setBrains).catch(() => setBrains(null));
  useEffect(() => {
    void load();
  }, []);
  const sel = settings.brain.id;

  const choose = async (b: Brain) => {
    if (b.id === sel) return;
    setTest(undefined);
    await api.updateSettings({ brain: { id: b.id, model: b.models[0] ?? null } });
    onSaved();
  };
  const runTest = async () => {
    setTest("running");
    try {
      setTest(await api.testBrain(sel));
    } catch (e) {
      setTest({ ok: false, detail: (e as Error).message, ms: 0 });
    }
  };

  if (!brains) return null;
  return (
    <ul className="brains engines" role="radiogroup" aria-label="Decision engine">
      {brains.map((b) => {
        const on = b.id === sel;
        const s = engineState(b, on);
        return (
          <li key={b.id} className={on ? "on" : undefined}>
            <button type="button" role="radio" aria-checked={on} onClick={() => choose(b)}>
              <i className="epick" aria-hidden="true" />
              <span className="ename">{b.name}</span>
              <span className="estate" data-tone={s.tone}>{s.text}</span>
              <span className="eabout">{ENGINE_ABOUT[b.id]}</span>
            </button>
            {on && (
              <div className="more">
                {b.needs.map((n) => (
                  <Secret key={n} name={n} set={isSet(n)} onSaved={() => { onSaved(); void load(); }} />
                ))}
                {b.models.length > 1 && (
                  <Named label="Model">
                    {(id) => (
                      <select id={id} className="input sm mono" value={settings.brain.model ?? b.models[0]}
                        onChange={async (e) => { await api.updateSettings({ brain: { id: b.id, model: e.target.value } }); onSaved(); }}>
                        {b.models.map((m) => <option key={m}>{m}</option>)}
                      </select>
                    )}
                  </Named>
                )}
                <div className="line etest">
                  <Button small onClick={runTest} disabled={test === "running"}>{test === "running" ? "Testing" : "Test"}</Button>
                  {test && test !== "running"
                    ? <span className={test.ok ? "ok" : "err"} role="status">{testWords(test)}</span>
                    : <span className="dim">Makes one trial decision. Nothing goes to the collars.</span>}
                </div>
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

// Keys this server issues so other servers can decide (and text, once relaying is on) through it.
function HostedKeys() {
  const [keys, setKeys] = useState<HostedKey[] | null>(null);
  const [made, setMade] = useState<NewHostedKey>();
  const load = () => api.hostedKeys().then(setKeys).catch(() => setKeys(null));
  useEffect(() => {
    void load();
  }, []);
  if (!keys) return null;
  return (
    <div className="device">
      {keys.map((k) => (
        <div className="line" key={k.id}>
          <code className="grow mono dim">{k.label || k.id}</code>
          <span className="mono dim">{k.last_used ? `last used ${k.last_used.slice(0, 10)}` : `made ${k.created_at.slice(0, 10)}`}</span>
          <Button small kind="plain" aria-label={`Revoke ${k.label || k.id}`} onClick={async () => { await api.deleteHostedKey(k.id); if (made?.id === k.id) setMade(undefined); void load(); }}>Revoke</Button>
        </div>
      ))}
      {made && (
        <>
          <Copy label="key" value={made.key} />
          <p className="shint">Copy it now: it isn't shown again.</p>
        </>
      )}
      <div className="line">
        <Button small onClick={async () => { setMade(await api.createHostedKey()); void load(); }}>Make a key</Button>
      </div>
    </div>
  );
}

// The farm-local time of the daily decision.
function Daily({ settings, onSaved }: { settings: Settings; onSaved: (s: Settings) => void }) {
  const [v, setV] = useState(settings.decision_time);
  const tz = useStore((s) => s.state?.farm?.timezone);
  const save = async () => {
    if (/^\d\d:\d\d$/.test(v) && v !== settings.decision_time) onSaved(await api.updateSettings({ decision_time: v }));
  };
  return (
    <form className="line" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <span>Decide at</span>
      <Input mono type="time" className="sm" value={v} onChange={(e) => setV(e.target.value)} onBlur={save}
        onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); void save(); } }} aria-label="Daily decision time" />
      {tz && <span className="dim">farm time ({tz.replace(/_/g, " ")})</span>}
    </form>
  );
}

// ---- fields ------------------------------------------------------------------

// A control under its name, with a line about it when it needs one.
function Named({ label, hint, children }: { label: string; hint?: ReactNode; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <div className="snamed">
      <label htmlFor={id}>{label}</label>
      {children(id)}
      {hint && <p className="shint">{hint}</p>}
    </div>
  );
}

function Secret({ name, set, onSaved }: { name: SecretName; set: boolean; onSaved: () => void }) {
  const [v, setV] = useState("");
  const save = async () => {
    if (!v.trim()) return;
    await api.setSecret(name, v.trim());
    setV("");
    onSaved();
  };
  return (
    <Named label={SECRET_LABEL[name] ?? "Key"}>
      {(id) => (
        <form className="line" onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <Input id={id} mono type={isAddress(name) ? "text" : "password"} value={v} onChange={(e) => setV(e.target.value)}
            placeholder={set ? "••••••••  saved" : "Not set"} />
          {v && <Button small kind="primary" type="submit">Save</Button>}
          {set && !v && <Button small kind="plain" onClick={async () => { await api.deleteSecret(name); onSaved(); }}>Remove</Button>}
        </form>
      )}
    </Named>
  );
}

// ---- server ------------------------------------------------------------------

function Server({ settings, onSaved }: { settings: Settings; onSaved: (s: Settings) => void }) {
  const [s, setS] = useState(settings.server);
  const info = useServer();
  // The desktop app keeps the server on this computer (127.0.0.1); collars reach it through the collar address.
  const desktop = isDesktop();
  const dirty = (!desktop && s.bind !== settings.server.bind) || s.port !== settings.server.port || (s.public_url ?? "") !== (settings.server.public_url ?? "");
  const save = useAction(
    () => api.updateSettings({ server: { ...(desktop ? {} : { bind: s.bind }), port: s.port, public_url: s.public_url?.trim() || null } }),
    { after: (next) => { onSaved(next); void loadServer(true); } },
  );
  const restart = info && (info.port !== settings.server.port || (!desktop && info.bind !== settings.server.bind));
  return (
    <div className="server">
      <form className="server" onSubmit={(e) => { e.preventDefault(); void save.run(); }}>
        <div className="line saddrs">
          {!desktop && (
            <Named label="Listens on">
              {(id) => <Input id={id} mono value={s.bind} onChange={(e) => setS({ ...s, bind: e.target.value })} />}
            </Named>
          )}
          <Named label="Port">
            {(id) => <Input id={id} mono value={String(s.port)} inputMode="numeric" onChange={(e) => setS({ ...s, port: Number(e.target.value.replace(/\D/g, "")) || 0 })} className="port" />}
          </Named>
        </div>
        {!desktop && <p className="shint">127.0.0.1 is this computer only; 0.0.0.0 lets others on your network in.</p>}
        {info && (
          <p className="mono dim saddr">
            <span>Running at {info.bind}:{info.port}</span>
            {info.lan_url && <span>{info.lan_url.replace(/^https?:\/\//, "")} on the network</span>}
            {restart && <span>the new address applies when openpasture restarts</span>}
          </p>
        )}
        <Named label="Public address" hint="An https address that reaches this server from anywhere. Alerts on phones, replies by text and sign-in links away from home need one.">
          {(id) => <Input id={id} mono value={s.public_url ?? ""} placeholder="https://" onChange={(e) => setS({ ...s, public_url: e.target.value })} />}
        </Named>
        <ActionError action={save} />
        {dirty && <div className="line"><Button small kind="primary" type="submit" disabled={save.busy}>Save</Button></div>}
      </form>
      <CollarAddress saved={settings.server.collar_url} suggest={settings.server.public_url} onSaved={(collar_url) => onSaved({ ...settings, server: { ...settings.server, collar_url } })} />
      <AppToken />
    </div>
  );
}

const STEP_WORD: Record<CollarAddressStep, string> = { address: "address", dns: "name", https: "https", server: "this server" };

// Where collars reach this server. Checked (the name, https, and that it really is this server)
// before it can be used, then confirmed: it goes into every collar, and a wrong one costs a day
// of silence before collars fall back.
function CollarAddress({ saved, suggest, onSaved }: { saved?: string; suggest?: string; onSaved: (url?: string) => void }) {
  const id = useId();
  const [url, setUrl] = useState(saved ?? "");
  const [checked, setChecked] = useState<CollarAddressCheck>();
  const typed = url.trim().replace(/\/+$/, "");
  const check = useAction((u: string) => api.checkCollarAddress(u), { after: (c) => setChecked(c) });
  const use = useAction((u: string | null) => api.setCollarAddress(u), {
    after: (r) => {
      setChecked(undefined);
      onSaved(r.collar_url);
      void loadServer(true);
    },
  });
  const same = typed === (saved ?? "");
  const fresh = checked && checked.url === typed;
  const status = useRead(() => api.collarAddress(), [saved]);
  return (
    <form className="caddr" onSubmit={(e) => { e.preventDefault(); if (typed) void check.run(typed); }}>
      <label className="slabel" htmlFor={id}>Collar address</label>
      <div className="line">
        <Input id={id} mono value={url} placeholder={suggest?.startsWith("https://") ? suggest : "https://"} className="grow"
          onChange={(e) => { setUrl(e.target.value); setChecked(undefined); check.clear(); use.clear(); }} />
        {typed && !same && <Button small type="submit" disabled={check.busy}>{check.busy ? "Checking" : "Check"}</Button>}
        {!typed && saved && <Button small kind="plain" disabled={use.busy} onClick={() => void use.run(null)}>Remove</Button>}
      </div>
      {!typed && !saved && <p className="dim cnote">Collars need an https address that reaches this computer, such as a named tunnel or your own domain.</p>}
      {fresh && (
        <p className="mono csteps">
          {(["address", "dns", "https", "server"] as const).map((k) => (
            <span key={k} data-ok={checked.passed.includes(k) || undefined} data-failed={checked.failed === k || undefined}>{STEP_WORD[k]}</span>
          ))}
        </p>
      )}
      {fresh && checked.problem && <p className="err cnote">{checked.problem}</p>}
      {fresh && checked.ok && (
        <div className="cconfirm">
          <p className="cnote">Every collar gets <span className="mono">{checked.endpoint}</span> in its next config. If it stops reaching this server, collars go quiet for up to a day before they fall back.</p>
          <div className="line"><Button small kind="primary" disabled={use.busy} onClick={() => void use.run(checked.url)}>Use for collars</Button></div>
        </div>
      )}
      {status.data && <Moving status={status.data} />}
      <ActionError action={check} />
      <ActionError action={use} />
    </form>
  );
}
// Collars keep their old address until a report through the new one shows they moved (and go
// back to it if the new one fails for a day), so an older address must keep working until then.
function Moving({ status }: { status: { moving: { endpoint?: string | null; collars: number }[]; fixed: number } }) {
  const n = (k: number) => `${k} collar${k === 1 ? "" : "s"}`;
  const old = status.moving.filter((m) => m.endpoint);
  const unknown = status.moving.filter((m) => !m.endpoint).reduce((t, m) => t + m.collars, 0);
  if (!old.length && !unknown && !status.fixed) return null;
  return (
    <>
      {old.map((m) => (
        <p key={m.endpoint!} className="cnote">{n(m.collars)} still reach this server through <span className="mono">{m.endpoint!.replace(/\/collar\/v1$/, "")}</span>. Keep it working until they move.</p>
      ))}
      {unknown > 0 && <p className="dim cnote">{n(unknown)} haven't reported through this address yet.</p>}
      {status.fixed > 0 && <p className="dim cnote">{n(status.fixed)} take no new address and keep the one they were set up with.</p>}
    </>
  );
}
