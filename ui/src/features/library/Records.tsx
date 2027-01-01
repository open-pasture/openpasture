// The parcel's own records: who holds it on the county's books, its deeds, its zoning, and the old
// photos taken over it. A record says the dates it describes; one from another date is never passed
// off as the day's.

import type { LandRecord, Records } from "../../api/library";
import { Out, Prose } from "./Bits";
import { awayText, fields, nearestEnd, recordName, RECORDS, spanText, stateText } from "./words";

export function RecordList({ r, of, day }: { r: Records; of?: "farm"; day?: string }) {
  // Those with a name of their own first, in its order.
  const known = Object.keys(RECORDS);
  const at = (k: string) => (known.includes(k) ? known.indexOf(k) : known.length);
  const layers = Object.entries(r.layers).sort(([a], [b]) => at(a) - at(b));
  return (
    <div className="lrecords">
      <ul className="lplace">
        {of === "farm" && <li>For the farm's ground as a whole, not this paddock by itself.</li>}
        {r.location.parcel?.id && <li>Parcel {r.location.parcel.id}{r.location.matched && `, ${r.location.matched}`}</li>}
        {(r.location.warnings ?? []).map((w) => <li key={w}>{w}</li>)}
      </ul>
      {layers.map(([name, l]) => (
        <section key={name}>
          <h3>{recordName(name)}{spanText(l.known_dates) && <span>on record {spanText(l.known_dates)}</span>}</h3>
          {stateText(l) && <p className="lnone">{stateText(l)}</p>}
          <ul>{l.records.map((x, i) => <One key={i} r={x} />)}</ul>
          {l.nearby.length > 0 && <ul className="lnear" aria-label="Nearest on record">{l.nearby.map((x, i) => <One key={i} r={x} day={day} />)}</ul>}
        </section>
      ))}
    </div>
  );
}

function One({ r, day }: { r: LandRecord; day?: string }) {
  const rows = fields(r.data);
  const span = spanText(r.describes);
  const at = day && nearestEnd(r.describes, day);
  const head = (
    <>
      <b>{r.summary ?? "A record"}</b>
      <span>{[span, day && at && awayText(at, day), r.match === "bracketed" && "worked out from the copies either side"].filter(Boolean).join(", ")}</span>
    </>
  );
  const from = r.source && <p className="lfrom"><Out url={r.source.url}>{r.source.publisher ?? r.source.name ?? "The source"}</Out></p>;
  if (!rows.length) return <li className="lrec">{head}{from}</li>;
  return (
    <li className="lrec">
      <details>
        <summary>{head}</summary>
        <ul className="kv">{rows.map(([k, v], i) => <li key={i}><span>{k}</span><b><Prose text={v} /></b></li>)}</ul>
        {from}
      </details>
    </li>
  );
}
