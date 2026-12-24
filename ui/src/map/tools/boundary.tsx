import { useEffect, useState } from "react";
import { api, type Polygon } from "../../api";
import { DEFAULT_WARN_M, SendOptions, useWarnBand } from "../../features/b/sendopts";
import type { ToolFooterProps } from "../../registry";
import { store } from "../../store";
import { useDefaultWarn } from "../../store/h";
import { Button } from "../../ui";
import { attempt } from "../../util";
import { presend, presendKey } from "../../features/f/state";
import { WayBlocked } from "../../features/f/Way";
import { useGate } from "../../features/rules";
import { DrawHint } from "../DrawHint";
import { current } from "../drawn";
import { ToolFooter, useDrawing, type ToolProps } from "../tools";

// Draw a boundary and send it to the herd's collars. The server sweeps the active
// boundary toward it; toolFooter sections (checks, schedules) show under the form.
export function BoundaryTool({ map, draw, herdId, ctx, done }: ToolProps) {
  const { drawn, geometry, corners } = useDrawing(draw, "boundary");
  // warn_m and effective_at, when set, go with the boundary and to the footer.
  const [opts, setOpts] = useState<ToolFooterProps["opts"]>({});
  const [busy, setBusy] = useState(false);
  // A refused send says why beside Send (the footer's checks cover the shape; this is the rest).
  const [err, setErr] = useState<string>();
  useEffect(() => setErr(undefined), [geometry, opts]);
  const polygon = geometry?.type === "Polygon" ? (geometry as Polygon) : undefined;
  // A herd in training mode gets its training warn when the send names none (H).
  const defaultWarn = useDefaultWarn(herdId) ?? DEFAULT_WARN_M;
  useWarnBand(map, ctx, drawn ? polygon : undefined, opts.warn_m ?? defaultWarn);
  // The safety gate may hold it: its findings show under Send, to send anyway by name.
  const gate = useGate(JSON.stringify([herdId, polygon, opts]));

  // Send waits for the check of what is on screen, or for word that it can't be had (the server
  // checks again). Something on the way that would stop the move is said here, and it isn't sent.
  const asked = herdId && polygon ? presendKey(herdId, polygon, opts) : undefined;
  const checked = presend.use((p) => !!asked && p.key === asked && (!!p.result || !!p.error));
  const refused = presend.use((p) => (p.key === asked ? p.result?.sweep?.refused : undefined));

  const send = () => {
    const g = current(draw);
    if (!g || !herdId) return;
    return attempt(() => gate.run(async (confirm, confirm_token) => {
      await api.sendBoundary(herdId, { geometry: g, ...opts, confirm, confirm_token });
      done();
      await store.refresh();
    }), { busy: setBusy, failed: setErr });
  };

  if (!drawn)
    return (
      <>
        <DrawHint label="Boundary" kind="boundary" corners={corners} />
        <Button small kind="plain" onClick={done}>Cancel</Button>
      </>
    );
  return (
    <>
      <form className="toolform" onSubmit={(e) => { e.preventDefault(); void send(); }}>
        <SendOptions opts={opts} onChange={setOpts} defaultWarn={defaultWarn} />
        <Button small kind="plain" onClick={done}>Cancel</Button>
        <Button small kind="primary" type="submit" disabled={busy || gate.busy || !checked || !!refused?.length}>{checked ? "Send" : "Checking"}</Button>
        {err && <span className="mono err ferr">{err}</span>}
      </form>
      {refused?.length ? <WayBlocked refused={refused} /> : gate.panel}
      {herdId && <ToolFooter tool="boundary" geometry={polygon} herdId={herdId} opts={opts} />}
    </>
  );
}
