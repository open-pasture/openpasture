import type { Map as MLMap } from "maplibre-gl";
import { useEffect, useState, type ReactNode } from "react";
import type { LandSource } from "../../api/land";
import { errorText } from "../../store/action";
import { Button } from "../../ui";
import { landLine } from "../b/land";
import { landData, loadLand, stored } from "./state";
import type { Planted } from "./terrain";

// The map's 3D button. `flat` holds the map flat for a while (drawing needs it straight down).
export function View3D({ map, flat, openSheet }: { map: MLMap; flat: boolean; openSheet(n: ReactNode): void }) {
  const d = landData.use((v) => v);
  const [on, setOn] = useState(false);
  const [err, setErr] = useState<string>();
  const [raised, setRaised] = useState<string>();
  const [planted, setPlanted] = useState<Planted>();
  const [low, setLow] = useState(false);
  // This machine can't draw what stands on the ground.
  const [slow, setSlow] = useState(false);
  const [restored, setRestored] = useState(0);
  const heights = d?.sources.find((s) => s.source === "elevation");
  const ready = stored(d, "elevation");
  const version = ready ? encodeURIComponent(heights!.updated_at!) : undefined;
  const up = on && !flat && !!version;

  // A phone may take the graphics card away from a page in the background. When it comes back the map
  // draws itself again, but not its raised ground nor what stands on it: raise it anew.
  useEffect(() => {
    const again = () => setRestored((n) => n + 1);
    const back = () => void map.once("style.load", again);
    map.on("webglcontextrestored", back);
    return () => {
      map.off("webglcontextrestored", back);
      map.off("style.load", again);
    };
  }, [map]);

  // The ground, raised.
  useEffect(() => {
    if (!up) return;
    let gone = false, high = false;
    setErr(undefined);
    const code = import("./terrain");
    void code.then(async (t) => {
      await t.loadHeights(version);
      if (gone) return;
      high = true;
      t.raise(map, version);
      setRaised(version);
    }).catch((e) => {
      if (gone) return;
      setErr(errorText(e));
      setOn(false);
    });
    return () => {
      gone = true;
      setRaised(undefined);
      if (high) void code.then((t) => {
        try {
          t.flatten(map);
        } catch {
          /* the map went first (leaving the view) */
        }
      });
    };
  }, [map, up, version, restored]);

  // What stands on it, again when the trees or another day's grass come in.
  const plants = [raised, stored(d, "trees") && d!.sources.find((s) => s.source === "trees")!.updated_at, d?.grass].join("|");
  useEffect(() => {
    if (!raised || slow) return;
    const over = new AbortController();
    void import("./terrain").then((t) => t.plant(map, raised, landData.get()!, () => setSlow(true), over.signal)).then(
      (p) => over.signal.aborted || setPlanted(p),
      (e) => over.signal.aborted || setErr(errorText(e)),
    );
    return () => {
      over.abort();
      setPlanted(undefined);
    };
  }, [map, raised, plants, slow]);

  useEffect(() => {
    if (!raised) return;
    const look = () => void import("./terrain").then((t) => setLow(t.isLow(map)));
    look();
    map.on("zoomend", look);
    return () => void map.off("zoomend", look);
  }, [map, raised]);

  if (!d || !heights || (heights.status === "unavailable" && !ready)) return null;
  const press = () => (ready ? setOn(!on) : openSheet(<Waiting />));
  const stand = () => setErr(planted!.stand() ? undefined : "No open grass here to stand in.");
  return (
    <>
      <Button small className="v3d" aria-pressed={on} title={on ? "Back to the flat map" : "See the lay of the land"} onClick={press}>3D</Button>
      {up && planted && (planted.herd() || stored(d, "grass")) && <Button small className="v3d" aria-pressed={low} title={low ? "Back up over the farm" : planted.herd() ? "Stand by your animals" : "Stand in the grass"} onClick={stand}>Eye level</Button>}
      {up && slow && <span className="landerr">This device is too slow to draw the trees, the grass and the animals.</span>}
      {err && <span className="err landerr">{err}</span>}
    </>
  );
}

const say = (s: LandSource) => (s.status === "failed" ? `${landLine(s, { passes: 0, first: null, last: null })} ${s.reason ?? ""}` : "Getting the heights of your ground. It takes about a minute.");

// Why there is no 3D yet, and what makes it.
function Waiting() {
  const d = landData.use((v) => v);
  useEffect(() => void loadLand(), []);
  const s = d?.sources.find((x) => x.source === "elevation");
  if (!d || !s) return null;
  return (
    <div className="landwait">
      <h3>See your farm in 3D</h3>
      <p>{!d.boundary ? "Draw your farm boundary first: Draw, then Farm boundary. The heights, soil and greenness of your ground import by themselves." : stored(d, "elevation") ? "Ready. Press 3D." : say(s)}</p>
    </div>
  );
}
