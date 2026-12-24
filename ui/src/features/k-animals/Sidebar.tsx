// The Herd view's desktop sidebar: the herd's animals (and collars no animal wears), each with its
// collar's state and battery, to step between animal pages. Filters for the ones that need a look:
// out of the boundary, in the warning band, battery low.

import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Collar } from "../../api";
import type { HerdRow } from "../../registry";
import { useStore } from "../../store";
import { herdFilter } from "../../store/k-animals";
import { LOW_BATTERY } from "../../store/live";
import { SIMULATED } from "../../sim";
import { Input } from "../../ui";
import { filterRows } from "../../ui/rows";
import { battery, herdRows, pageHash, pageKeys, rowLabel, rowText } from "./herd";

type Filter = "all" | "out" | "near" | "low";
const FILTERS: { id: Filter; label: string; test: (c?: Collar) => boolean }[] = [
  { id: "all", label: "All", test: () => true },
  { id: "out", label: "Out", test: (c) => c?.state === "outside" },
  { id: "near", label: "Near", test: (c) => c?.state === "warning" },
  { id: "low", label: "Low", test: (c) => c?.battery !== undefined && c.battery < LOW_BATTERY },
];

export function AnimalsSidebar({ rest }: { rest: string }) {
  const animals = useStore((s) => s.animals);
  const collars = useStore((s) => s.collars);
  const herdId = useStore((s) => s.herdId);
  const [filter, setFilter] = useState<Filter>("all");
  // On the table the page's own filter narrows both; on an animal's page it is here.
  const q = herdFilter.use((v) => v);
  const rows = useMemo(
    () => herdRows(animals, collars, herdId, "active").sort((a, b) => rowLabel(a).localeCompare(rowLabel(b), undefined, { numeric: true })),
    [animals, collars, herdId],
  );
  const keyOf = useMemo(() => pageKeys(animals), [animals]);
  // The animal page showing, by the key in its hash.
  const open = rest && !rest.startsWith("?") ? decodeURIComponent(rest.split("/")[0]) : undefined;
  const counts = Object.fromEntries(FILTERS.map((f) => [f.id, rows.filter((r) => f.test(r.collar)).length])) as Record<Filter, number>;
  const test = FILTERS.find((f) => f.id === filter)!.test;
  const shown = filterRows(rows.filter((r) => test(r.collar)), q, rowText);

  // The open animal stays in sight as pages change.
  const list = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    list.current?.querySelector<HTMLElement>("[aria-current]")?.scrollIntoView({ block: "nearest" });
  }, [open]);

  return (
    <div className="alistside">
      <div className="afilter">
        {open !== undefined && <FilterInput />}
        <div className="achips" role="tablist" aria-label="Show">
          {FILTERS.filter((f) => f.id === "all" || counts[f.id] > 0 || filter === f.id).map((f) => (
            <button key={f.id} type="button" role="tab" aria-selected={filter === f.id} data-f={f.id} onClick={() => setFilter(f.id)}>
              {f.label}<span className="mono">{counts[f.id]}</span>
            </button>
          ))}
        </div>
      </div>
      <ul className="arows" ref={list} aria-label="Animals">
        {shown.map((r) => <Row key={r.id} row={r} href={`#${pageHash(keyOf(r.animal, r.collar))}`} on={open !== undefined && (open === r.animal?.tag || open === r.animal?.id || open === r.collar?.id)} />)}
        {shown.length === 0 && <li className="anone mono">{q.trim() ? "No match" : "None"}</li>}
      </ul>
    </div>
  );
}

// The box keeps its own text: the shared filter tells its readers a frame later, which would lose
// the caret.
function FilterInput() {
  const [v, setV] = useState(herdFilter.get());
  const set = (t: string) => {
    setV(t);
    herdFilter.set(t);
  };
  return (
    <Input className="sm" placeholder="Filter" aria-label="Filter animals" value={v} onChange={(e) => set(e.target.value)}
      onKeyDown={(e) => e.key === "Escape" && (set(""), (e.target as HTMLInputElement).blur())} />
  );
}

function Row({ row, href, on }: { row: HerdRow; href: string; on: boolean }) {
  const c = row.collar;
  const low = c?.battery !== undefined && c.battery < LOW_BATTERY;
  return (
    <li>
      <a href={href} aria-current={on ? "true" : undefined} data-state={c?.state ?? "none"}>
        <i className="ast" aria-hidden="true" />
        <span className="atag mono">{row.animal?.tag ?? c?.name}</span>
        <span className="aname">{row.animal?.name ?? (row.animal ? "" : "no animal")}{c?.simulated && <i className="sim">{SIMULATED}</i>}</span>
        <span className={"abat mono" + (low ? " low" : "")}>{battery(c?.battery)}</span>
      </a>
    </li>
  );
}
