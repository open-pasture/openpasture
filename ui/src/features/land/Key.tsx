import { useEffect, useRef, useState } from "react";
import { Icon } from "../../ui/icons";
import { touchUI } from "../m/phone";
import type { Step } from "./cells";
import { landHere, landKey } from "./state";

const fill = (s: Step) => <i style={{ background: s.color, opacity: s.opacity }} />;
const WAIT_MS = 150;
// A day of the year on screen, while it plays.
const PLAY_MS = 120;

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
        ? <div className="strip"><div>{k.steps.map((s) => <span key={s.label}>{fill(s)}</span>)}</div><p><span>{k.strip[0]}</span><span>{k.strip[1]}</span></p></div>
        : <ul>{k.steps.map((s) => <li key={s.label}>{fill(s)}<span>{s.label}</span></li>)}</ul>}
      {k.days && k.days.length > 1 && k.day && <Days days={k.days} day={k.day} today={k.today} pick={k.pick!} />}
      {k.note && <span>{k.note}</span>}
      <p className="here">{here || `${touchUI() ? "Tap" : "Point at"} the map to read it.`}</p>
    </div>
  );
}

// What day it is, in words: the days ahead are a forecast.
export const dayLabel = (d: string, today?: string) => (!today || d < today ? dayText(d) : d === today ? "Today" : `${dayText(d)}, if left ungrazed`);

// Sliding through three years asks only for the days it rests on.
function Days({ days, day, today, pick }: { days: string[]; day: string; today?: string; pick(d: string): Promise<void> }) {
  const [i, setI] = useState(days.indexOf(day));
  const [playing, setPlaying] = useState(false);
  useEffect(() => {
    if (playing || days[i] === undefined || days[i] === day) return;
    const t = setTimeout(() => void pick(days[i]), WAIT_MS);
    return () => clearTimeout(t);
  }, [i, days, day, pick, playing]);
  // Each day waits for the one before it to be drawn, so a slow line plays slower and skips nothing.
  const from = useRef(i);
  from.current = i;
  // New with every day drawn, and does the same.
  const show = useRef(pick);
  show.current = pick;
  useEffect(() => {
    if (!playing) return;
    let live = true;
    void (async () => {
      const start = from.current >= days.length - 1 ? 0 : from.current + 1;
      for (let n = start; live && n < days.length; n++) {
        setI(n);
        await Promise.all([show.current(days[n]), new Promise((r) => setTimeout(r, PLAY_MS))]);
      }
      if (live) setPlaying(false);
    })();
    return () => {
      live = false;
    };
  }, [playing, days]);
  const label = dayLabel(days[i] ?? day, today);
  return (
    <div className="day">
      <span className="mono">{label}</span>
      <div>
        <button type="button" className="btn quiet" onClick={() => setPlaying(!playing)} aria-label={playing ? "Pause" : "Play the days"}><Icon name={playing ? "pause" : "play"} size={14} /></button>
        <input type="range" min={0} max={days.length - 1} value={i} onChange={(e) => { setPlaying(false); setI(Number(e.target.value)); }} aria-label="Day" aria-valuetext={label} />
      </div>
    </div>
  );
}
