import { lazy, Suspense, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { SIMULATED } from "../../sim";
import { api, type Herd, type ParkReason } from "../../api";
import { kAnimals, type ImportPreview, type ImportResult, type Mapping, type RowError } from "../../api/k-animals";
import { guarded, herdBulk, herdColumns, type HerdBulk, type HerdRow } from "../../registry";
import { store, useStore } from "../../store";
import { useCan } from "../../store/me";
import { LOW_BATTERY } from "../../store/live";
import { herdFilter, kAnimalsSlice, keepBatch, type Pending } from "../../store/k-animals";
import { Button, Input, Menu, Segmented } from "../../ui";
import { FilePick } from "../../ui/FilePick";
import { MappingRow } from "../../ui/MappingRow";
import { Table, type Column } from "../../ui/Table";
import { age, useNow } from "../../util";
import { usePhone } from "../m/phone";
import { Edit } from "./Edit";
import { battery, by, cardsPossible, day, each, FIELDS, filled, herdOfMost, herdRows, keysCsv, mappedRows, pageHash, pageKeys, pickedFirst, pickRows, reasonWord, rowText, selectionOf, sexWord, standing, statusOrder, statusWord, type Shown } from "./herd";
import "./animal.css";

const AnimalPage = lazy(() => import("./AnimalPage").then((m) => ({ default: m.AnimalPage })));

// #/herd: the table. #/herd?select=<collar ids>: the table with those selected (the map's lasso).
// #/herd/<tag>: that animal's page.
export function HerdView({ rest }: { rest: string }) {
  if (rest && !rest.startsWith("?")) return <Suspense fallback={null}><AnimalPage rest={rest} /></Suspense>;
  return <HerdTable select={selectionOf(rest)} />;
}

const PARK: { value: ParkReason; label: string }[] = [{ value: "charging", label: "Charging" }, { value: "shelf", label: "Shelf" }, { value: "repair", label: "Repair" }];

type Flow = { k: "import"; file: File } | { k: "link"; file: File };

type Col = Column<HerdRow> & { order: number; has?: (rows: HerdRow[]) => boolean };

function HerdTable({ select }: { select: string[] }) {
  const state = useStore((s) => s.state)!;
  const herdId = useStore((s) => s.herdId);
  const animals = useStore((s) => s.animals);
  const collars = useStore((s) => s.collars);
  const now = useNow(5000);
  const bounded = useStore((s) => !!(herdId && s.boundary[herdId]?.active));
  const canEdit = useCan("manager");
  const canSelect = useCan("hand");
  const extra = herdColumns.use();
  const bulk = herdBulk.use();
  const pending = kAnimalsSlice.use((s) => s.pending);
  const [shown, setShown] = useState<Shown>("active");
  // The text is ours, shared as it is typed (the sidebar's list narrows with the table).
  const [q, setQText] = useState(herdFilter.get());
  const setQ = (t: string) => {
    setQText(t);
    herdFilter.set(t);
  };
  const phone = usePhone();
  const [every, setEvery] = useState(false);
  const [sel, setSel] = useState<Set<string>>(new Set());
  const [flow, setFlow] = useState<Flow>();
  const [msg, setMsg] = useState<string>();
  const [busy, setBusy] = useState(false);
  const herd = state.herds.find((h) => h.id === herdId);

  const rows = useMemo(() => herdRows(animals, collars, herdId, shown), [animals, collars, herdId, shown]);
  // A new herd or tab starts with nothing selected; rows that went away drop out.
  useEffect(() => setSel(new Set()), [herdId, shown]);
  useEffect(() => {
    const ids = new Set(rows.map((r) => r.id));
    setSel((s) => ([...s].every((id) => ids.has(id)) ? s : new Set([...s].filter((id) => ids.has(id)))));
  }, [rows]);
  useEffect(() => () => kAnimalsSlice.patch({ pending: undefined }), []);
  // A selection handed over: show the herd most of it is in, select those rows and list them
  // first (until a header sorts), then drop it from the address so a reload starts clean.
  const handoff = useRef(select.length ? select : undefined);
  const [first, setFirst] = useState<Set<string>>();
  useEffect(() => {
    const ids = handoff.current;
    if (!ids || !collars.length) return;
    const target = herdOfMost(collars, ids);
    if (target && target !== herdId) return void store.setHerd(target);
    handoff.current = undefined;
    const picked = pickRows(rows, ids);
    setSel(picked);
    setFirst(picked);
    setQ(""); // an old filter must not hide what was handed over
    history.replaceState(null, "", "#/herd");
  }, [rows, collars, herdId]);
  const listed = useMemo(() => (first?.size ? pickedFirst(rows, first) : rows), [rows, first]);

  useEffect(() => {
    if (herdId) extra.forEach((c) => c.load?.(herdId));
  }, [herdId, extra]);
  // A tag another herd (or a removed animal) shares links by the animal's id.
  const pageKey = useMemo(() => pageKeys(animals), [animals]);
  const edit = (r: HerdRow, field: Parameters<typeof Edit>[0]["field"], placeholder?: string) =>
    r.animal ? <Edit a={r.animal} field={field} can={canEdit} onError={setMsg} placeholder={placeholder} /> : null;
  // What the herd is doing first, then what is written down about each animal.
  const all = useMemo(() => {
    const written = (f: (r: HerdRow) => unknown) => (rs: HerdRow[]) => rs.some((r) => !!f(r));
    const core: Col[] = [
      { id: "tag", order: 10, label: "tag", width: phone ? 62 : 88, sort: by((r) => r.animal?.tag ?? ""), cell: (r) => (
        <a className="tagl" href={`#${pageHash(pageKey(r.animal, r.collar))}`}>{r.animal?.tag ?? <span className="dim">–</span>}</a>
      ) },
      { id: "name", order: phone ? 60 : 20, label: "name", width: 140, has: written((r) => r.animal?.name), sort: by((r) => r.animal?.name), cell: (r) => edit(r, "name") },
      { id: "eid", order: 110, label: "EID", width: 160, has: written((r) => r.animal?.eid), sort: by((r) => r.animal?.eid), cell: (r) => edit(r, "eid") },
      { id: "breed", order: 120, label: "breed", width: 140, has: written((r) => r.animal?.breed), sort: by((r) => r.animal?.breed), cell: (r) => edit(r, "breed") },
      { id: "sex", order: 130, label: "sex", width: 110, has: written((r) => r.animal?.sex), sort: by((r) => sexWord(r.animal?.sex)), cell: (r) => edit(r, "sex") },
      { id: "born", order: 140, label: "born", width: 130, has: written((r) => r.animal?.born), sort: by((r) => r.animal?.born), cell: (r) => edit(r, "born") },
    ];
    if (shown === "removed") {
      core.push({ id: "removed", order: 30, label: "removed", width: 200, sort: by((r) => r.animal?.removed_at), cell: (r) => `${reasonWord(r.animal?.removed_reason)}  ${day(r.animal?.removed_at)}` });
      return core.sort((a, b) => a.order - b.order);
    }
    core.push(
      { id: "status", order: 30, label: "status", width: phone ? 130 : 240, sort: by((r) => statusOrder(r.collar, now)), cell: (r) => {
        const { is, old } = standing(r.collar, now);
        return <span className="hstat" data-is={is} data-old={old || undefined}>{statusWord(r.collar, now, bounded)}{r.collar?.simulated && <i className="sim">{SIMULATED}</i>}</span>;
      } },
      { id: "seen", order: 40, label: "last heard", width: phone ? 92 : 100, sort: by((r) => (r.collar?.last_seen ? -Date.parse(r.collar.last_seen) : undefined)), cell: (r) => (r.collar?.last_seen ? `${age(r.collar.last_seen, now)} ago` : r.collar && <span className="dim">not yet</span>) },
      { id: "battery", order: 50, label: "battery", width: phone ? 66 : 80, sort: by((r) => r.collar?.battery), cell: (r) => (
        <span className={r.collar?.battery !== undefined && r.collar.battery < LOW_BATTERY ? "low" : undefined}>{battery(r.collar?.battery)}</span>
      ) },
      { id: "collar", order: 100, label: "collar", width: 130, has: (rs) => rs.some((r) => r.collar && r.collar.name !== r.animal?.tag), sort: by((r) => r.collar?.name), cell: (r) => r.collar?.name },
    );
    const added = extra.map((c): Col => ({ id: c.id, order: c.order, label: c.label, width: c.width, has: c.has, sort: c.sort, cell: (r: HerdRow) => guarded(c.id, <c.Cell row={r} />) }));
    return [...core, ...added].sort((a, b) => a.order - b.order);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown, extra, canEdit, now, pageKey, phone]);
  // A column with nothing in it stays out until asked for, to fill in here.
  const withData = all.filter((c) => filled(c, rows));
  const cols = every ? all : withData;
  const columns: Column<HerdRow>[] = cols.map((c, i) => (i === cols.length - 1 ? { ...c, width: undefined } : c));
  // The table keeps its columns' widths and scrolls sideways when the view is narrower.
  const tableWidth = cols.reduce((n, c) => n + (c.width ?? 0), canSelect && shown === "active" ? 40 : 0);

  const picked = rows.filter((r) => sel.has(r.id));
  const others = state.herds.filter((h) => h.id !== herdId);
  // Our own actions show only where they can do something.
  const fits = (b: HerdBulk) =>
    b.id === "move" ? others.length > 0 && shown === "active"
      : b.id === "park" ? picked.some((r) => r.collar && !r.collar.parked_at)
        : b.id === "unpark" ? picked.some((r) => r.collar?.parked_at)
          : true;

  const act = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setMsg(undefined);
    try {
      await f();
      setSel(new Set());
      kAnimalsSlice.patch({ pending: undefined });
      await store.refresh();
    } catch (e) {
      setMsg((e as Error).message);
      await store.refresh();
    } finally {
      setBusy(false);
    }
  };

  // A registered action runs on the selection; ours that need a choice (herd, reason) ask for it here first.
  const runBulk = async (b: HerdBulk) => {
    setBusy(true);
    setMsg(undefined);
    try {
      await b.run(picked);
      if (kAnimalsSlice.get().pending) return;
      setSel(new Set());
      await store.refresh();
    } catch (e) {
      setMsg((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const moveTo = (p: Pending, h: Herd) => act(() => each(p.rows, async (r) => {
    if (r.animal && r.animal.herd_id !== h.id) await api.updateAnimal(r.animal.id, { herd_id: h.id });
    if (r.collar && r.collar.herd_id !== h.id) await api.updateCollar(r.collar.id, { herd_id: h.id });
  }));
  const park = (p: Pending, reason: ParkReason) => act(() => each(p.rows.filter((r) => r.collar && !r.collar.parked_at), (r) => kAnimals.park(r.collar!.id, reason)));

  let right: ReactNode;
  if (pending?.kind === "move") {
    right = <>
      <span className="mono dim">Move {pending.rows.length} to</span>
      {others.map((h) => <Button key={h.id} small disabled={busy} onClick={() => moveTo(pending, h)}>{h.name}</Button>)}
      <Button small kind="plain" onClick={() => kAnimalsSlice.patch({ pending: undefined })}>Cancel</Button>
    </>;
  } else if (pending?.kind === "park") {
    right = <>
      <span className="mono dim">Park {pending.rows.filter((r) => r.collar && !r.collar.parked_at).length}</span>
      {PARK.map((p) => <Button key={p.value} small disabled={busy} onClick={() => park(pending, p.value)}>{p.label}</Button>)}
      <Button small kind="plain" onClick={() => kAnimalsSlice.patch({ pending: undefined })}>Cancel</Button>
    </>;
  } else if (picked.length) {
    right = <>
      <span className="mono dim">{picked.length} selected</span>
      {bulk.filter(fits).map((b) => <Button key={b.id} small disabled={busy} onClick={() => void runBulk(b)}>{b.label}</Button>)}
      <Button small kind="plain" onClick={() => setSel(new Set())}>Clear</Button>
    </>;
  } else if (canEdit && herd) {
    right = <>
      <FilePick accept=".csv,.txt,text/csv,text/plain" onPick={(file) => { setMsg(undefined); setFlow({ k: "import", file }); }}>Import CSV</FilePick>
      <FilePick accept=".csv,.txt,text/csv,text/plain" onPick={(file) => { setMsg(undefined); setFlow({ k: "link", file }); }}>Link collars</FilePick>
    </>;
  }

  if (!herd) return null;
  const count = rows.filter((r) => r.animal).length;
  return (
    <div className="herdv">
      <div className="hbar">
        {state.herds.length > 1 ? (
          <Menu trigger={<span className="hname">{herd.name}</span>}
            items={state.herds.map((h) => ({ label: h.name, current: h.id === herd.id, onSelect: () => store.setHerd(h.id) }))} />
        ) : <span className="hname">{herd.name}</span>}
        <Segmented label="Animals" value={shown} onChange={setShown} options={[{ value: "active", label: "Active" }, { value: "removed", label: "Removed" }]} />
        <Input className="sm hfilter" placeholder="Filter" aria-label="Filter" value={q} onChange={(e) => setQ(e.target.value)} />
        <span className="mono dim hcount">{count}</span>
        {canEdit && (every || withData.length < all.length) && rows.length > 0 && (
          <Button small kind="plain" aria-pressed={every} title={every ? undefined : "Also the columns with nothing in them yet, to fill in here"} onClick={() => setEvery(!every)}>{every ? "Hide empty columns" : "All columns"}</Button>
        )}
        <div className="hacts">{right}</div>
      </div>
      {flow?.k === "import" && <ImportFlow key={flow.file.name + flow.file.lastModified} file={flow.file} herd={herd} onDone={() => setFlow(undefined)} />}
      {flow?.k === "link" && <LinkFlow key={flow.file.name + flow.file.lastModified} file={flow.file} herd={herd} onDone={() => setFlow(undefined)} />}
      {msg && <p className="mono err hmsg">{msg}</p>}
      <div className="htable" style={{ "--tw": `${tableWidth}px` } as CSSProperties}>
        <Table rows={listed} columns={columns} rowKey={(r) => r.id} text={rowText} query={q}
          selected={canSelect && shown === "active" ? sel : undefined} onSelect={canSelect && shown === "active" ? setSel : undefined}
          initialSort={handoff.current ? undefined : { col: "tag", dir: "asc" }} height="100%" />
      </div>
    </div>
  );
}

function Errors({ errors }: { errors: RowError[] }) {
  if (!errors.length) return null;
  const shown = errors.slice(0, 6);
  return (
    <ul className="herrs mono">
      {shown.map((e) => <li key={e.row}><span className="dim">row {e.row}</span>{e.error}</li>)}
      {errors.length > shown.length && <li className="dim">{errors.length - shown.length} more</li>}
    </ul>
  );
}

// Pick a file, match its columns, import. The result says what changed and which rows didn't go in.
function ImportFlow({ file, herd, onDone }: { file: File; herd: Herd; onDone: () => void }) {
  const [p, setP] = useState<ImportPreview>();
  const [mapping, setMapping] = useState<Mapping>({});
  const [result, setResult] = useState<ImportResult>();
  const [err, setErr] = useState<string>();
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    kAnimals.preview(file, herd.id).then((x) => { setP(x); setMapping(x.mapping); }, (e) => setErr((e as Error).message));
  }, [file, herd.id]);
  const commit = async () => {
    if (!p) return;
    setBusy(true);
    setErr(undefined);
    try {
      setResult(await kAnimals.commit(p.import_id, mapping, herd.id));
      await store.refresh();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  if (result)
    return (
      <section className="hflow">
        <div className="hline">
          <span className="mono">{result.created} added  {result.updated} updated  {result.unchanged} unchanged</span>
          {result.errors.length > 0 && <span className="mono warn">{result.errors.length} skipped</span>}
          <span className="sp" />
          <Button small onClick={onDone}>Done</Button>
        </div>
        <Errors errors={result.errors} />
      </section>
    );
  // The preview's errors are for the guessed columns; a new choice shows its own after importing.
  const same = p && JSON.stringify(p.mapping) === JSON.stringify(mapping);
  const cols = FIELDS.filter((f) => mapping[f.key]);
  return (
    <section className="hflow">
      <div className="hline">
        <span className="mono">{file.name}</span>
        {p && <span className="mono dim">{p.total} rows</span>}
        {same && p.errors.length > 0 && <span className="mono warn">{p.errors.length} to fix</span>}
        <span className="sp" />
        <Button small kind="plain" onClick={onDone}>Cancel</Button>
        <Button small kind="primary" disabled={!p || !mapping.tag || busy} onClick={commit}>Import</Button>
      </div>
      {err && <p className="mono err">{err}</p>}
      {p && <>
        <MappingRow fields={FIELDS} columns={p.columns} value={mapping} onChange={(m) => setMapping(m as Mapping)} />
        {cols.length > 0 && (
          <table className="tbl hpeek">
            <thead><tr>{cols.map((f) => <th key={f.key}>{f.label}</th>)}</tr></thead>
            <tbody>{mappedRows(p, mapping).map((r, i) => <tr key={i}>{cols.map((f) => <td key={f.key}>{r[f.key]}</td>)}</tr>)}</tbody>
          </table>
        )}
        {same && <Errors errors={p.errors} />}
      </>}
    </section>
  );
}

// Rows "tag,collar name" make the collars and put each on its animal. The keys come back
// once: as a CSV, or as cards when the server has an https public URL.
function LinkFlow({ file, herd, onDone }: { file: File; herd: Herd; onDone: () => void }) {
  const collarUrl = useStore((s) => s.state?.settings.server.collar_url);
  const [batch, setBatch] = useState<{ id: string; n: number }>();
  const [err, setErr] = useState<string>();
  const [busy, setBusy] = useState(false);
  const link = async () => {
    setBusy(true);
    setErr(undefined);
    try {
      const b = await kAnimals.link(file, herd.id);
      keepBatch(b.batch_id, b.collars);
      setBatch({ id: b.batch_id, n: b.collars.length });
      await store.refresh();
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  const download = () => {
    const collars = kAnimalsSlice.get().batches[batch!.id] ?? [];
    const url = URL.createObjectURL(new Blob([keysCsv(collars)], { type: "text/csv" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = `collar-keys-${herd.name.toLowerCase().replace(/\W+/g, "-")}.csv`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  };
  if (batch)
    return (
      <section className="hflow">
        <div className="hline">
          <span className="mono">{batch.n} collars linked</span>
          <span className="sp" />
          <Button small onClick={download}>Keys CSV</Button>
          {cardsPossible(collarUrl) && <Button small kind="primary" onClick={() => (location.hash = `/print/cards/${batch.id}`)}>Print cards</Button>}
          <Button small kind="plain" onClick={onDone}>Done</Button>
        </div>
      </section>
    );
  return (
    <section className="hflow">
      <div className="hline">
        <span className="mono">{file.name}</span>
        <span className="mono dim">tag, collar name</span>
        <span className="sp" />
        <Button small kind="plain" onClick={onDone}>Cancel</Button>
        <Button small kind="primary" disabled={busy} onClick={link}>Link</Button>
      </div>
      {err && <p className="mono err">{err}</p>}
    </section>
  );
}
