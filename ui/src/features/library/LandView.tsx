// #/land/<farm or a paddock>/<day>: everything on record about the farm's ground or one paddock's,
// now or on any day back to 1895. What matters to a farmer comes first; each part opens onto what is
// behind it: a paddock on the picture, a week of drought, a year of rain, a record.

import { useState, type ReactNode } from "react";
import { b, type Weather } from "../../api/b";
import { library, type Climate, type Drought, type Layer, type LayerName, type Look, type Place, type WeatherAlert } from "../../api/library";
import { ActionError } from "../../shell/ActionError";
import { useStore } from "../../store";
import { useAction } from "../../store/action";
import { useCan } from "../../store/me";
import { useRead } from "../../store/reads";
import { Button, Input, Menu } from "../../ui";
import { num, useUnits } from "../../units";
import { rain, temp, todayIn } from "../b/weather";
import { perArea } from "../land/cells";
import { landLines } from "../land/words";
import { AskBox } from "./Ask";
import { From, Prose, Standing, Stat } from "./Bits";
import { useLook } from "./look";
import { Picture } from "./Picture";
import { RainMonths, RainYears } from "./Rain";
import { RecordList } from "./Records";
import { DroughtWeeks } from "./Weeks";
import { awayText, costText, dayText, DROUGHT, droughtClass, droughtWord, hashAt, missingText, monthName, normalText, parseAt, plural, rainText, rankText, safeUrl, yearsOn } from "./words";
import "../../views/data.css";

const FIRST = "1895-01-01";
const DROUGHT_FROM = 2000;

export function LandView({ rest }: { rest: string }) {
  const at = parseAt(rest);
  const u = useUnits();
  const ready = useStore((s) => s.ready);
  const farm = useStore((s) => s.state?.farm);
  const paddocks = useStore((s) => s.state?.paddocks) ?? [];
  const paddock = paddocks.find((p) => p.id === at.paddock);
  const today = todayIn(farm?.timezone);
  const date = at.date && at.date < today ? at.date : undefined;
  const mayAsk = useCan("manager");

  const now = useLook(ready ? { paddock_id: paddock?.id } : null);
  const then = useLook(ready && date ? { paddock_id: paddock?.id, date } : null);
  const it = date ? then : now;
  const look = it.look;
  const go = (to: { paddock?: string; date?: string }) => (location.hash = hashAt(to).slice(1));
  const toDay = (d: string) => go({ paddock: paddock?.id, date: d });

  // Spends, so only a press does it. What the page shows of now learns from a past day too.
  const lookUp = useAction((layers: LayerName[], kinds?: string[]) => it.ask(layers, kinds), { after: () => date && now.again() });
  const refused = look?.refused;
  const ask = mayAsk && look?.needs === undefined ? (l: LayerName[]) => void lookUp.run(l) : undefined;
  const addYear = useAction((year: number) => library.fetch({ paddock_id: paddock?.id, date: `${year}-07-01`, layers: ["drought"] }), { after: now.again });

  if (!ready) return <div className="data" />;
  const name = paddock?.name ?? farm?.name ?? "The farm";
  const layers = look?.layers;
  // Rain, drought and place are the farm's whole record: a past day only marks its spot on them.
  const long = now.look?.layers;
  const climate = long?.climate?.data;
  const months = (date ? layers?.climate?.data?.year : climate?.year) ?? [];
  const shownYear = months[0]?.month.slice(0, 4);
  const droughtYears = long?.drought?.data?.history?.years.map((y) => Number(y.year)) ?? [];
  const otherYears = Array.from({ length: Number(today.slice(0, 4)) - DROUGHT_FROM + 1 }, (_, i) => Number(today.slice(0, 4)) - i).filter((y) => !droughtYears.includes(y));

  return (
    <div className="data landv">
      <div className="dbar lbar">
        <select className="input sm" aria-label="Which ground" value={paddock?.id ?? "farm"} onChange={(e) => go({ paddock: e.target.value === "farm" ? undefined : e.target.value, date })}>
          <option value="farm">Whole farm</option>
          {paddocks.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <div className="lwhen">
          <DayInput key={date ?? "now"} date={date} today={today} pick={(d) => (d ? toDay(d) : go({ paddock: paddock?.id }))} />
          <Button small title="The same day a year earlier" onClick={() => toDay(yearsOn(date ?? today, -1, today))}>Year back</Button>
          {date && <Button small onClick={() => go({ paddock: paddock?.id })}>Now</Button>}
        </div>
      </div>

      <header className="lhead">
        <h1>{name}{date && <span>on {dayText(date)}</span>}</h1>
        <p>{[look && u.area(look.scope.area_ha), placeText((layers?.place ?? long?.place)?.data)].filter(Boolean).join(". ")}</p>
      </header>

      {look?.needs === "boundary" && <Banner>Draw the farm boundary on the map, and everything on record about this ground comes here by itself. <a className="btn quiet sm" href="#/map">Open the map</a></Banner>}
      {look?.needs === "key" && (
        <Banner>
          A Firecrawl key adds weather alerts, drought, rain since 1895, satellite photos and more to what is here.
          {mayAsk && <a className="btn quiet sm" href="#/settings/land-data">Add a key</a>}
        </Banner>
      )}
      {refused && <Banner>{refused.message}{safeUrl(refused.url) && <a className="btn quiet sm" href={safeUrl(refused.url)} target="_blank" rel="noreferrer">Open Firecrawl</a>}</Banner>}
      {look?.asking && <Banner quiet>Asking for more. It shows here as it comes.</Banner>}
      {look?.missing && !look.asking && !refused && look.needs === undefined && (
        <Banner quiet>
          Not looked up for {date ? "this day" : "this ground"} yet: {missingText(look.missing.layers)}.
          {ask && <Button small disabled={lookUp.busy} onClick={() => ask(look.missing!.layers)}>Look it up, {costText(look.missing.credits)}</Button>}
        </Banner>
      )}
      <ActionError action={lookUp} className="lerr" />
      {it.error && !look && <Banner>{it.error}</Banner>}

      {mayAsk && look?.needs !== "boundary" && (
        <Block label="Ask">
          <AskBox where={{ paddock_id: paddock?.id, date }} about={`${name}${date ? `, ${dayText(date)}` : ""}`} spent={() => void it.again()} />
        </Block>
      )}

      {look && (
        <Block label={date ? "That day" : "Now"}>
          {!date && layers?.alerts && look.needs !== "key" && <Alerts layer={layers.alerts} ask={ask} />}
          {date ? <OnDay look={look} date={date} /> : <Today look={look} paddockId={paddock?.id ?? paddocks[0]?.id} today={today} />}
        </Block>
      )}

      <Block label="From above" about={paddocks.length > 1 ? "Press a paddock to read about it." : undefined}>
        <Picture photos={(layers?.photos ?? long?.photos)?.data?.photos ?? []} day={date} paddocks={paddocks} paddock={paddock} open={(id) => go({ paddock: id, date })} />
      </Block>

      {long?.drought && has(long.drought, now.look) && (
        <Block label="Drought" about={long.drought.data?.history ? `Each square is a week in ${long.drought.data.county ?? "this county"}, by the worst class at least half of it was in. Press one to go to that week.` : undefined}>
          {long.drought.data?.history?.weeks
            ? <>
                <DroughtWeeks weeks={long.drought.data.history.weeks} day={date} pick={toDay} />
                <div className="lunder">
                  <AsTable head={["Year", "Weeks in drought", "Severe or worse", "Worst"]} rows={[...long.drought.data.history.years].reverse().map((y) => [y.year, `${y.weeks_in_drought} of ${y.weeks}`, String(y.weeks_severe), droughtWord(droughtClass(y.worst))])} />
                  {ask && otherYears.length > 0 && (
                    <Menu trigger={<span className="btn quiet sm">{addYear.busy ? "Asking" : "Add a year"}</span>} align="right"
                      items={otherYears.map((y) => ({ label: String(y), onSelect: () => void addYear.run(y) }))} />
                  )}
                </div>
                <ActionError action={addYear} />
                <From sources={long.drought.sources} at={long.drought.asked_at} />
              </>
            : <Standing layer={long.drought} name="drought" ask={date ? undefined : ask} />}
        </Block>
      )}

      {long?.climate && has(long.climate, now.look) && (
        <Block label="Rain" about={climate?.years ? `Each year since ${climate.from.slice(0, 4)}. The line is a normal year, ${climate.normal_years}. Press a year to go to it.` : undefined}>
          {climate?.years
            ? <>
                {climate.normal_year_rain_mm !== null && <p className="lkey"><i />A normal year, {rainText(climate.normal_year_rain_mm, u.units)}</p>}
                <RainYears years={climate.years} normal={climate.normal_year_rain_mm} chosen={date ? Number(date.slice(0, 4)) : undefined} pick={(y) => toDay(yearsOn(`${y}-07-01`, 0, today))} />
                <Extremes c={climate} pick={(y) => toDay(`${y}-07-01`)} />
                {months.length > 0 && (
                  <>
                    <h3 className="lsub">{shownYear}, month by month</h3>
                    <p className="lkey"><i className="solid" />A normal month</p>
                    <RainMonths months={months} chosen={date?.slice(0, 7)} />
                  </>
                )}
                <div className="lunder"><AsTable head={["Year", "Rain", "Average temperature"]} rows={[...climate.years].reverse().map(([y, r, t]) => [String(y), rainText(r, u.units), t === null ? "" : temp(t, u.units)])} /></div>
                <From sources={long.climate.sources} at={long.climate.asked_at} />
              </>
            : <Standing layer={long.climate} name="climate" ask={date ? undefined : ask} />}
        </Block>
      )}

      {layers?.records && has(layers.records, look) && (
        <Block label="Records" about={layers.records.data && "What others have on record of this ground. Each record says the dates it is about and who keeps it."}>
          {layers.records.data ? <>
            {layers.records.of === "farm" && ask && <p className="lnone">For the farm as a whole, not this paddock. <Button small disabled={lookUp.busy} onClick={() => ask(["records"])}>Look up {name} by itself</Button></p>}
            <RecordList r={layers.records.data} day={date} ask={ask && ((kind) => void lookUp.run(["records"], [kind]))} busy={lookUp.busy} />
          </> : <Standing layer={layers.records} name="records" ask={ask} />}
        </Block>
      )}

      {look?.land && (
        <Block label="The ground">
          <Ground look={look} />
        </Block>
      )}
    </div>
  );
}

// Without a key, a layer that needs one says nothing: the banner said it once.
const has = (l: Layer<unknown>, look?: Look) => !!l.data || look?.needs === undefined;

function Block({ label, about, children }: { label: string; about?: string; children: ReactNode }) {
  return (
    <section className="dsec" aria-label={label} data-outline={label}>
      <h2>{label}</h2>
      {about && <p className="dabout">{about}</p>}
      <div className="dsec-body lbody">{children}</div>
    </section>
  );
}

const Banner = ({ quiet, children }: { quiet?: boolean; children: ReactNode }) => <div className="lbanner" data-quiet={quiet || undefined} role="status">{children}</div>;

// Typing a year digit by digit makes days of the year 2, 20 and 202: it goes when it is done.
function DayInput({ date, today, pick }: { date?: string; today: string; pick(d: string | undefined): void }) {
  const [v, setV] = useState(date ?? today);
  const [typed, setTyped] = useState(false);
  const done = (d: string) => {
    if (!d) return pick(undefined);
    if (d >= FIRST && d !== (date ?? today)) pick(d >= today ? undefined : d);
  };
  return (
    <Input type="date" className="sm" aria-label="Day" value={v} min={FIRST} max={today}
      onKeyDown={(e) => {
        setTyped(true);
        if (e.key === "Enter") done(v);
      }}
      onPointerDown={() => setTyped(false)}
      onChange={(e) => {
        setV(e.target.value);
        if (!typed) done(e.target.value);
      }}
      onBlur={() => typed && done(v)} />
  );
}

function placeText(p?: Place): string | undefined {
  if (!p?.county) return undefined;
  return [`${p.county}${p.state ? `, ${p.state}` : ""}`, p.watershed && `${p.watershed} watershed`].filter(Boolean).join(". ");
}

// ---- now ----------------------------------------------------------------------------------------

const upto = (iso: string | undefined) => (iso ? new Date(iso).toLocaleString("en-US", { weekday: "short", hour: "numeric", minute: "2-digit" }) : undefined);

function Alerts({ layer, ask }: { layer: Layer<{ alerts: WeatherAlert[] }>; ask?: (l: LayerName[]) => void }) {
  if (!layer.data) return <Standing layer={layer} name="alerts" ask={ask} />;
  const { alerts } = layer.data;
  return (
    <div className="lalerts">
      {alerts.map((a, i) => (
        <details key={i} data-sev={a.severity} open={a.severity === "Extreme" || a.severity === "Severe" || undefined}>
          <summary><b>{a.event}</b><span>{upto(a.ends ?? a.expires) ? `until ${upto(a.ends ?? a.expires)}` : ""}</span></summary>
          {a.description && <p className="lprose"><Prose text={a.description} /></p>}
          {a.instruction && <p className="lprose"><b><Prose text={a.instruction} /></b></p>}
          {a.sender_name && <p className="lfrom">{a.sender_name}</p>}
        </details>
      ))}
      <From sources={layer.sources} at={layer.asked_at}>{alerts.length ? "" : "No weather alerts here now. "}</From>
    </div>
  );
}

function rainStats(c: Climate | undefined, units: Parameters<typeof rainText>[1]): ReactNode {
  const m = c?.month, t = c?.twelve_months;
  return (
    <>
      {t && <Stat label={`Rain, 12 months to ${monthName(t.to)} ${t.to.slice(0, 4)}`} value={rainText(t.rain_mm, units)} sub={rankText(t)} />}
      {m && m.rain_mm !== null && <Stat label={`Rain in ${monthName(m.month)} ${m.month.slice(0, 4)}`} value={rainText(m.rain_mm, units)} sub={normalText(m, units)} />}
    </>
  );
}

const HELD = { cold: "too cold to grow", heat: "too hot to grow", "dry soil": "too dry to grow" };

function Today({ look, paddockId, today }: { look: Look; paddockId?: string; today: string }) {
  const u = useUnits();
  const land = useRead(paddockId ? () => b.land(paddockId) : null, [paddockId]);
  const w = land.data?.sections.weather?.status === "ok" ? (land.data.sections.weather as Weather) : undefined;
  const d: Drought | undefined = look.layers?.drought?.data;
  const g = look.land?.grass, seen = look.land?.greenness;
  const c = d?.now ? droughtClass(d.now.code) : undefined;
  const wet = w?.current?.precip_mm_24h;
  const ahead = (w?.forecast ?? []).filter((x) => x.date >= today && typeof x.temp_max_c === "number" && typeof x.temp_min_c === "number").slice(0, 7);
  const most = Math.max(5, ...ahead.map((x) => x.precip_mm ?? 0));
  return (
    <>
      <ul className="lstats">
        {typeof w?.current?.air_temp_c === "number" && <Stat label="Weather" value={temp(w.current.air_temp_c, u.units)} sub={typeof wet === "number" ? `${wet >= 0.25 ? rain(wet, u.units) : "no rain"} in the last 24 hours` : undefined} />}
        {d?.now && c !== undefined && <Stat label="Drought" value={droughtWord(c)} warn={c >= 1} sub={droughtShare(d)} />}
        {rainStats(look.layers?.climate?.data, u.units)}
        {g && <Stat label="Standing grass" value={perArea(g.standing_kg_ha, u.units)} sub={g.growth_kg_ha_day >= 2 ? `growing ${perArea(g.growth_kg_ha_day, u.units)} a day` : g.held_by ? HELD[g.held_by] : "not growing"} />}
        {seen?.latest && <Stat label="Greenness" value={seen.latest.ndvi.toFixed(2)} sub={seen.usual_ndvi !== undefined ? `usually ${seen.usual_ndvi.toFixed(2)} at this time of year` : dayText(seen.latest.date)} />}
      </ul>
      {ahead.length > 0 && (
        <ol className="lahead" aria-label="The days ahead">
          {ahead.map((x) => (
            <li key={x.date}>
              <span>{x.date === today ? "Today" : new Date(`${x.date}T12:00:00Z`).toLocaleDateString("en-US", { weekday: "short", timeZone: "UTC" })}</span>
              <b><span>{temp(x.temp_max_c!, u.units, true)}</span> <i>{temp(x.temp_min_c!, u.units, true)}</i></b>
              <span className="lrain"><i style={{ height: `${((x.precip_mm ?? 0) / most) * 100}%` }} /></span>
              <small>{(x.precip_mm ?? 0) >= 1 ? rain(x.precip_mm!, u.units) : "dry"}</small>
            </li>
          ))}
        </ol>
      )}
    </>
  );
}

// "on 80% of the farm, worst Extreme drought" by the Monitor's map now.
function droughtShare(d: Drought): string {
  const now = d.now!;
  const c = droughtClass(now.code), worst = droughtClass(now.worst);
  const share = now.classes.find((x) => x.code === now.code)?.percent;
  const map = `map of ${dayText(now.map_date)}`;
  if (c < 0) return worst >= 0 ? `${DROUGHT[worst].toLowerCase()} on part of it, ${map}` : map;
  return [share !== undefined && share < 99.5 && `on ${num(share)}% of the farm`, worst > c && `${DROUGHT[worst].toLowerCase()} on part of it`, map].filter(Boolean).join(", ");
}

// ---- a past day ---------------------------------------------------------------------------------

function OnDay({ look, date }: { look: Look; date: string }) {
  const u = useUnits();
  const on = look.land_on_day, lw = look.layers?.weather;
  const w = on?.weather ?? lw?.data;
  const dr = look.layers?.drought, week = dr?.data?.history?.week;
  const some = w || week || look.layers?.climate?.data?.month || on?.seen || on?.standing_kg_ha !== undefined;
  if (!some) return <p className="lnone">Nothing about this day is on record yet.</p>;
  return (
    <>
    <ul className="lstats">
      {w && <Stat label="Weather" value={`${temp(w.temp_max_c, u.units, true)} / ${temp(w.temp_min_c, u.units)}`} sub={`${w.rain_mm >= 0.25 ? `${rain(w.rain_mm, u.units)} of rain` : "no rain"}, ${rain(w.rain_30_days_mm, u.units)} in the 30 days up to it`} />}
      {week && <Stat label="Drought that week" value={droughtWord(droughtClass(week.class))} warn={droughtClass(week.class) >= 1} sub={`${dr?.data?.county ?? "the county"}, most of it`} />}
      {!week && dr?.status === "no_coverage" && <Stat label="Drought that week" value="Not known" sub={dr.reason} />}
      {rainStats(look.layers?.climate?.data, u.units)}
      {on?.standing_kg_ha !== undefined && <Stat label="Standing grass" value={perArea(on.standing_kg_ha, u.units)} sub="by the farm's own estimate" />}
      {on?.seen && <Stat label="Greenness" value={on.seen.ndvi.toFixed(2)} sub={on.seen.date === date ? "seen that day" : `seen ${awayText(on.seen.date, date)}`} />}
    </ul>
    <From sources={[...(lw?.data ? lw.sources ?? [] : []), ...(week ? dr?.sources ?? [] : []), ...(look.layers?.climate?.data?.month ? look.layers.climate.sources ?? [] : [])]} />
    </>
  );
}

// ---- the long record -----------------------------------------------------------------------------

function Extremes({ c, pick }: { c: Climate; pick(year: number): void }) {
  const u = useUnits();
  const row = (label: string, of: Climate["driest"]) => (
    <p>{label} {of.map((y, i) => <span key={y.year}>{i > 0 && ", "}<button type="button" className="llink" onClick={() => pick(y.year)}>{y.year}</button> ({rainText(y.rain_mm, u.units)})</span>)}</p>
  );
  return <div className="lextremes">{row("Driest:", c.driest)}{row("Wettest:", c.wettest)}</div>;
}

// The numbers behind a chart, for whoever would sooner read them.
function AsTable({ head, rows }: { head: string[]; rows: string[][] }) {
  const [open, setOpen] = useState(false);
  return (
    <details className="lmore" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>As a table</summary>
      {open && (
        <div className="ltable">
          <table className="tbl">
            <thead><tr>{head.map((h) => <th key={h}>{h}</th>)}</tr></thead>
            <tbody>{rows.map((r) => <tr key={r[0]}>{r.map((v, i) => <td key={i}>{v}</td>)}</tr>)}</tbody>
          </table>
        </div>
      )}
    </details>
  );
}

// ---- the ground itself ---------------------------------------------------------------------------

function Ground({ look }: { look: Look }) {
  const u = useUnits();
  const a = look.land!;
  const soils = a.soils ?? [];
  const p = look.layers?.place?.data;
  // What the forms ask for.
  const place = ([["county", p?.county && `${p.county}, ${p.state ?? ""}`], ["county FIPS", p?.fips], ["watershed", p?.watershed], ["watershed code", p?.huc8], ["climate division", p?.climate_division], ["forecast office", p?.forecast_office]] as const)
    .flatMap(([k, v]): [string, string][] => (v ? [[k, v]] : []));
  return (
    <div className="lground">
      <ul className="kv">
        {[...landLines(a, u, look.scope.area_ha), ...place].map(([k, v]) => <li key={k}><span>{k}</span><b>{v}</b></li>)}
      </ul>
      {soils.length > 1 && (
        <div>
          <h3 className="lsub">{plural(soils.length, "soil")}</h3>
          <ul className="lsoils">
            {soils.map((s) => (
              <li key={s.key}>
                <span className="lshare" aria-hidden="true"><i style={{ width: `${s.share * 100}%` }} /></span>
                <b>{s.name}</b>
                <small>{[`${num(s.share * 100)}%`, s.drainage?.toLowerCase(), s.production_kg_ha_yr !== undefined ? `${perArea(s.production_kg_ha_yr, u.units)} in a normal year` : s.pasture_kg_ha_yr !== undefined && `yields ${perArea(s.pasture_kg_ha_yr, u.units)} in a normal year`, s.ecological_site].filter(Boolean).join(", ")}</small>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
