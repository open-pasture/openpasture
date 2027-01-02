// Land data: elevation, soil and satellite greenness imported for the farm's own ground
// (docs/API.md, "Land data").

import { get, post } from "./http";

export interface LandSource {
  source: "elevation" | "soil" | "satellite";
  provider: string;
  status: "pending" | "importing" | "ready" | "unavailable" | "failed";
  reason?: string;
  done?: number; total?: number; // satellite days, while importing
  checked_at?: string; updated_at?: string;
}
export interface LandData {
  boundary: boolean;
  grid: { bbox: [number, number, number, number]; cell_m: number; nx: number; ny: number } | null;
  sources: LandSource[];
  satellite: { passes: number; first: string | null; last: string | null };
}

export type LandLayerName = "elevation" | "slope" | "aspect" | "wetness" | "soil" | "ndvi";
export interface SoilUnit { key: string; name: string; drainage?: string; flooding?: string; available_water_cm?: number; production_kg_ha_yr?: number; ecological_site?: string }
export interface LandLayer {
  name: LandLayerName;
  meta: { wet_from?: number; units?: SoilUnit[]; date?: string };
  bbox: [number, number, number, number]; // west, south, east, north
  cell_m: number; nx: number; ny: number;
  values: (number | null)[]; // row by row from the north-west; null is unknown
}
export interface LandPass { date: string; clear: number }

export interface LandSeen { date: string; ndvi: number; p10: number; p90: number; clear: number }
export interface LandArea {
  covered: number;
  terrain?: { elevation_min_m: number; elevation_max_m: number; slope_mean_pct: number; steep_share: number; faces: Partial<Record<"north" | "east" | "south" | "west" | "flat", number>>; wet_share: number };
  soils?: (SoilUnit & { share: number })[];
  greenness?: { latest?: LandSeen; usual_ndvi?: number; usual_passes: number; recent?: LandSeen[] };
}

export const land = {
  status: () => get<LandData>("/api/land-data"),
  layer: (name: LandLayerName, date?: string) => get<LandLayer>(`/api/land-data/layers/${name}`, { date }),
  passes: () => get<LandPass[]>("/api/land-data/passes"),
  area: (paddock_id: string) => get<LandArea>("/api/land-data/area", { paddock_id }),
  refresh: () => post<void>("/api/land-data/refresh"),
};
