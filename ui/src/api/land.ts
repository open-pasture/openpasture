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

export const land = {
  status: () => get<LandData>("/api/land-data"),
  refresh: () => post<void>("/api/land-data/refresh"),
};
