import { useEffect, useState } from "react";
import { api, type Paddock } from "../../api";
import { ask } from "../../shell/bus";
import { store } from "../../store";
import { Button, Input } from "../../ui";
import { attempt } from "../../util";
import { DrawHint } from "../DrawHint";
import { current } from "../drawn";
import { useDrawing, type ToolProps } from "../tools";

// Draw a paddock, name it, save it. A refused save says why beside Save.
export function PaddockTool({ draw, done }: ToolProps) {
  const { drawn, geometry, corners } = useDrawing(draw, "paddock");
  const [name, setName] = useState(() => nextName(store.get().state?.paddocks ?? []));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  // Reshaping answers the last refusal.
  useEffect(() => setErr(undefined), [geometry]);

  const save = () => {
    const g = current(draw);
    if (!g) return;
    return attempt(async () => {
      const p = await api.createPaddock({ name: name.trim() || nextName(store.get().state?.paddocks ?? []), geometry: g });
      done();
      await store.refresh();
      // What is known about the ground just drawn.
      ask({ k: "paddock", id: p.id, still: true });
    }, { busy: setBusy, failed: setErr });
  };

  if (!drawn)
    return (
      <>
        <DrawHint label="Paddock" kind="paddock" corners={corners} />
        <Button small kind="plain" onClick={done}>Cancel</Button>
      </>
    );
  return (
    <form className="toolform" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} aria-label="Name" className="sm" />
      <Button small kind="plain" onClick={done}>Cancel</Button>
      <Button small kind="primary" type="submit" disabled={busy}>Save</Button>
      {err && <span className="mono err ferr">{err}</span>}
    </form>
  );
}

export function nextName(ps: Paddock[]) {
  let n = ps.length + 1;
  while (ps.some((p) => p.name === `P${n}`)) n++;
  return `P${n}`;
}
