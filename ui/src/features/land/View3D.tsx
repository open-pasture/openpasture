import type { Map as MLMap } from "maplibre-gl";
import { useEffect, useState, type ReactNode } from "react";
import type { LandSource } from "../../api/land";
import { errorText } from "../../store/action";
import { Button } from "../../ui";
import { landLine } from "../b/land";
import { landData, loadLand, stored } from "./state";

// The map's 3D button. `flat` holds the map flat for a while (drawing needs it straight down).
export function View3D({ map, flat, openSheet }: { map: MLMap; flat: boolean; openSheet(n: ReactNode): void }) {
  const d = landData.use((v) => v);
  const [on, setOn] = useState(false);
  const [err, setErr] = useState<string>();
  const heights = d?.sources.find((s) => s.source === "elevation");
  const ready = stored(d, "elevation");
  const version = ready ? encodeURIComponent(heights!.updated_at!) : undefined;
  const up = on && !flat && !!version;

  useEffect(() => {
    if (!up) return;
    let gone = false, raised = false;
    setErr(undefined);
    const code = import("./terrain");
    void code.then(async (t) => {
      await t.loadHeights(version);
      if (gone) return;
      raised = true;
      t.raise(map, version);
    }).catch((e) => {
      if (gone) return;
      setErr(errorText(e));
      setOn(false);
    });
    return () => {
      gone = true;
      if (raised) void code.then((t) => {
        try {
          t.flatten(map);
        } catch {
          /* the map went first (leaving the view) */
        }
      });
    };
  }, [map, up, version]);

  if (!d || !heights || (heights.status === "unavailable" && !ready)) return null;
  const press = () => (ready ? setOn(!on) : openSheet(<Waiting />));
  return (
    <>
      <Button small className="v3d" aria-pressed={on} title={on ? "Back to the flat map" : "See the lay of the land"} onClick={press}>3D</Button>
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
