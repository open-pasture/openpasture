// What stops a herd on its way to a boundary: the check walks the whole move step by step, and the
// safety gate refuses a step that crosses a road or takes in a hazard, whoever asked for the move.
// So a move that can't get there isn't offered: this says what is in the way and what to do.

import { useEffect, useState } from "react";
import type { Finding, Polygon } from "../../api";
import { fApi } from "../../api/f";
import { useNow } from "../../util";
import { flyToCause } from "./state";

// The sweep began but couldn't be followed to its end (docs/API.md).
const UNKNOWN = "way_unknown";
// Asked again this often while a move waits for an answer: the herd walks, and the map changes.
const AGAIN_MS = 60_000;

// What would stop the herd on the way to `geometry` now. `checked` once the answer is in, or
// couldn't be had: then `failed`, which is not a clear way (the server checks it again and refuses
// a move that can't get there).
export function useWay(herdId: string, geometry: Polygon | undefined): { checked: boolean; failed: boolean; refused: Finding[] } {
  const [got, setGot] = useState<{ key: string; failed?: boolean; refused: Finding[] }>();
  const key = geometry ? JSON.stringify([herdId, geometry.coordinates]) : "";
  const again = useNow(AGAIN_MS);
  useEffect(() => {
    if (!geometry) return;
    let live = true;
    fApi.check(herdId, { geometry, sweep: true }).then(
      (r) => live && setGot({ key, refused: r.sweep?.refused ?? [], failed: r.findings.some((f) => f.code === UNKNOWN) }),
      // Offline for a moment says nothing about the way: keep the last answer for the same move.
      () => live && setGot((was) => (was?.key === key ? was : { key, refused: [], failed: true })),
    );
    return () => void (live = false);
  }, [key, again]); // eslint-disable-line react-hooks/exhaustive-deps
  const mine = got?.key === key ? got : undefined;
  return { checked: !geometry || !!mine, failed: !!mine?.failed, refused: mine?.refused ?? [] };
}

export const WayUnknown = () => (
  <div className="fway" role="status"><p>Couldn't check the way there. openpasture checks it again before anything is sent.</p></div>
);

// `to`: where they were going, "Sim 2", when it has a name.
export function WayBlocked({ refused, to }: { refused: readonly Finding[]; to?: string }) {
  return (
    <div className="fway" role="status">
      {refused.map((f) => (
        <button key={f.code + f.text} type="button" className="fsent" data-sev="critical" title="Show on the map" onClick={() => flyToCause(f)}>{f.text}{f.code !== UNKNOWN && " on the way"}</button>
      ))}
      {refused.some((f) => f.code === UNKNOWN) ? <p>openpasture only starts a move it has checked to the end. Send them somewhere closer first.</p>
        : <p>openpasture won't walk animals through that. Take them over yourself, then fence them in {to ?? "the new boundary"}.</p>}
    </div>
  );
}
