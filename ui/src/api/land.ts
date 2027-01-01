// Land data: elevation, soil, weather, trees and satellite greenness imported for the farm's own ground, and
// the standing grass modelled from them
// (docs/API.md, "Land data").

import { get, post } from "./http";

export interface LandSource {
  source: "elevation" | "soil" | "weather" | "trees" | "satellite";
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
  grass: string | null; // the day it is modelled to
  satellite: { passes: number; first: string | null; last: string | null };
}

export type LandLayerName = "elevation" | "slope" | "aspect" | "wetness" | "soil" | "ndvi" | "grass" | "grass_green" | "leaves";
export interface SoilUnit { key: string; name: string; drainage?: string; flooding?: string; available_water_cm?: number; production_kg_ha_yr?: number; pasture_kg_ha_yr?: number; ecological_site?: string }
export interface LandLayer {
  name: LandLayerName;
  meta: { wet_from?: number; units?: SoilUnit[]; date?: string; kg_ha_per_cm?: number };
  bbox: [number, number, number, number]; // west, south, east, north
  cell_m: number; nx: number; ny: number;
  values: (number | null)[]; // row by row from the north-west; null is unknown
}
// Every tree that stands on the grid's ground: metres east and south of its north-west corner, height
// and crown radius in metres, and 1 for one that keeps its leaves.
export type LandTree = [east: number, south: number, height: number, crown: number, evergreen: 0 | 1];
export interface LandTrees { bbox: [number, number, number, number]; width_m: number; height_m: number; trees: LandTree[] }
export interface LandPass { date: string; clear: number }

export interface LandSeen { date: string; ndvi: number; p10: number; p90: number; clear: number }
// Standing dry matter by the server's model, kg/ha.
export interface LandGrass {
  date: string; open_share: number; standing_kg_ha: number; likely_low_kg_ha: number; likely_high_kg_ha: number; p10: number; p90: number; above_residual_kg_ha: number; green_share: number;
  growth_kg_ha_day: number; eaten_kg_ha_week: number; soil_water_share: number;
  held_by?: "cold" | "heat" | "dry soil"; in_a_week_kg_ha?: number; days?: [date: string, kg_ha: number][];
}
// The days the grass layer can show, oldest first; those after `date` are the forecast.
export interface GrassDays { date: string; days: string[]; kg_ha_per_cm: number }
export interface LandArea {
  covered: number;
  terrain?: { elevation_min_m: number; elevation_max_m: number; slope_mean_pct: number; steep_share: number; faces: Partial<Record<"north" | "east" | "south" | "west" | "flat", number>>; wet_share: number };
  soils?: (SoilUnit & { share: number })[];
  greenness?: { latest?: LandSeen; usual_ndvi?: number; usual_passes: number; recent?: LandSeen[] };
  grass?: LandGrass;
  grass_model?: { check: { passes: number; beats_no_change: boolean } };
}

export const land = {
  status: () => get<LandData>("/api/land-data"),
  layer: (name: LandLayerName, date?: string) => get<LandLayer>(`/api/land-data/layers/${name}`, { date }),
  passes: () => get<LandPass[]>("/api/land-data/passes"),
  grass: () => get<GrassDays>("/api/land-data/grass"),
  trees: () => get<LandTrees>("/api/land-data/trees"),
  area: (paddock_id: string) => get<LandArea>("/api/land-data/area", { paddock_id }),
  refresh: () => post<void>("/api/land-data/refresh"),
};
