// Slope, low ground, soil, flood zones and greenness on the map: the server's grid as an image, one pixel a cell,
// in slot-fill (above the imagery, under the paddock outlines). In 3D it lies on the ground.

import type { ImageSource, MapMouseEvent } from "maplibre-gl";
import { land, type LandLayer } from "../../api/land";
import type { OverlayCtx, OverlayHandle } from "../../map/overlays";
import { unitsNow } from "../../units";
import { errorText } from "../../store/action";
import { LAYER_OF, paint, rule, valueAt, type LandKind } from "./cells";
import { landHere, landKey } from "./state";

export const TITLES: Record<LandKind, string> = { slope: "Slope", low: "Low ground", soil: "Soil", flood: "Flood zones", green: "Greenness", grass: "Grass" };
const STRIPS: Partial<Record<LandKind, [string, string]>> = { green: ["bare or dormant", "dense"], grass: ["short", "tall"] };
const NOTES: Partial<Record<LandKind, string>> = { grass: "An estimate from satellite, weather, soil and grazing. It can be half or half again as much." };
// What a cell without a value means.
const NOTHING: Partial<Record<LandKind, string>> = { green: "Not seen that day", flood: "In no flood zone" };
// Days that saw less of the farm than this would show mostly holes.
const MIN_CLEAR = 0.5;

export function mountLand(ctx: OverlayCtx, kind: LandKind): OverlayHandle {
  const { map } = ctx;
  const id = `land-${kind}`;
  let gone = false;
  let shown: LandLayer | undefined;
  let days: string[] | undefined;
  let today: string | undefined;
  let asked = 0;
  let at: { lng: number; lat: number } | undefined;

  const head = { id, title: TITLES[kind], strip: STRIPS[kind], note: NOTES[kind] };

  const here = () => {
    const v = at && shown ? valueAt(shown, at.lng, at.lat) : undefined;
    landHere.set(v === undefined ? "" : v === null ? NOTHING[kind] ?? "Unknown here" : rule(kind, shown!, unitsNow().units).say(v));
  };
  const point = (e: MapMouseEvent) => {
    at = e.lngLat;
    here();
  };
  const left = () => {
    at = undefined;
    here();
  };

  const draw = (l: LandLayer) => {
    shown = l;
    const canvas = document.createElement("canvas");
    canvas.width = l.nx;
    canvas.height = l.ny;
    const r = rule(kind, l, unitsNow().units);
    canvas.getContext("2d")!.putImageData(new ImageData(paint(l, r), l.nx, l.ny), 0, 0);
    // The grid is even in degrees and the map isn't quite: under a metre over a 5 km farm.
    const [w, s, e, n] = l.bbox;
    if (!map.getSource(id)) {
      map.addSource(id, { type: "image", coordinates: [[w, n], [e, n], [e, s], [w, s]] });
      map.addLayer({ id, type: "raster", source: id, paint: { "raster-resampling": "nearest", "raster-fade-duration": 0 } }, ctx.beforeId("slot-fill"));
    }
    (map.getSource(id) as ImageSource).updateImage({ image: canvas });
    const note = kind === "flood" && !l.values.some((v) => v !== null) ? "FEMA maps no flood zone on this farm." : head.note;
    landKey.set({ ...head, note, steps: r.steps, days, day: l.meta.date, today, pick: load });
    here();
  };

  // The last day asked for wins, however the answers come back.
  async function load(date?: string) {
    const n = ++asked;
    if (date) landKey.set((k) => (k?.id === id ? { ...k, day: date } : k));
    try {
      const l = await land.layer(LAYER_OF[kind], date);
      if (!gone && n === asked) draw(l);
    } catch (e) {
      if (!gone && n === asked) landKey.set((k) => ({ ...(k?.id === id ? k : { ...head, steps: [] }), error: errorText(e) }));
    }
  }

  void (async () => {
    if (kind === "green") {
      const all = await land.passes().catch(() => []);
      const clear = all.filter((p) => p.clear >= MIN_CLEAR);
      days = (clear.length ? clear : all).map((p) => p.date);
      if (gone) return;
    }
    if (kind === "grass") {
      const g = await land.grass().catch(() => undefined);
      ({ days, date: today } = g ?? {});
      if (gone) return;
    }
    await load(today ?? days?.at(-1));
  })();
  map.on("mousemove", point);
  map.on("click", point);
  map.on("mouseout", left);

  return {
    destroy() {
      gone = true;
      map.off("mousemove", point);
      map.off("click", point);
      map.off("mouseout", left);
      landHere.set("");
      landKey.set((k) => (k?.id === id ? null : k));
      try {
        if (map.getLayer(id)) map.removeLayer(id);
        if (map.getSource(id)) map.removeSource(id);
      } catch {
        /* the map went first (leaving the view) */
      }
    },
  };
}
