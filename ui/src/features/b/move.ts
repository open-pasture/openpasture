// What the paddock sheet offers for the selected herd: move it here, fence it where it is, or
// one line saying why not (pure, tested in move.test.ts).

import type { Boundary, BoundaryStatus, Collar, Herd, Paddock, Polygon } from "../../api";
import { areaHa, inside, interiorPoint } from "../../geo";
import { shapeError } from "../../map/drawn";
import { placeWords, whereabouts } from "../../shell/where";

export type MoveOffer =
  | { k: "send"; button: string; question: string; yes: string }
  | { k: "why"; text: string };

export interface MoveFacts {
  paddock: Paddock;
  paddocks: Paddock[];
  herd?: Herd;
  // More than one herd: the button names the one it moves.
  many: boolean;
  collars: Collar[];
  // The collars have been read once.
  collarsRead: boolean;
  boundary?: BoundaryStatus;
  // Connected to the server.
  up: boolean;
  now: number;
  // "07:00" or "Wed 07:00", farm time.
  at: (ms: number) => string;
}

const outer = (g: Polygon) => areaHa({ type: "Polygon", coordinates: [g.coordinates[0]] });

// How much of the paddock a boundary sent for it takes in: "all" (the server cuts exclusions out
// and fits the edge to the collars, so near enough), "part", or "none" when it lies elsewhere
// or runs well past it.
export function covers(g: Polygon | undefined, p: Polygon): "all" | "part" | "none" {
  if (!g || !inside(interiorPoint({ type: "Polygon", coordinates: [g.coordinates[0]] }), { type: "Polygon", coordinates: [p.coordinates[0]] })) return "none";
  const r = outer(g) / outer(p);
  return r > 1.1 ? "none" : r >= 0.9 ? "all" : "part";
}

export function moveOffer(f: MoveFacts): MoveOffer | undefined {
  const { paddock: p, herd, boundary: b } = f;
  if (!herd) return undefined;
  const why = (text: string): MoveOffer => ({ k: "why", text });
  const herdWord = f.many ? herd.name : "herd";
  // Not known yet what it wears, whether it is fenced or moving: nothing to say until it is.
  if (!b || !f.collarsRead) return f.up ? undefined : why(`Offline. ${herd.name} can be moved once you're connected.`);
  if (!f.collars.some((c) => c.herd_id === herd.id && !c.parked_at)) return why(`${herd.name} has no collars on, so it can't be moved from here.`);
  if (!f.up) return why(`Offline. ${herd.name} can be moved once you're connected.`);

  // Staged for later, soonest first: sent, not in effect yet.
  const staged = (b.staged ?? (b.pending ? [b.pending] : [])).filter((s) => s.effective_at && Date.parse(s.effective_at) > f.now);
  const when = (s: Boundary) => f.at(Date.parse(s.effective_at!));
  const move = b.move?.status === "sweeping" ? b.move : undefined;
  if (move) {
    if (covers(move.target, p.geometry) !== "all") return why(`${herd.name} is on another move. Stop it or let it finish first.`);
    // A move set for later stages its first step, which isn't its target.
    const first = move.step <= 1 ? staged.find((s) => s.decision_id === move.decision_id) : undefined;
    if (first) return why(`${herd.name} is set to start moving here at ${when(first)}.`);
    return why(move.step > 0 ? `${herd.name} is being moved here now.` : `The move here starts when ${herd.name}'s collars report.`);
  }
  if (staged[0] && covers(staged[0].geometry, p.geometry) === "all") return why(`${herd.name}'s fence is set to switch to ${p.name} at ${when(staged[0])}.`);

  const held = covers(b.active?.geometry, p.geometry);
  if (held === "all") return why(`${herd.name} is fenced in here.`);
  if (p.geometry.coordinates[0].length < 4 || shapeError(p.geometry)) return why("This paddock's shape can't be used as a fence. Reshape it first.");

  if (held === "part") return { k: "send", button: `Give ${herdWord} the whole paddock`, question: `Give ${herd.name} all of ${p.name}?`, yes: "Send" };
  if (herd.paddock_id === p.id && !b.active) return { k: "send", button: `Fence ${herdWord} here`, question: `Fence ${herd.name} in ${p.name}?`, yes: "Fence" };
  // Where its collars put it: the herd's record names the paddock it was last sent to, even when
  // that move was stopped on the way.
  const from = placeWords(whereabouts(herd, f.paddocks, b, f.collars.filter((c) => c.herd_id === herd.id && !c.parked_at)).here.filter((id) => id !== p.id), f.paddocks);
  return { k: "send", button: `Move ${herdWord} here`, question: from ? `Move ${herd.name} from ${from} to ${p.name}?` : `Move ${herd.name} to ${p.name}?`, yes: "Move" };
}
