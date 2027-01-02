// The land library: what is on record about the farm's ground, or a paddock's, on any day, and
// Firecrawl Alexandria, where it comes from (docs/API.md, "Land library" and "Alexandria").
// Reading never spends; asking spends Firecrawl credits within the farm's daily limit.

import { authHeaders, get, post, put } from "./http";
import type { LandArea } from "./land";
import type { Actor, LonLat } from "../api";

export type LayerName = "alerts" | "weather" | "drought" | "place" | "climate" | "photos" | "records";
// hit and empty are facts about the land (empty: looked, and there is nothing). The rest say why
// there is no fact yet.
export type LayerStatus = "hit" | "empty" | "asking" | "not_asked" | "error" | "no_coverage" | "not_yet";
export interface Source { name: string; url: string | null }
export interface Layer<T> {
  status: LayerStatus;
  reason?: string; action_url?: string; asking?: boolean;
  asked_at?: string; sources?: Source[];
  of?: "farm"; // a paddock nobody asked about by itself: the farm's
  data?: T;
}

export interface WeatherAlert {
  event: string; severity?: "Extreme" | "Severe" | "Moderate" | "Minor" | "Unknown";
  headline?: string; description?: string; instruction?: string;
  onset?: string; ends?: string; expires?: string; sender_name?: string; area_desc?: string; url?: string;
}
// D0 to D4 as 0 to 4, or -1 when most of the county is in none.
export type DroughtClass = -1 | 0 | 1 | 2 | 3 | 4;
export interface DroughtYear { year: string; weeks: number; weeks_dry: number; weeks_in_drought: number; weeks_severe: number; worst: string | null }
export interface Drought {
  county: string | null;
  now?: { code: string; worst: string | null; in_drought: boolean; map_date: string; classes: { code: string; label: string; percent: number }[] };
  history?: { years: DroughtYear[]; week?: { from: string; to: string; class: string | null; percent: number[] } | null; weeks?: [from: string, of: DroughtClass][] };
}
export interface Place {
  county: string | null; fips: string | null; state: string | null; counties: number;
  watershed: string | null; huc8: string | null; climate_division: string | null; forecast_office: string | null;
}
export interface ClimateMonth { month: string; rain_mm: number | null; normal_rain_mm: number | null; temp_c: number | null; normal_temp_c: number | null }
export type ClimateYear = [year: number, rain_mm: number, temp_c: number | null];
export interface Climate {
  from: string; to: string; normal_years: string; normal_year_rain_mm: number | null;
  month?: ClimateMonth;
  twelve_months?: { to: string; rain_mm: number; normal_rain_mm: number | null; drier_years: number; years: number };
  driest: { year: number; rain_mm: number }[]; wettest: { year: number; rain_mm: number }[];
  normal_months: { month: number; rain_mm: number | null; temp_c: number | null }[];
  years?: ClimateYear[]; year?: ClimateMonth[];
}
// corners: north-west, north-east, south-east, south-west.
export interface Photo { id: number; date: string; width: number; height: number; corners: [LonLat, LonLat, LonLat, LonLat]; sources: Source[] }
export interface LandRecord {
  summary?: string; data?: unknown;
  describes?: { from: string | null; to: string | null; basis?: string };
  match?: string; days_away?: number; evidence?: unknown;
  // license: the source's own terms, shown with every record.
  source?: { name?: string; url?: string; license?: string; retrieved_at?: string };
}
// One kind of record. total: how many there are, when more than are here.
export interface RecordLayer {
  status: string; reason?: string | null; about?: string | null; group?: string | null; note?: string;
  known_dates?: { from: string | null; to: string | null } | null; missing_years?: string[];
  asked_at?: string | null; new_since?: string;
  total: number; records: LandRecord[]; nearby: LandRecord[];
}
// new_since: when Alexandria added it, or a source to it, if lately.
// A kind nobody looked up here. credits: about what it costs; without it there is no source here, and covers says where there is.
export interface RecordKind { name: string; group?: string; about?: string; from?: string; to?: string; credits?: number; covers?: string; new_since?: string }
export interface Records {
  location: { radius_m?: number | null; parcel?: { id?: string; assessor_address?: string } | null; jurisdiction?: unknown };
  layers: Record<string, RecordLayer>;
  more: RecordKind[]; elsewhere: RecordKind[];
}

export interface DayWeather { temp_min_c: number; temp_max_c: number; rain_mm: number; rain_30_days_mm: number }
// What a past day was like, from the farm's own land data.
export interface OnDay {
  seen?: { date: string; ndvi: number; p10: number; p90: number; clear: number }; seen_days_away?: number;
  standing_kg_ha?: number;
  weather?: DayWeather;
}
export interface Refusal { code: string; message: string; url?: string | null }
export interface Look {
  scope: { kind: "farm" | "paddock" | "shape"; id: string | null; name: string | null; area_ha: number };
  date: string | null; today: string;
  land?: LandArea; land_on_day?: OnDay;
  needs?: "boundary" | "key";
  layers?: {
    alerts?: Layer<{ alerts: WeatherAlert[] }>;
    // Only for a day the farm's own weather (land_on_day) doesn't reach back to.
    weather?: Layer<DayWeather>;
    drought?: Layer<Drought>; place?: Layer<Place>; climate?: Layer<Climate>;
    photos?: Layer<{ photos: Photo[] }>; records?: Layer<Records>;
  };
  missing?: { layers: LayerName[]; credits: number };
  credits: { daily: number; left: number };
  asking: boolean;
  refused?: Refusal;
}

export interface Found { title: string; summary?: string | null; url?: string | null; from?: string | null; year?: number | string | null }
export interface Research { guides: Found[]; papers: Found[]; credits: number; failed: string[] }
export interface Asked { id: string; done: boolean; steps: string[]; answer: string | null; error: string | null }

export interface Tool { provider: string; capability: string; name?: string | null; description?: string | null; credits?: number | null; per_record?: boolean }
export interface Spending { key: boolean; daily_credits: number; automatic: boolean; spent_today: number; spent_30_days: number }
export interface Call { id: number; at: string; by: Actor | null; provider: string; capability: string; status: string; credits: number; error: { code: string; message: string } | null }

export interface Where { paddock_id?: string; date?: string }

// A photo behind the app's token: an <img> can't send one, so the picture comes as a blob. It never
// changes, so each is fetched once.
const pictures = new Map<number, Promise<string>>();
function picture(id: number): Promise<string> {
  let p = pictures.get(id);
  if (!p) {
    p = fetch(`/api/library/photos/${id}`, { headers: authHeaders() }).then(async (r) => {
      if (!r.ok) throw new Error("The photo didn't load.");
      return URL.createObjectURL(await r.blob());
    });
    p.catch(() => pictures.delete(id));
    pictures.set(id, p);
  }
  return p;
}

export const library = {
  look: (w: Where) => get<Look>("/api/library/land", { ...w }),
  // Spends. Answers with what is on record a moment later; `asking` says more is on its way.
  fetch: (w: Where & { layers?: LayerName[]; kinds?: string[]; again?: boolean }) => post<Look>("/api/library/land", w),
  picture,
  research: (q: string) => post<Research>("/api/library/research", { q }),
  ask: (question: string, w: Where) => post<{ id: string }>("/api/library/ask", { question, ...w }),
  answer: (id: string) => get<Asked>(`/api/library/ask/${id}`),
};

export const alexandria = {
  spending: () => get<Spending>("/api/alexandria"),
  limits: (l: { daily_credits?: number; automatic?: boolean }) => put<Spending>("/api/alexandria/limits", l),
  calls: (limit: number) => get<Call[]>("/api/alexandria/calls", { limit }),
  find: (q: string, limit = 8) => get<{ tools: Tool[]; total: number }>("/api/alexandria/find", { q, limit }),
};
