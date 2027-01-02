// Settings > Farm: what looking things up may cost, and what it did.

import { useState } from "react";
import { alexandria, type Call, type Spending } from "../../api/library";
import { ActionError } from "../../shell/ActionError";
import { useAction } from "../../store/action";
import { useCan } from "../../store/me";
import { useRead } from "../../store/reads";
import { Button, Input } from "../../ui";
import { Check } from "../../ui/Check";
import { num } from "../../units";
import { when } from "./Bits";
import { plural } from "./words";

const MOST = 100_000;

export function LandCredits() {
  const owner = useCan("owner");
  const [saved, setSaved] = useState<Spending>();
  const read = useRead(() => alexandria.spending(), []);
  const s = saved ?? read.data;
  const save = useAction(alexandria.limits, { after: setSaved });
  if (read.error && !s) return <p className="err">{read.error}</p>;
  if (!s) return null;
  if (!s.key) return <p>Nothing is spent without a Firecrawl key.</p>;
  return (
    <div className="lcredits">
      <Limit key={s.daily_credits} s={s} disabled={!owner || save.busy} set={(daily_credits) => void save.run({ daily_credits })} />
      <Check checked={s.automatic} disabled={!owner || save.busy} onChange={(automatic) => void save.run({ automatic })}>Keep weather alerts, drought, rain and photos current by itself</Check>
      <p className="mono">{plural(s.spent_today, "credit")} in the last 24 hours, {num(s.spent_30_days)} in 30 days</p>
      <ActionError action={save} />
      <Calls />
    </div>
  );
}

function Limit({ s, disabled, set }: { s: Spending; disabled: boolean; set(n: number): void }) {
  const [v, setV] = useState(String(s.daily_credits));
  const n = /^\d{1,6}$/.test(v.trim()) ? Number(v) : undefined;
  const ok = n !== undefined && n <= MOST;
  return (
    <form className="line" onSubmit={(e) => { e.preventDefault(); if (ok) set(n); }}>
      <label htmlFor="lcredits">At most</label>
      <Input id="lcredits" className="sm" mono inputMode="numeric" value={v} disabled={disabled} onChange={(e) => setV(e.target.value)} />
      <span>credits a day</span>
      {v !== String(s.daily_credits) && <Button small type="submit" disabled={!ok || disabled}>Save</Button>}
    </form>
  );
}

const who = (by: Call["by"]) => by?.name ?? (by?.via === "brain" ? "The decision engine" : by?.via === "system" ? "By itself" : "The app");

function Calls() {
  const [open, setOpen] = useState(false);
  const calls = useRead(open ? () => alexandria.calls(50) : null, [open]);
  return (
    <details className="lmore" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>What was asked</summary>
      {calls.error && <p className="err">{calls.error}</p>}
      {calls.data && !calls.data.length && <p>Nothing yet.</p>}
      {!!calls.data?.length && (
        <div className="ltable">
          <table className="tbl">
            <thead><tr><th>When</th><th>Credits</th><th>By</th><th>Source</th></tr></thead>
            <tbody>
              {calls.data.map((c: Call) => (
                <tr key={c.id} title={c.error?.message}>
                  <td>{when(c.at)}</td><td>{c.credits}</td><td>{who(c.by)}</td><td>{c.provider}/{c.capability}{c.status !== "ok" && ` (${c.error?.message ?? c.status})`}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </details>
  );
}
