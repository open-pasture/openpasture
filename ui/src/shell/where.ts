// Which paddock each herd is in, as far as the farm knows. The herd's own record names the
// paddock it was sent to from the moment a move is sent, long before the animals get there, so
// while a move runs (or was stopped half way) the collars' fixes say where the herd is. Pure: no
// React, no store.

import { inside, interiorPoint } from "../geo";
import type { BoundaryStatus, Collar, Decision, Herd, LonLat, Paddock, Polygon } from "../api";

// A paddock counts as part of a boundary that has at least this share of its ground in it, so a
// line drawn a little over the fence doesn't make two paddocks of one.
const SPAN = 0.1;
// A paddock counts as holding the herd with at least this share of its collars: one animal over
// the line doesn't move the herd.
const HERD = 0.2;
// The server marks the paddock a herd was sent from as grazed until the send, moments after the
// move's own start.
const SENT_BEFORE_MS = 5_000;
const SENT_AFTER_MS = 2 * 60_000;
// Points across a shape, each way, to see how its ground is shared out.
const GRID = 18;

const memo = new WeakMap<Polygon, { paddocks: readonly Paddock[]; ids: string[] }>();

// The paddocks a boundary covers, the one with most of its ground first.
export function spans(shape: Polygon, paddocks: readonly Paddock[]): string[] {
  const had = memo.get(shape);
  if (had?.paddocks === paddocks) return had.ids;
  const r = shape.coordinates[0] ?? [];
  const xs = r.map((p) => p[0]), ys = r.map((p) => p[1]);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const points: LonLat[] = [];
  for (let i = 0; i < GRID; i++)
    for (let j = 0; j < GRID; j++) {
      const p: LonLat = [x0 + ((x1 - x0) * (i + 0.5)) / GRID, y0 + ((y1 - y0) * (j + 0.5)) / GRID];
      if (inside(p, shape)) points.push(p);
    }
  if (!points.length && r.length > 3) points.push(interiorPoint(shape)); // a sliver between the points
  const ids = paddocks
    .map((p) => ({ id: p.id, n: points.filter((q) => inside(q, p.geometry)).length }))
    .filter((x) => x.n > 0 && x.n >= points.length * SPAN)
    .sort((a, b) => b.n - a.n)
    .map((x) => x.id);
  memo.set(shape, { paddocks, ids });
  return ids;
}

// "P1", "P1 and P2"; undefined off every paddock.
export function placeWords(ids: readonly string[], paddocks: readonly Paddock[]): string | undefined {
  const names = ids.map((id) => paddocks.find((p) => p.id === id)?.name).filter((n): n is string => !!n);
  if (names.length < 2) return names[0];
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

// When a move sent for later starts: its first step is staged, and nothing has moved yet.
export function movesAt(b: BoundaryStatus | undefined, now: number): string | undefined {
  if (b?.move?.status !== "sweeping") return undefined;
  // Another boundary may be staged before it.
  const { decision_id } = b.move;
  return (b.staged ?? (b.pending ? [b.pending] : [])).find((s) => s.decision_id === decision_id && s.effective_at && Date.parse(s.effective_at) > now)?.effective_at;
}

export interface Whereabouts {
  // The paddocks it is in: more than one while it is spread over them, none when nothing says.
  here: string[];
  // Where a running move is taking it, when it isn't all there from the start.
  to: string[];
  // In its boundary, with none of the herd in them.
  open: string[];
  // The move is set for later: until then the herd is where it was.
  later?: boolean;
  // The paddock a running move took it from, when no collar is there any more.
  left?: string;
  // False while the herd's boundary hasn't loaded: `here` is then only the herd's own record.
  known: boolean;
}

// `collars` are the herd's own, without parked ones. `decisions` name the paddock openpasture
// moved it from, when they are loaded for this herd.
export function whereabouts(herd: Herd, paddocks: readonly Paddock[], b: BoundaryStatus | undefined, collars: readonly Collar[], decisions: readonly Decision[] = []): Whereabouts {
  const record = herd.paddock_id ? [herd.paddock_id] : [];
  if (!b) return { here: record, to: [], open: [], known: false };
  const settled: Whereabouts = { here: record, to: [], open: [], known: true };

  const fixes = collars.flatMap((c) => (c.last_fix ? [{ collar: c.id, at: c.last_fix.point }] : []));
  // Paddocks can lie one in another: the smallest that has the point, as the server reads it.
  const placed = fixes.flatMap(({ collar, at }) => {
    const p = paddocks.filter((x) => inside(at, x.geometry)).sort((x, y) => x.area_ha - y.area_ha)[0];
    return p ? [{ collar, at, id: p.id }] : [];
  });
  const count = new Map<string, number>();
  for (const x of placed) count.set(x.id, (count.get(x.id) ?? 0) + 1);
  const holding = (among: ReadonlySet<string>) =>
    [...count].filter(([id, n]) => among.has(id) && n >= fixes.length * HERD).sort((x, y) => y[1] - x[1]).map(([id]) => id);

  if (b.move?.status !== "sweeping") {
    if (!b.active) return settled;
    // The boundary can take in more than the paddock on record: a move stopped half way (the herd
    // may be in a small end of it), or a boundary over two paddocks. The collars say which.
    const shape = b.active.geometry;
    const over = spans(shape, paddocks);
    const within = placed.filter((x) => inside(x.at, shape)).map((x) => x.id);
    const here = holding(new Set([...over, ...record, ...within]));
    if (here.length) return { here, to: [], open: over.filter((id) => !here.includes(id)), known: true };
    // No fix to go by: the record, unless the boundary isn't over that paddock at all.
    return !over.length || record.some((id) => over.includes(id)) ? settled : { ...settled, here: over.slice(0, 1) };
  }

  const move = b.move;
  const to = spans(move.target, paddocks);
  const started = Date.parse(move.started_at);
  const said = (decisions.find((d) => d.id === move.decision_id)?.inputs as { from_paddock_id?: string } | undefined)?.from_paddock_id;
  const stamped = paddocks.find((p) => {
    const t = p.grazed_until ? Date.parse(p.grazed_until) - started : NaN;
    return t >= -SENT_BEFORE_MS && t <= SENT_AFTER_MS;
  })?.id;
  const from = [said, stamped, herd.paddock_id].find((id) => id && !to.includes(id) && paddocks.some((p) => p.id === id));

  if (!fixes.length) return { here: from ? [from] : [], to, open: [], known: true };
  // Until the last animal is out of a paddock (one the move left behind too) it is still in use.
  const shape = b.active?.geometry;
  const still = placed.filter((x) => x.id === from || move.stragglers.includes(x.collar) || (shape && inside(x.at, shape))).map((x) => x.id);
  const here = [...new Set([...still, ...holding(new Set(paddocks.map((p) => p.id)))])].filter((id) => !to.includes(id));
  if (here.length || from) return { here, to, open: [], left: from && !here.includes(from) ? from : undefined, known: true };
  // Every animal is in the paddock the move ends in, and it never left another: a move within it.
  return holding(new Set(to)).length ? { here: to, to: [], open: [], known: true } : { here: [], to, open: [], known: true };
}

// A paddock's status in a word or two, given where every herd is.
export function paddockWord(p: Pick<Paddock, "id" | "status">, herds: readonly Whereabouts[]): string {
  if (herds.some((w) => w.here.includes(p.id) && (w.later || !w.to.length))) return "grazing";
  if (herds.some((w) => w.here.includes(p.id))) return "herd leaving";
  if (herds.some((w) => !w.later && w.to.includes(p.id))) return "herd on its way";
  if (herds.some((w) => w.to.includes(p.id))) return "herd due later";
  return p.status === "grazing" ? "no herd here" : p.status;
}
