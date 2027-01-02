import { useEffect, useRef, useState, type ReactNode } from "react";
import { Menu } from "../ui";
import { layers, mountOverlay, type LayerItem, type MapHost, type OverlayHandle } from "./overlays";

// Bottom-left of the map: the layers that have data, each on or off (no button when none has),
// (`top`: with the controls along the top right, on the desktop) and beside it `note`, the map's own word ("Simulated").
export function LayersMenu({ host, herdId, note, top }: { host: MapHost; herdId?: string; note?: ReactNode; top?: boolean }) {
  const all = layers.use();
  const [on, setOn] = useState<string[]>([]);
  const mounted = useRef(new Map<string, OverlayHandle>());
  const avail = all.filter((l) => l.available());
  const availKey = avail.map((l) => l.id).join();

  // Mount what is on and available, drop the rest.
  useEffect(() => {
    const want = new Set(avail.filter((l) => on.includes(l.id)).map((l) => l.id));
    for (const [id, h] of mounted.current)
      if (!want.has(id)) {
        h.destroy();
        mounted.current.delete(id);
      }
    for (const l of avail)
      if (want.has(l.id) && !mounted.current.has(l.id)) mounted.current.set(l.id, mountOverlay(host, l.overlay));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [availKey, on, host]);

  useEffect(() => {
    mounted.current.forEach((h) => h.update?.());
  }, [herdId]);

  useEffect(() => () => {
    mounted.current.forEach((h) => h.destroy());
    mounted.current.clear();
  }, []);

  if (!avail.length && !note) return null;
  const rivals = (l: LayerItem) => all.filter((x) => l.only && x.only === l.only).map((x) => x.id);
  const toggle = (l: LayerItem) => setOn((cur) => (cur.includes(l.id) ? cur.filter((x) => x !== l.id) : [...cur.filter((x) => !rivals(l).includes(x)), l.id]));
  return (
    <div className={"layersmenu maplow" + (top ? " top" : "")}>
      {avail.length > 0 && <Menu align={top ? "right" : "left"} trigger={<span className="btn quiet sm">Layers</span>}
        items={avail.map((l) => ({
          label: <><i className={"dot" + (on.includes(l.id) ? " ok" : "")} />{l.label}</>,
          current: on.includes(l.id),
          onSelect: () => toggle(l),
        }))} />}
      {note}
    </div>
  );
}
