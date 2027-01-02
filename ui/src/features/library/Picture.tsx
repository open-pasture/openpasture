// The ground from above: satellite photos on record, or how green each cell was on a clear day, with
// the farm's paddocks drawn on. A paddock pressed is the one the page goes to.

import { useEffect, useMemo, useState } from "react";
import type { Paddock, Polygon } from "../../api";
import { library, type Photo } from "../../api/library";
import { land, type LandLayer } from "../../api/land";
import { inside, interiorPoint } from "../../geo";
import { features } from "../../store/d";
import { useRead } from "../../store/reads";
import { Segmented } from "../../ui";
import { useUnits } from "../../units";
import { paint, rule } from "../land/cells";
import { From, Out } from "./Bits";
import { awayText, crop, dayText, gridFrame, ground, nearest, path, PHOTO_DAYS, photoFor, pixel, type Frame } from "./words";

// Days that saw less of the farm than this would show mostly holes.
const MIN_CLEAR = 0.5;
type Mode = "photo" | "green";

export function Picture({ photos, day, paddocks, paddock, open }: {
  photos: Photo[]; day?: string; paddocks: Paddock[]; paddock?: Paddock; open(id: string): void;
}) {
  const u = useUnits();
  const passes = useRead(() => land.passes(), []);
  const days = useMemo(() => {
    const all = passes.data ?? [];
    const clear = all.filter((p) => p.clear >= MIN_CLEAR);
    return (clear.length ? clear : all).map((p) => ({ date: p.date }));
  }, [passes.data]);
  const [mode, setMode] = useState<Mode>("photo");
  // What was picked by hand holds until the page goes to another day.
  const [picked, setPicked] = useState<{ photo?: number; green?: string }>({});
  useEffect(() => setPicked({}), [day]);

  const shown: Mode = !photos.length ? "green" : !days.length ? "photo" : mode;
  const photo = photos.find((p) => p.id === picked.photo) ?? photoFor(photos, day);
  const green = picked.green ?? nearest(days, day)?.date;
  if (!photos.length && !days.length) return null;

  return (
    <div className="lpic">
      <div className="lpicmain">
        {shown === "photo" && photo
          ? <PhotoView photo={photo} paddocks={paddocks} paddock={paddock} open={open} />
          : green && <GreenView date={green} paddocks={paddocks} paddock={paddock} open={open} />}
      </div>
      <div className="lpicside">
        {photos.length > 0 && days.length > 0 && (
          <Segmented label="What to show" value={shown} onChange={setMode} options={[{ value: "photo", label: "Photo" }, { value: "green", label: "Greenness" }]} />
        )}
        {shown === "photo" && photo && (
          <>
            <p className="lpicday"><b>{dayText(photo.date)}</b>{day && <span>{awayText(photo.date, day)}{Math.abs(Date.parse(photo.date) - Date.parse(day)) > PHOTO_DAYS * 86400e3 && ". The nearest on record, not a picture of that day"}</span>}</p>
            {photos.length > 1 && (
              <ul className="lthumbs" aria-label="Photos on record">
                {[...photos].reverse().map((p) => (
                  <li key={p.id}>
                    <button type="button" aria-pressed={p.id === photo.id} onClick={() => setPicked((s) => ({ ...s, photo: p.id }))}>
                      <Thumb id={p.id} />
                      <span>{dayText(p.date)}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <From sources={photo.sources}>Copernicus Sentinel-2, {u.len(10)} a dot. </From>
          </>
        )}
        {shown === "green" && green && <GreenSide days={days.map((d) => d.date)} date={green} day={day} pick={(d) => setPicked((s) => ({ ...s, green: d }))} />}
      </div>
    </div>
  );
}

function Thumb({ id }: { id: number }) {
  const src = useRead(() => library.picture(id), [id]);
  return src.data ? <img src={src.data} alt="" /> : <i />;
}

function PhotoView({ photo, ...rest }: { photo: Photo } & Over) {
  const src = useRead(() => library.picture(photo.id), [photo.id]);
  if (src.error) return <p className="lnone">{src.error}</p>;
  return <Framed frame={photo} src={src.data} label={`The ground from above on ${dayText(photo.date)}`} {...rest} />;
}

function GreenView({ date, ...rest }: { date: string } & Over) {
  const l = useRead(() => land.layer("ndvi", date), [date]);
  const src = useMemo(() => l.data && drawn(l.data), [l.data]);
  if (l.error) return <p className="lnone">{l.error}</p>;
  if (!l.data) return <div className="lframe" />;
  return <Framed frame={gridFrame(l.data.bbox, l.data.nx, l.data.ny)} src={src} label={`How green the ground was on ${dayText(date)}`} dots {...rest} />;
}

// One pixel a cell, as on the map.
function drawn(l: LandLayer): string {
  const c = document.createElement("canvas");
  c.width = l.nx;
  c.height = l.ny;
  c.getContext("2d")!.putImageData(new ImageData(paint(l, rule("green", l)), l.nx, l.ny), 0, 0);
  return c.toDataURL();
}

// Resting on a day fetches it; sliding past doesn't.
const REST_MS = 150;
function GreenSide({ days, date, day, pick }: { days: string[]; date: string; day?: string; pick(d: string): void }) {
  const [i, setI] = useState(days.indexOf(date));
  useEffect(() => setI(days.indexOf(date)), [date, days]);
  useEffect(() => {
    if (days[i] === undefined || days[i] === date) return;
    const t = setTimeout(() => pick(days[i]), REST_MS);
    return () => clearTimeout(t);
  }, [i, days, date, pick]);
  const at = days[i] ?? date;
  const steps = rule("green", { name: "ndvi", meta: {}, bbox: [0, 0, 0, 0], cell_m: 0, nx: 0, ny: 0, values: [] }).steps;
  return (
    <>
      <p className="lpicday"><b>{dayText(at)}</b>{day && <span>{awayText(at, day)}</span>}</p>
      {days.length > 1 && (
        <label className="lslide">
          <input type="range" min={0} max={days.length - 1} value={Math.max(0, i)} onChange={(e) => setI(Number(e.target.value))} aria-label="Day" aria-valuetext={dayText(at)} />
          <span><span>{dayText(days[0])}</span><span>{dayText(days.at(-1)!)}</span></span>
        </label>
      )}
      <div className="lramp"><div>{steps.map((s) => <i key={s.label} style={{ background: s.color }} />)}</div><p><span>bare or dormant</span><span>dense</span></p></div>
      <p className="lfrom">{days.length} clear days. Greenness (NDVI) from <Out url="https://sentinels.copernicus.eu/copernicus/sentinel-2">Copernicus Sentinel-2</Out>.</p>
    </>
  );
}

interface Over { paddocks: Paddock[]; paddock?: Paddock; open(id: string): void }

// A picture with the farm's lines on it, all of it or round one paddock.
function Framed({ frame, src, label, dots, paddocks, paddock, open }: { frame: Frame; src?: string; label: string; dots?: boolean } & Over) {
  const edge = features.use((l) => l.find((f) => f.kind === "farm_boundary")?.geometry);
  const [over, setOver] = useState<string>();
  const v = crop(frame, paddock?.geometry);
  const under = (e: { clientX: number; clientY: number; currentTarget: Element }): Paddock | undefined => {
    const r = e.currentTarget.getBoundingClientRect();
    const at = ground(frame, v.x + ((e.clientX - r.left) / r.width) * v.w, v.y + ((e.clientY - r.top) / r.height) * v.h);
    return paddocks.find((p) => inside(at, p.geometry));
  };
  return (
    <div className="lframe" style={{ aspectRatio: `${v.w} / ${v.h}` }} data-over={over || undefined}>
      <svg viewBox={`${v.x} ${v.y} ${v.w} ${v.h}`} role="img" aria-label={label}
        onPointerMove={(e) => setOver(under(e)?.id)} onPointerLeave={() => setOver(undefined)}
        onClick={(e) => {
          const p = under(e);
          if (p && p.id !== paddock?.id) open(p.id);
        }}>
        {src && <image href={src} x={0} y={0} width={frame.width} height={frame.height} preserveAspectRatio="none" className={dots ? "dots" : undefined} />}
        {edge?.type === "Polygon" && <path className="ledge" d={path(frame, edge as Polygon)} />}
        {paddocks.map((p) => <path key={p.id} className="lpad" data-on={p.id === paddock?.id || p.id === over || undefined} d={path(frame, p.geometry)} />)}
      </svg>
      {paddocks.map((p) => {
        const [x, y] = pixel(frame, interiorPoint(p.geometry));
        const [l, t] = [((x - v.x) / v.w) * 100, ((y - v.y) / v.h) * 100];
        return l > 2 && l < 98 && t > 2 && t < 98 ? <span key={p.id} className="lname" style={{ left: `${l}%`, top: `${t}%` }}>{p.name}</span> : null;
      })}
    </div>
  );
}
