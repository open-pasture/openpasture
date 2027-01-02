// Who draws the animals on a map, without MapLibre, so what only asks doesn't load it.

import type { Map as MLMap } from "maplibre-gl";
import type { LonLat } from "../api";
import type { Animals } from "./animals";

// The 3D view's own drawing of them, close up, while it is on: where it has each one stand, and
// which is at a point of the map (css pixels) or within `pad` of it.
export interface Standing {
  where(id: string): LonLat | undefined;
  at(p: { x: number; y: number }, pad: number): string | undefined;
}
// From this zoom on the standing animals are big enough to be seen and the squares go.
export const STANDING_ZOOM = 18.5;

const on = new WeakMap<MLMap, Animals>();
export const drawnOn = (map: MLMap, a: Animals) => void on.set(map, a);
// The animals drawn on a map.
export const animalsOn = (map: MLMap): Animals | undefined => on.get(map);
