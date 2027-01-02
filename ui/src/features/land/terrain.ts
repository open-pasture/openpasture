// The map in 3D: the farm's own heights under the satellite photo, true to scale, with its trees,
// grass and animals standing on them (scene.ts). Loads when 3D is first turned on.

import { addProtocol, type ImageSource, type Map as MLMap } from "maplibre-gl";
import { land, type LandData, type LandLayer } from "../../api/land";
import { demTile, heights, M_PER_DEG, TILE, type Heights } from "./dem";
import { openNear, sward, type Sward } from "./plants";
import { DEM_ZOOM, farAt, keepUp, levelest, RAD, Scene } from "./scene";
import { landKey } from "./state";
import { animalsOn } from "../../map/standing";
import { store } from "../../store";
import { Herd } from "./herd";

const SCHEME = "opland";
const GROUND = "land-ground", SHADE = "land-shade";
const PITCH = 70;
// The grass's colour from afar, over the photo: some summer's, whatever the day.
const TINT = "land-sward", TINT_OPACITY = 0.55;
// Standing in the grass: the eye this far from what it looks at, and this near to level.
const STAND_M = 13, STAND_PITCH = 85, LOW_ZOOM = 20, UP_ZOOM = 16.5;
// The farthest in the flat map goes, and 3D: to a blade of grass.
const MAX_ZOOM = 22, MAX_ZOOM_3D = 24;
// Leaves come and go slower than grass is grazed.
const LEAF_DAYS = 5;
const DAY_MS = 86_400_000;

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
  const dem = () => ({ type: "raster-dem" as const, tiles: [`${SCHEME}://${version}/{z}/{x}/{y}`], tileSize: TILE, encoding: "terrarium" as const, maxzoom: DEM_ZOOM });
  // Two sources of one thing: MapLibre draws both badly when the ground and its shading share one.
  map.addSource(GROUND, dem());
  map.addSource(SHADE, dem());
  map.addLayer({ id: SHADE, type: "hillshade", source: SHADE, paint: { "hillshade-exaggeration": 0.5, "hillshade-shadow-color": "#0B0C09", "hillshade-highlight-color": "#FFF6DC", "hillshade-accent-color": "#0B0C09" } }, "slot-fill");
  map.setTerrain({ source: GROUND, exaggeration: 1 });
  // The map reads the ground's height from its tiles, and where one is still loading it takes the ground
  // for sea level: the camera lands under the farm, sees no tile to load, and the map stays black. So it
  // gets the heights themselves.
  const h = fields.get(version)!, height = ({ lng, lat }: { lng: number; lat: number }) => h(lng, lat);
  Object.assign(map.terrain, { getElevationForLngLat: height, getElevationForLngLatZoom: height } satisfies Partial<typeof map.terrain>);
  map.setSky({ "sky-color": "#6F9CC4", "horizon-color": "#D5DEDF", "fog-color": "#C9D1CC", "sky-horizon-blend": 0.7, "horizon-fog-blend": 0.6, "fog-ground-blend": 0.85 });
  map.setMaxPitch(85);
  map.setMaxZoom(MAX_ZOOM_3D);
  map.dragRotate.enable();
  map.touchZoomRotate.enableRotation();
  map.setTransformCameraUpdate(({ center: { lng, lat }, zoom, pitch, bearing, elevation }) => {
    const far = farAt(map, zoom, lat), { top, bottom } = map.getPadding();
    const tilt = Math.min(pitch, levelest(map.getContainer().clientHeight, map.getVerticalFieldOfView(), (bottom ?? 0) - (top ?? 0)));
    const up = keepUp(far, tilt, bearing, (east, south) => h(lng + east / (M_PER_DEG * Math.cos(lat * RAD)), lat - south / M_PER_DEG) - elevation);
    return up.pitch === pitch ? {} : { zoom: zoom + Math.log2(far / up.far), pitch: up.pitch };
  });
  map.easeTo({ pitch: PITCH, duration: 1200 });
}

// Back to the flat map, straight down and north up. At once: what comes next may be drawing.
export function flatten(map: MLMap) {
  map.dragRotate.disable();
  map.touchZoomRotate.disableRotation();
  map.stop();
  map.setTransformCameraUpdate(null);
  map.setTerrain(null);
  map.setSky({ "atmosphere-blend": 0 });
  if (map.getLayer(SHADE)) map.removeLayer(SHADE);
  for (const s of [SHADE, GROUND]) if (map.getSource(s)) map.removeSource(s);
  map.jumpTo({ pitch: 0, bearing: 0, ...(isLow(map) ? { zoom: UP_ZOOM } : {}) });
  map.setMaxPitch(60);
  map.setMaxZoom(MAX_ZOOM);
}

// Down among the grass.
export const isLow = (map: MLMap) => map.getZoom() >= LOW_ZOOM;

export interface Planted {
  // Down to eye level by the animal nearest the middle of the map, or in the open grass nearest it, or
  // back up. False when there is neither.
  stand(): boolean;
  // Whether any animal is there to stand by.
  herd(): boolean;
}

// Trees, grass and animals on the raised ground, as they are today or on the day the grass layer shows. `slow` is
// called when this machine can't draw them, and `over` takes them away, or stops them coming.
export async function plant(map: MLMap, version: string, d: LandData, slow: () => void, over: AbortSignal): Promise<Planted | undefined> {
  const grid = d.grid!, h = fields.get(version)!;
  const nothing = () => undefined;
  const [trees, about] = await Promise.all([land.trees().catch(nothing), d.grass ? land.grass().catch(nothing) : undefined]);
  if (over.aborted) return undefined;
  const spot = (lng: number, lat: number) => scene.spot(lng, lat);
  const animals = animalsOn(map), [west, south, east, north] = grid.bbox, [wide, high] = [grid.nx * grid.cell_m, grid.ny * grid.cell_m];
  const herd = animals && new Herd(animals, {
    spot: ([lng, lat]) => spot(lng, lat), ground: (x, y) => scene.ground.at(x, y), width: wide, height: high,
    lonLat: (x, y) => [west + (x / wide) * (east - west), north - (y / high) * (north - south)],
  });
  const scene: Scene = new Scene(h, grid, trees, slow, herd, () => {
    const s = store.get();
    return s.herdId ? s.boundary[s.herdId]?.active?.geometry : undefined;
  });
  let asked = 0, shown = "", grown: Sward | undefined, leaves: LandLayer | undefined;

  const show = async () => {
    const k = landKey.get(), date = (k?.id === "land-grass" && k.day) || about?.date || new Date().toISOString().slice(0, 10);
    scene.plain = !!k;
    if (map.getLayer(TINT)) map.setLayoutProperty(TINT, "visibility", k ? "none" : "visible");
    map.triggerRepaint();
    if (date === shown) return;
    shown = date;
    const n = ++asked;
    const old = !leaves?.meta.date || Math.abs(Date.parse(leaves.meta.date) - Date.parse(date)) >= LEAF_DAYS * DAY_MS;
    const [grass, green, leafed] = await Promise.all([
      about && land.layer("grass", date).catch(nothing),
      about && land.layer("grass_green", date).catch(nothing),
      old && trees ? land.layer("leaves", date).catch(nothing) : leaves,
    ]);
    if (over.aborted || n !== asked) return;
    leaves = leafed;
    if (about && grass && green) {
      grown = sward(grass, green, about.kg_ha_per_cm);
      tint(map, grid.bbox, grown, !!landKey.get());
    }
    scene.show({ date, sward: grown, leaves });
  };
  const stop = landKey.subscribe(() => void show());
  over.addEventListener("abort", () => {
    stop();
    try {
      animals?.stand();
      for (const id of [scene.id, TINT]) if (map.getLayer(id)) map.removeLayer(id);
      if (map.getSource(TINT)) map.removeSource(TINT);
    } catch {
      /* the map went first (leaving the view) */
    }
  });
  await show();
  if (over.aborted) return undefined;
  map.addLayer(scene, "slot-points");
  if (herd) animals.stand(herd);

  return {
    herd: () => !!herd?.any(),
    stand() {
      if (isLow(map)) {
        map.easeTo({ zoom: UP_ZOOM, pitch: PITCH, duration: 1800 });
        return true;
      }
      const [w, s, e, n] = grid.bbox, c = map.getCenter(), one = herd?.by(spot(c.lng, c.lat));
      if (one) {
        const { spot: { x, y }, way } = one, lat = n - (y / high) * (n - s);
        map.easeTo({ center: [w + (x / wide) * (e - w), lat], zoom: Math.log2(farAt(map, 0, lat) / STAND_M), pitch: STAND_PITCH, ...(way === undefined ? {} : { bearing: way / RAD }), duration: 3000 });
        return true;
      }
      const open = grown && openNear(grown, ((c.lng - w) / (e - w)) * grid.nx, ((n - c.lat) / (n - s)) * grid.ny);
      if (!open) return false;
      const lat = n - (open[1] / grid.ny) * (n - s);
      map.easeTo({ center: [w + (open[0] / grid.nx) * (e - w), lat], zoom: Math.log2(farAt(map, 0, lat) / STAND_M), pitch: STAND_PITCH, duration: 3000 });
      return true;
    },
  };
}

function tint(map: MLMap, [w, s, e, n]: [number, number, number, number], g: Sward, hidden: boolean) {
  const canvas = document.createElement("canvas");
  canvas.width = g.nx;
  canvas.height = g.ny;
  canvas.getContext("2d")!.putImageData(new ImageData(g.tint, g.nx, g.ny), 0, 0);
  if (!map.getSource(TINT)) {
    map.addSource(TINT, { type: "image", coordinates: [[w, n], [e, n], [e, s], [w, s]] });
    // Right over the photo, under every layer that says something.
    const order = map.getLayersOrder();
    map.addLayer({ id: TINT, type: "raster", source: TINT, layout: { visibility: hidden ? "none" : "visible" }, paint: { "raster-opacity": TINT_OPACITY, "raster-fade-duration": 0 } }, order[order.indexOf("sat") + 1]);
  }
  (map.getSource(TINT) as ImageSource).updateImage({ image: canvas });
}
