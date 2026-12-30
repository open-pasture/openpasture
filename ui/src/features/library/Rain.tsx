// Every year's rain since 1895 beside a normal one, and the months of one year. A year pressed is
// the year the page goes to.

import { useEffect, useRef, useState } from "react";
import type { ClimateMonth, ClimateYear } from "../../api/library";
import { num, useUnits } from "../../units";
import { temp } from "../b/weather";
import { Tip, useWidth } from "./Bits";
import { monthName, rainIn, rainText, rainUnit, ticks } from "./words";

const H = 172, TOP = 12, FOOT = 20;
const GUTTER = 44; // the axis, as .lchart.yaxis
const LEAST = 5; // px a year: narrower than this the chart scrolls

// A bar standing on `base`, its top corners rounded.
const bar = (x: number, w: number, y: number, base: number) => {
  const r = Math.min(4, w / 2, base - y);
  return `M${x} ${base}V${y + r}Q${x} ${y} ${x + r} ${y}H${x + w - r}Q${x + w} ${y} ${x + w} ${y + r}V${base}Z`;
};

export function RainYears({ years, normal, chosen, pick }: { years: ClimateYear[]; normal: number | null; chosen?: number; pick(year: number): void }) {
  const u = useUnits();
  const [box, all] = useWidth<HTMLDivElement>();
  const width = Math.max(0, all - GUTTER);
  const scroll = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState<number>();
  const W = Math.max(width, years.length * LEAST);
  const pitch = W / Math.max(1, years.length);
  const most = Math.max(...years.map((y) => y[1]), normal ?? 0);
  const base = H - FOOT;
  const y = (mm: number) => base - (mm / most) * (base - TOP);
  // Now is at the right.
  useEffect(() => {
    if (scroll.current) scroll.current.scrollLeft = scroll.current.scrollWidth;
  }, [W]);
  const first = years[0]?.[0] ?? 0;
  const lines = ticks(rainIn(most, u.units)).filter((t) => t > 0);
  const mm = (shown: number) => (u.units === "imperial" ? shown * 25.4 : shown);
  const gap = pitch > 4 ? 2 : 1;
  const o = over === undefined ? undefined : years[over];
  const left = over === undefined ? 0 : (over + 0.5) * pitch - (scroll.current?.scrollLeft ?? 0);

  return (
    <div className="lchart yaxis" ref={box}>
      <div className="lscroll" ref={scroll}>
        <svg width={W} height={H} role="img" aria-label={`Rain each year from ${first} to ${years.at(-1)?.[0]}`}
          onPointerMove={(e) => setOver(Math.max(0, Math.min(years.length - 1, Math.floor((e.clientX - e.currentTarget.getBoundingClientRect().left) / pitch))))}
          onPointerLeave={() => setOver(undefined)}
          onClick={() => over !== undefined && pick(years[over][0])}>
          {lines.map((t) => <line key={t} className="lgrid" x1={0} x2={W} y1={y(mm(t))} y2={y(mm(t))} />)}
          {years.map(([year, rain], i) => (
            <path key={year} className="lbar" data-on={year === chosen || i === over || undefined} d={bar(i * pitch + gap / 2, Math.min(24, pitch - gap), y(rain), base)} />
          ))}
          <line className="laxis" x1={0} x2={W} y1={base} y2={base} />
          {years.map(([year], i) => year % 20 === 0 && (i + 0.5) * pitch > 16 && W - (i + 0.5) * pitch > 16 && <text key={year} className="ltick" x={(i + 0.5) * pitch} y={H - 5} textAnchor="middle">{year}</text>)}
          {normal !== null && <line className="lnormal" x1={0} x2={W} y1={y(normal)} y2={y(normal)} />}
        </svg>
      </div>
      {lines.map((t) => <span key={t} className="lyt" style={{ top: y(mm(t)) }}>{num(t)} {rainUnit(u.units)}</span>)}
      {o && (
        <Tip x={GUTTER + left} y={y(o[1])} width={all}>
          <b>{rainText(o[1], u.units)}</b> in {o[0]}
          {normal !== null && <span>{rainText(Math.abs(o[1] - normal), u.units)} {o[1] >= normal ? "over" : "under"} normal</span>}
          {o[2] !== null && <span>{temp(o[2], u.units)} on average</span>}
        </Tip>
      )}
    </div>
  );
}

// One year's months: the rain that fell, and a line where a normal month reaches.
export function RainMonths({ months, chosen }: { months: ClimateMonth[]; chosen?: string }) {
  const u = useUnits();
  const [box, width] = useWidth<HTMLDivElement>();
  const [over, setOver] = useState<number>();
  const HM = 132, base = HM - FOOT;
  const most = Math.max(1, ...months.flatMap((m) => [m.rain_mm ?? 0, m.normal_rain_mm ?? 0]));
  const y = (mm: number) => base - (mm / most) * (base - TOP);
  const pitch = width / 12;
  const w = Math.max(4, Math.min(24, pitch - 8));
  const at = (m: ClimateMonth) => (Number(m.month.slice(5, 7)) - 0.5) * pitch;
  const o = over === undefined ? undefined : months.find((m) => Number(m.month.slice(5, 7)) === over + 1);
  return (
    <div className="lchart" ref={box}>
      <svg width={width} height={HM} role="img" aria-label="Rain each month beside a normal year"
        onPointerMove={(e) => setOver(Math.max(0, Math.min(11, Math.floor((e.clientX - e.currentTarget.getBoundingClientRect().left) / pitch))))}
        onPointerLeave={() => setOver(undefined)}>
        {months.map((m) => {
          const x = at(m);
          return (
            <g key={m.month}>
              {m.rain_mm !== null && m.rain_mm > 0 && <path className="lbar" data-on={m.month === chosen || m === o || undefined} d={bar(x - w / 2, w, y(m.rain_mm), base)} />}
              {m.normal_rain_mm !== null && <line className="lnormal solid" x1={x - w / 2 - 4} x2={x + w / 2 + 4} y1={y(m.normal_rain_mm)} y2={y(m.normal_rain_mm)} />}
              <text className="ltick" x={x} y={HM - 5} textAnchor="middle">{monthName(m.month).slice(0, pitch < 34 ? 1 : 3)}</text>
            </g>
          );
        })}
        <line className="laxis" x1={0} x2={width} y1={base} y2={base} />
      </svg>
      {o && o.rain_mm !== null && (
        <Tip x={at(o)} y={y(Math.max(o.rain_mm, o.normal_rain_mm ?? 0))} width={width}>
          <b>{rainText(o.rain_mm, u.units)}</b> in {monthName(o.month)}
          {o.normal_rain_mm !== null && <span>{rainText(o.normal_rain_mm, u.units)} is normal</span>}
          {o.temp_c !== null && <span>{temp(o.temp_c, u.units)}{o.normal_temp_c !== null && `, normally ${temp(o.normal_temp_c, u.units)}`}</span>}
        </Tip>
      )}
    </div>
  );
}
