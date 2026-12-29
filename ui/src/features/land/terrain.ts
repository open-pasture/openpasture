// The map in 3D: the farm's own heights under the satellite photo, true to scale. Loads when 3D is
// first turned on.

import { addProtocol, type Map as MLMap } from "maplibre-gl";
import { land } from "../../api/land";
import { demTile, heights, TILE, type Heights } from "./dem";

const SCHEME = "opland";
const GROUND = "land-ground", SHADE = "land-shade";
const PITCH = 70;

// By version, so a new import isn't drawn from the map's kept tiles.
const fields = new Map<string, Heights>();
let protocol = false;

function serveTiles() {
  if (protocol) return;
  protocol = true;
  addProtocol(SCHEME, async ({ url }) => {
    const [version, z, x, y] = url.slice(SCHEME.length + 3).split("/");
    const h = fields.get(version);
    if (!h) throw new Error("No heights for this tile.");
    const img = new ImageData(demTile(h, Number(z), Number(x), Number(y)), TILE, TILE);
    // The pixels are numbers, not colours: nothing may adjust them.
    return { data: await createImageBitmap(img, { colorSpaceConversion: "none", premultiplyAlpha: "none" }) };
  });
}

export async function loadHeights(version: string): Promise<void> {
  if (fields.has(version)) return;
  const h = heights(await land.layer("elevation"));
  if (!h) throw new Error("No heights for this ground.");
  fields.clear();
  fields.set(version, h);
}

export function raise(map: MLMap, version: string) {
  serveTiles();
  const dem = () => ({ type: "raster-dem" as const, tiles: [`${SCHEME}://${version}/{z}/{x}/{y}`], tileSize: TILE, encoding: "terrarium" as const, maxzoom: 15 });
  // Two sources of one thing: MapLibre draws both badly when the ground and its shading share one.
  map.addSource(GROUND, dem());
  map.addSource(SHADE, dem());
  map.addLayer({ id: SHADE, type: "hillshade", source: SHADE, paint: { "hillshade-exaggeration": 0.5, "hillshade-shadow-color": "#0B0C09", "hillshade-highlight-color": "#FFF6DC", "hillshade-accent-color": "#0B0C09" } }, "slot-fill");
  map.setTerrain({ source: GROUND, exaggeration: 1 });
  map.setSky({ "sky-color": "#6F9CC4", "horizon-color": "#D5DEDF", "fog-color": "#C9D1CC", "sky-horizon-blend": 0.7, "horizon-fog-blend": 0.6, "fog-ground-blend": 0.85 });
  map.setMaxPitch(80);
  map.dragRotate.enable();
  map.touchZoomRotate.enableRotation();
  map.easeTo({ pitch: PITCH, duration: 1200 });
}

// Back to the flat map, straight down and north up. At once: what comes next may be drawing.
export function flatten(map: MLMap) {
  map.dragRotate.disable();
  map.touchZoomRotate.disableRotation();
  map.stop();
  map.setTerrain(null);
  map.setSky({ "atmosphere-blend": 0 });
  if (map.getLayer(SHADE)) map.removeLayer(SHADE);
  for (const s of [SHADE, GROUND]) if (map.getSource(s)) map.removeSource(s);
  map.jumpTo({ pitch: 0, bearing: 0 });
  map.setMaxPitch(60);
}
