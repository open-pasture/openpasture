import { useCallback, useEffect, useState } from "react";
import { land, type LandData } from "../../api/land";
import { errorText, useAction } from "../../store/action";
import { Button } from "../../ui";
import { LAND_NAMES, landBusy, landLine } from "./land";

const POLL_MS = 5000;

// Settings > Farm: what was imported for the farm's ground, and a way to ask for it again.
export function LandDataSetting() {
  const [data, setData] = useState<LandData>();
  const [err, setErr] = useState<string>();
  const load = useCallback(() => land.status().then((d) => { setData(d); setErr(undefined); }, (e) => setErr(errorText(e))), []);
  useEffect(() => void load(), [load]);
  const busy = !!data && landBusy(data);
  useEffect(() => {
    if (!busy) return;
    const t = setInterval(load, POLL_MS);
    return () => clearInterval(t);
  }, [busy, load]);
  const refresh = useAction(land.refresh, { after: load });
  if (!data) return err ? <p className="err">{err}</p> : null;
  if (!data.boundary) return <p>Draw the farm boundary on the map, and it imports by itself.</p>;
  return (
    <div className="b-land">
      {data.sources.map((s) => (
        <div className="line" key={s.source} title={s.status === "failed" ? s.reason : s.provider}>
          <span>{LAND_NAMES[s.source]}</span>
          <span className="mono">{landLine(s, data.satellite)}</span>
        </div>
      ))}
      <div className="line">
        <Button small disabled={busy || refresh.busy} onClick={() => void refresh.run()}>Refresh</Button>
        {(refresh.error ?? err) && <span className="err">{refresh.error ?? err}</span>}
      </div>
    </div>
  );
}
