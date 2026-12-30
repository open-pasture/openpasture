// The county's drought, a square a week and a row a year: how long the dry spells last, and when in
// the year they come. A week pressed is the day the page goes to.

import { useState } from "react";
import type { DroughtClass } from "../../api/library";
import { Tip, useWidth } from "./Bits";
import { dayText, daysBetween, droughtWord, weekOf } from "./words";

const LABEL = 40, ROW = 18, HEAD = 18, COLS = 53;
const CLASSES = [-1, 0, 1, 2, 3, 4] as const;

export function DroughtWeeks({ weeks, day, pick }: { weeks: [from: string, of: DroughtClass][]; day?: string; pick(day: string): void }) {
  const [box, width] = useWidth<HTMLDivElement>();
  const [over, setOver] = useState<number>();
  const years = [...new Set(weeks.map(([d]) => d.slice(0, 4)))].sort().reverse();
  const pitch = Math.max(0, (width - LABEL) / COLS);
  const gap = pitch > 8 ? 2 : 1;
  const place = (from: string) => ({ x: LABEL + weekOf(from) * pitch, y: HEAD + years.indexOf(from.slice(0, 4)) * ROW });
  // A week runs from its Tuesday to the next: the last one to start by a day holds it.
  const held = day === undefined ? undefined : weeks.findLast(([from]) => from <= day && daysBetween(from, day) < 7);
  const H = HEAD + years.length * ROW;
  const o = over === undefined ? undefined : weeks[over];

  return (
    <div className="lchart" ref={box}>
      <svg width={width} height={H} role="img" aria-label="Drought each week"
        onPointerMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const col = Math.floor((e.clientX - r.left - LABEL) / pitch), row = Math.floor((e.clientY - r.top - HEAD) / ROW);
          const i = weeks.findIndex(([d]) => d.slice(0, 4) === years[row] && weekOf(d) === col);
          setOver(i < 0 ? undefined : i);
        }}
        onPointerLeave={() => setOver(undefined)}
        onClick={() => o && pick(o[0])}>
        {["Jan", "Apr", "Jul", "Oct"].map((m, i) => <text key={m} className="ltick" x={LABEL + i * 13 * pitch} y={11}>{m}</text>)}
        {years.map((y, i) => <text key={y} className="ltick" x={0} y={HEAD + i * ROW + 12}>{y}</text>)}
        {weeks.map(([from, c], i) => {
          const { x, y } = place(from);
          return <rect key={from} className={`ld${c < 0 ? "n" : c}`} data-on={i === over || (held && held[0] === from) || undefined} x={x} y={y} width={Math.max(1, pitch - gap)} height={ROW - gap - 1} rx={2} />;
        })}
      </svg>
      {o && (
        <Tip x={place(o[0]).x + pitch / 2} y={place(o[0]).y} width={width}>
          <b>{droughtWord(o[1])}</b>
          <span>the week of {dayText(o[0])}</span>
        </Tip>
      )}
      <ul className="llegend">
        {CLASSES.map((c) => <li key={c}><i className={`ld${c < 0 ? "n" : c}`} />{droughtWord(c)}</li>)}
      </ul>
    </div>
  );
}
