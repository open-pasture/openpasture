// A move under way, the thing to look at while it runs: how many are across, who is still walking,
// who can't be heard, about how long is left, and the way to stop it. On the desk and on the phone's herd panel.

import { useEffect, useState } from "react";
import type { Collar, Move } from "../api";
import { fApi } from "../api/f";
import { collarLabels, store, useStore } from "../store";
import { Button } from "../ui";
import { useNow } from "../util";
import { crossing } from "./pilot";
import "./move.css";

// One mark an animal up to here; past it, a bar.
const PIPS_UP_TO = 24;
// Names up to here; past it, how many.
const NAMES_UP_TO = 3;
const AGAIN_MS = 60_000;

export function MoveProgress({ herdId, move, collars, behind, away, paused, tend, busy, onStop, onFocus }: {
  herdId: string; move: Move; collars: Collar[]; behind: string[]; away: string[]; paused: boolean; tend: boolean; busy: boolean; onStop: () => void; onFocus: (ids: string[]) => void;
}) {
  const animals = useStore((s) => s.animals);
  const now = useNow(5000);
  const { across, walking, quiet } = crossing(move, collars, behind, away, now);
  const left = useMinutesLeft(herdId, move, paused);
  const of = across.length + walking.length + quiet.length + behind.length;
  const names = collarLabels(store.get().collars, animals);
  const who = (ids: string[]) => (ids.length <= NAMES_UP_TO ? listed(ids.map((id) => names.get(id) ?? "one")) : `${ids.length}`);
  return (
    <div className="mvp">
      <p className="mvpn"><b>{across.length}</b> of {of} across{left !== undefined && walking.length > 0 && <span className="mono">about {left} min left</span>}</p>
      {of <= PIPS_UP_TO ? (
        <div className="mvpips" aria-hidden="true">
          {[...across.map((id) => [id, "in"]), ...walking.map((id) => [id, "on"]), ...quiet.map((id) => [id, "quiet"]), ...behind.map((id) => [id, "behind"])].map(([id, k]) => <i key={id} data-k={k} />)}
        </div>
      ) : (
        <div className="mvbar" aria-hidden="true">
          <i data-k="in" style={{ flexGrow: across.length }} /><i data-k="on" style={{ flexGrow: walking.length }} /><i data-k="quiet" style={{ flexGrow: quiet.length }} /><i data-k="behind" style={{ flexGrow: behind.length }} />
        </div>
      )}
      {walking.length > 0 && <button type="button" className="mvwho" title="Show on the map" onClick={() => onFocus(walking)}>{who(walking)} still walking</button>}
      {quiet.length > 0 && <button type="button" className="mvwho" title="Show on the map" onClick={() => onFocus(quiet)}>Can't hear {who(quiet)}{quiet.length > NAMES_UP_TO && " collars"}</button>}
      {behind.length > 0 && <button type="button" className="mvwho" data-k="behind" title="Show on the map" onClick={() => onFocus(behind)}>{who(behind)} left behind</button>}
      {tend && <Button className="mvstop" disabled={busy} onClick={onStop}>Stop the move</Button>}
    </div>
  );
}

const listed = (l: string[]) => (l.length < 2 ? l.join("") : `${l.slice(0, -1).join(", ")} and ${l[l.length - 1]}`);

// About how many minutes the rest of the way takes, from the server's own preview of it; nothing
// when it can't say, when something is in the way, or while the move waits.
function useMinutesLeft(herdId: string, move: Move, paused: boolean): number | undefined {
  const [got, setGot] = useState<{ id: string; minutes: number }>();
  const again = useNow(AGAIN_MS);
  const target = move.target;
  useEffect(() => {
    if (paused) return setGot(undefined);
    let live = true;
    fApi.check(herdId, { geometry: target, sweep: true }).then(
      (r) => live && setGot(r.sweep && !r.sweep.refused?.length ? { id: move.id, minutes: r.sweep.minutes } : undefined),
      () => live && setGot(undefined),
    );
    return () => void (live = false);
  }, [herdId, move.id, paused, again]); // eslint-disable-line react-hooks/exhaustive-deps
  return got?.id === move.id ? Math.max(1, Math.round(got.minutes)) : undefined;
}
