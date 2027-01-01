// What others have on record of the ground: grass and crops by year, deeds, fires, old maps and more.
// A record says the dates it is about and who keeps it; one from another date is never passed off
// as the day's. Kinds nobody looked up are listed with their price.

import { useState } from "react";
import type { LandRecord, RecordKind, RecordLayer, Records } from "../../api/library";
import { Button } from "../../ui";
import { Out, Prose } from "./Bits";
import { awayText, costText, fields, matchText, nearestEnd, recordName, RECORDS, spanText, stateText } from "./words";

// Those with words of their own first, in their order.
const known = Object.keys(RECORDS);
const place = (k: string) => (known.includes(k) ? known.indexOf(k) : known.length);
// As many as a glance takes in.
const FIRST = 4;

export function RecordList({ r, day, ask, busy }: { r: Records; day?: string; ask?: (kind: string) => void; busy?: boolean }) {
  const layers = Object.entries(r.layers).sort(([a], [b]) => place(a) - place(b));
  const more = [...r.more].sort((a, b) => Number(!!b.new_since) - Number(!!a.new_since) || place(a.name) - place(b.name));
  const fresh = more.filter((k) => k.new_since).length;
  const lot = r.location.parcel;
  return (
    <div className="lrecords">
      {lot?.id && <p className="lplace">Lot {lot.id}{lot.assessor_address && `, ${lot.assessor_address}`}</p>}
      {layers.map(([name, l]) => <Kind key={name} name={name} l={l} day={day} again={ask && !busy && l.status === "error" ? () => ask(name) : undefined} />)}
      {more.length > 0 && (
        <details className="lmore">
          <summary>{more.length} more kinds of record, not looked up{day ? " for this day" : ""}{fresh > 0 && `, ${fresh} new`}</summary>
          <ul className="lkinds">{more.map((k) => <More key={k.name} k={k} ask={ask} busy={busy} />)}</ul>
        </details>
      )}
      {r.elsewhere.length > 0 && <p className="lfrom">No source here yet: {r.elsewhere.map((k) => recordName(k.name).toLowerCase()).join(", ")}.</p>}
    </div>
  );
}

// Alexandria added it, or a source to it, lately.
const New = () => <em className="lnew">New</em>;

function More({ k, ask, busy }: { k: RecordKind; ask?: (kind: string) => void; busy?: boolean }) {
  return (
    <li>
      <div><b>{recordName(k.name)}{k.new_since && <New />}</b>{k.about && <span>{k.about}</span>}</div>
      {ask && <Button small disabled={busy} onClick={() => ask(k.name)}>Look it up, {costText(k.credits ?? 0)}</Button>}
    </li>
  );
}

function Kind({ name, l, day, again }: { name: string; l: RecordLayer; day?: string; again?: () => void }) {
  const state = stateText(l);
  return (
    <section>
      <h3>{recordName(name)}{l.new_since && <New />}{spanText(l.known_dates) && <span>on record {spanText(l.known_dates)}</span>}</h3>
      {state && <p className="lnone">{state}{again && <Button small onClick={again}>Try again</Button>}</p>}
      <List of={l.records} />
      {l.total > l.records.length && l.records.length > 0 && <p className="lfrom">{l.records.length} of {l.total} on record.</p>}
      {l.nearby.length > 0 && <List of={l.nearby} day={day} near />}
      {(l.missing_years?.length ?? 0) > 0 && <p className="lfrom">Missing: {l.missing_years!.join(", ")}.</p>}
      {l.note && <p className="lfrom"><Prose text={l.note} /></p>}
    </section>
  );
}

// The first few, and the rest when asked.
function List({ of, day, near }: { of: LandRecord[]; day?: string; near?: boolean }) {
  const [all, setAll] = useState(false);
  if (!of.length) return null;
  const shown = all ? of : of.slice(0, FIRST);
  // A source they all share is said once.
  const same = of.length > 1 && of.every((x) => x.source?.name === of[0].source?.name && x.source?.license === of[0].source?.license);
  return (
    <>
      <ul className={near ? "lnear" : undefined} aria-label={near ? "Nearest on record" : undefined}>{shown.map((x, i) => <One key={i} r={x} day={day} from={!same} />)}</ul>
      {shown.length < of.length && <Button small onClick={() => setAll(true)}>Show {of.length - shown.length} more</Button>}
      {same && <Keeper r={of[0]} />}
    </>
  );
}

// Who keeps a record, and on what terms.
function Keeper({ r }: { r: LandRecord }) {
  return r.source ? <p className="lfrom"><Out url={r.source.url}>{r.source.name ?? "The source"}</Out>{r.source.license && <>. <Prose text={r.source.license} /></>}</p> : null;
}

function One({ r, day, from }: { r: LandRecord; day?: string; from: boolean }) {
  const rows = fields(r.data);
  const at = day && nearestEnd(r.describes, day);
  const head = (
    <>
      <b>{r.summary ?? "A record"}</b>
      <span>{[spanText(r.describes), day && at && awayText(at, day), matchText(r.match)].filter(Boolean).join(", ")}</span>
    </>
  );
  const keeper = from && <Keeper r={r} />;
  if (!rows.length) return <li className="lrec">{head}{keeper}</li>;
  return (
    <li className="lrec">
      <details>
        <summary>{head}</summary>
        <ul className="kv">{rows.map(([k, v], i) => <li key={i}><span>{k}</span><b><Prose text={v} /></b></li>)}</ul>
      </details>
      {keeper}
    </li>
  );
}
