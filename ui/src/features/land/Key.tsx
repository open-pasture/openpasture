import { useEffect, useState } from "react";
import { touchUI } from "../m/phone";
import type { Step } from "./cells";
import { landHere, landKey } from "./state";

const fill = (s: Step) => <i style={{ background: s.color, opacity: s.opacity }} />;
const WAIT_MS = 150;

const dayText = (d: string) => new Date(`${d}T12:00:00Z`).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });

// What the colours of the land layer mean, the cell under the pointer, and for greenness the day.
export function LandKeyCard() {
  const k = landKey.use((v) => v);
  const here = landHere.use((v) => v);
  if (!k) return null;
  return (
    <div className="landkey" role="group" aria-label={`${k.title} key`}>
      <b>{k.title}</b>
      {k.error && <span className="err">{k.error}</span>}
      {k.strip
        ? <div className="strip"><div>{k.steps.map((s) => <span key={s.label}>{fill(s)}</span>)}</div><p><span>bare or dormant</span><span>dense</span></p></div>
        : <ul>{k.steps.map((s) => <li key={s.label}>{fill(s)}<span>{s.label}</span></li>)}</ul>}
      {k.days && k.days.length > 1 && k.day && <Days days={k.days} day={k.day} pick={k.pick!} />}
      <p className="here">{here || `${touchUI() ? "Tap" : "Point at"} the map to read it.`}</p>
    </div>
  );
}

// Sliding through three years asks only for the days it rests on.
function Days({ days, day, pick }: { days: string[]; day: string; pick(d: string): void }) {
  const [i, setI] = useState(days.indexOf(day));
  useEffect(() => {
    if (days[i] === undefined || days[i] === day) return;
    const t = setTimeout(() => pick(days[i]), WAIT_MS);
    return () => clearTimeout(t);
  }, [i, days, day, pick]);
  return (
    <label className="day">
      <span className="mono">{dayText(days[i] ?? day)}</span>
      <input type="range" min={0} max={days.length - 1} value={i} onChange={(e) => setI(Number(e.target.value))} aria-label="Satellite day" aria-valuetext={dayText(days[i] ?? day)} />
    </label>
  );
}
