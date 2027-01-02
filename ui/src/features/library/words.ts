// What the land library says, in a farmer's words, and where a point of the ground falls in a
// picture of it. Pure, so it is tested without a page.

import type { Climate, ClimateMonth, DroughtClass, LayerName, Photo, RecordLayer } from "../../api/library";
import type { LonLat, Polygon } from "../../api";
import { num, type Units } from "../../units";

// "Jul 1, 2023" for a calendar date, whatever the zone.
export const dayText = (d: string) => new Date(`${d.slice(0, 10)}T12:00:00Z`).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
// "July" of "2023-07".
export const monthName = (m: string) => MONTHS[Number(m.slice(5, 7)) - 1] ?? m;
export const plural = (n: number, one: string, many = `${one}s`) => `${num(n)} ${n === 1 ? one : many}`;
export const daysBetween = (a: string, b: string) => Math.round((Date.parse(`${b.slice(0, 10)}T12:00:00Z`) - Date.parse(`${a.slice(0, 10)}T12:00:00Z`)) / 86400e3);

// ---- the address: #/land/<farm or a paddock's id>/<day> ---------------------------------------

export interface At { paddock?: string; date?: string }
export function parseAt(rest: string): At {
  const [scope, date] = rest.split("/").map(decodeURIComponent);
  return { paddock: scope && scope !== "farm" ? scope : undefined, date: /^\d{4}-\d{2}-\d{2}$/.test(date ?? "") && !Number.isNaN(Date.parse(date)) ? date : undefined };
}
export const hashAt = (a: At) => `#/land/${encodeURIComponent(a.paddock ?? "farm")}${a.date ? `/${a.date}` : ""}`;

// The same day `by` years on; Feb 29 falls back a day. Never past `today`.
export function yearsOn(date: string, by: number, today: string): string {
  const [y, m, d] = date.split("-");
  const to = `${String(Number(y) + by).padStart(4, "0")}-${m}-${m === "02" && d === "29" ? "28" : d}`;
  return to > today ? today : to;
}

// ---- drought ----------------------------------------------------------------------------------

export const DROUGHT = ["Abnormally dry", "Moderate drought", "Severe drought", "Extreme drought", "Exceptional drought"];
export const droughtWord = (c: DroughtClass) => (c < 0 ? "No drought" : DROUGHT[c]);
// "D2" → 2, "none" or null → -1.
export const droughtClass = (code: string | null | undefined): DroughtClass => {
  const n = /^D([0-4])$/.exec(code ?? "")?.[1];
  return n === undefined ? -1 : (Number(n) as DroughtClass);
};

// Where a week falls in its row of the year: 0 to 52.
export const weekOf = (from: string) => Math.min(52, Math.floor(daysBetween(`${from.slice(0, 4)}-01-01`, from) / 7));

// ---- rain and temperature ---------------------------------------------------------------------

// "34.7 in" | "881 mm": a month's or a year's rain, where a hundredth of an inch is noise.
export const rainText = (mm: number, units: Units) => (units === "imperial" ? `${num(mm / 25.4, 1)} in` : `${num(mm)} mm`);
export const rainUnit = (units: Units) => (units === "imperial" ? "in" : "mm");
export const rainIn = (mm: number, units: Units) => (units === "imperial" ? mm / 25.4 : mm);

// "Wetter than 108 of the other 130 years", counted from whichever end is nearer.
export function rankText(t: NonNullable<Climate["twelve_months"]>): string {
  const others = t.years - 1;
  const drier = Math.min(t.drier_years, others);
  if (others < 1) return "";
  if (drier === others) return `The wettest of ${t.years} years`;
  if (drier === 0) return `The driest of ${t.years} years`;
  return drier * 2 >= others ? `Wetter than ${drier} of the other ${others} years` : `Drier than ${others - drier} of the other ${others} years`;
}

// "1.7 in is normal" beside a month's rain.
export function normalText(m: ClimateMonth, units: Units): string | undefined {
  return m.normal_rain_mm === null ? undefined : `${rainText(m.normal_rain_mm, units)} is normal`;
}

// Even steps for an axis up to `max`: at most five, 1, 2 or 5 times a power of ten.
export function ticks(max: number): number[] {
  if (!(max > 0)) return [0];
  const raw = max / 4;
  const p = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((k) => k * p).find((s) => s >= raw)!;
  return Array.from({ length: Math.floor(max / step) + 1 }, (_, i) => i * step);
}

// ---- pictures ---------------------------------------------------------------------------------

// A picture of ground: its corners (north-west, north-east, south-east, south-west) and its size.
export interface Frame { corners: [LonLat, LonLat, LonLat, LonLat]; width: number; height: number }

// Where a point falls in it, in its own pixels. The corners make a parallelogram: over a farm the
// projection it was cut in is that to well under a pixel.
export function pixel(f: Frame, [lon, lat]: LonLat): [number, number] {
  const [nw, ne, , sw] = f.corners;
  const [ax, ay, bx, by] = [ne[0] - nw[0], ne[1] - nw[1], sw[0] - nw[0], sw[1] - nw[1]];
  const [px, py] = [lon - nw[0], lat - nw[1]];
  const det = ax * by - ay * bx;
  return [((px * by - py * bx) / det) * f.width, ((ax * py - ay * px) / det) * f.height];
}

export const gridFrame = ([w, s, e, n]: [number, number, number, number], nx: number, ny: number): Frame => ({ corners: [[w, n], [e, n], [e, s], [w, s]], width: nx, height: ny });

// The ground under a pixel, the other way round: which paddock was clicked.
export function ground(f: Frame, x: number, y: number): LonLat {
  const [nw, ne, , sw] = f.corners;
  const [u, v] = [x / f.width, y / f.height];
  return [nw[0] + u * (ne[0] - nw[0]) + v * (sw[0] - nw[0]), nw[1] + u * (ne[1] - nw[1]) + v * (sw[1] - nw[1])];
}

export const path = (f: Frame, p: Polygon) =>
  p.coordinates.map((r) => r.map((c, i) => `${i ? "L" : "M"}${pixel(f, c).map((v) => v.toFixed(2)).join(" ")}`).join("") + "Z").join("");

// The part of the picture to show: all of it, or round a paddock with some of its neighbours, no
// closer than `least` pixels across, and always inside the picture.
export function crop(f: Frame, p?: Polygon, least = 70): { x: number; y: number; w: number; h: number } {
  if (!p) return { x: 0, y: 0, w: f.width, h: f.height };
  const at = p.coordinates[0].map((c) => pixel(f, c));
  const [x0, x1] = [Math.min(...at.map((a) => a[0])), Math.max(...at.map((a) => a[0]))];
  const [y0, y1] = [Math.min(...at.map((a) => a[1])), Math.max(...at.map((a) => a[1]))];
  const shape = f.width / f.height;
  const h = Math.min(f.height, Math.max(least / shape, (y1 - y0) * 1.6, ((x1 - x0) * 1.6) / shape));
  const w = h * shape;
  const keep = (mid: number, size: number, all: number) => Math.min(Math.max(0, mid - size / 2), all - size);
  return { x: keep((x0 + x1) / 2, w, f.width), y: keep((y0 + y1) / 2, h, f.height), w, h };
}

// The one nearest a day, or the latest without one.
export function nearest<T extends { date: string }>(list: T[], day?: string): T | undefined {
  const byDate = [...list].sort((a, b) => a.date.localeCompare(b.date));
  if (!day) return byDate.at(-1);
  return byDate.reduce<T | undefined>((best, x) => (!best || Math.abs(daysBetween(x.date, day)) < Math.abs(daysBetween(best.date, day)) ? x : best), undefined);
}

// "3 days before", "2 weeks after", "5 years before": how far a picture is from the day asked about.
export function awayText(at: string, day: string): string {
  const n = daysBetween(day, at);
  if (n === 0) return "that day";
  const d = Math.abs(n), way = n < 0 ? "before" : "after";
  if (d < 14) return `${plural(d, "day")} ${way}`;
  if (d < 60) return `${plural(Math.round(d / 7), "week")} ${way}`;
  if (d < 700) return `${plural(Math.round(d / 30.4), "month")} ${way}`;
  return `${plural(Math.round(d / 365.25), "year")} ${way}`;
}

// Past this a photo shows another season, not the day (as the server's PHOTO_DAYS).
export const PHOTO_DAYS = 61;
export const photoFor = (photos: Photo[], day?: string) => nearest(photos, day);

// ---- records ----------------------------------------------------------------------------------

// The kinds of record in a farmer's words, what matters most first. One without words here goes by its own name.
export const RECORDS: Record<string, string> = {
  biomass_grass: "Grass grown each year", crops: "Crops each year", farming: "Farmland and irrigation", fire: "Wildfires", water: "Streams, wells and floods",
  parcels: "The lot", deeds: "Sales and deeds", tax: "Assessed value", zoning: "Zoning", permits: "Permits", liens: "Liens", land_grants: "First title",
  old_maps: "Old maps", photos: "Aerial photos", land_cover: "Ground cover each year", forest_work: "Forest work and grazing", protected_land: "Protected land", habitat: "Habitat",
  species: "Plants and animals seen", biomass_forest: "Trees", forest_change: "Trees lost", mines_energy: "Oil wells, mines and pipelines", contamination: "Spills and polluted sites",
  hazards: "Storms and quakes", geology: "Rock", built_land: "Built up", past_places: "What stood here", heritage: "Historic places", people: "People counted",
  ancient_life: "Fossils", research: "Field studies", books: "Books and newspapers", articles: "Articles",
};
export const recordName = (k: string) => RECORDS[k] ?? (k.charAt(0).toUpperCase() + k.slice(1)).replace(/_/g, " ");

const RECORD_STATE: Record<string, string> = {
  empty: "Looked, and there is nothing on record.",
  no_coverage: "No source covers this here.",
  asking: "Asking. It shows here in a moment.",
  nearby_only: "Nothing for that day. The nearest on record:",
  present_only: "Only today's is on record, not that day's:",
  skipped: "Not looked up this time: the lookup reached its cost or time limit.",
  error: "The source didn't answer.",
};

// Why a layer has no record of its own. One it looked through and found empty may still have some from other days.
export const stateText = (l: Pick<RecordLayer, "status" | "reason" | "records" | "nearby">): string | undefined =>
  l.records.length ? undefined : l.status === "empty" && l.nearby.length ? RECORD_STATE.nearby_only : l.reason ?? RECORD_STATE[l.status] ?? "Nothing came back for this.";

// How a record bears on the day, when it isn't simply of it.
const MATCH: Record<string, string> = { bracketed: "worked out from the copies either side", about: "some time in these dates", published: "printed then" };
export const matchText = (m: string | undefined) => (m ? MATCH[m] : undefined);

// The dates a record describes: "Jan 25, 2018" | "2005" | "Jan 25, 2018 to Mar 2, 2020" | "since …".
export function spanText(d: { from: string | null; to: string | null } | null | undefined): string | undefined {
  if (!d || (!d.from && !d.to)) return undefined;
  const { from, to } = d;
  if (from && to) {
    if (from === to) return dayText(from);
    if (from.endsWith("-01-01") && to.endsWith("-12-31")) return from.slice(0, 4) === to.slice(0, 4) ? from.slice(0, 4) : `${from.slice(0, 4)} to ${to.slice(0, 4)}`;
    return `${dayText(from)} to ${dayText(to)}`;
  }
  return from ? `since ${dayText(from)}` : `until ${dayText(to!)}`;
}

// The end of a record's dates nearer the day asked about: how far off it is counts from there.
export function nearestEnd(d: { from: string | null; to: string | null } | null | undefined, day: string): string | undefined {
  return (d?.to && d.to < day ? d.to : d?.from ?? d?.to) ?? undefined;
}

// A record's own fields as rows, nested ones by their path. What isn't a plain value is left out.
export function fields(v: unknown, under = ""): [string, string][] {
  if (v === null || v === undefined || v === "") return [];
  if (typeof v === "object")
    return Array.isArray(v)
      ? v.every((x) => typeof x !== "object") ? (v.length ? [[under, v.join(", ")]] : []) : v.flatMap((x, i) => fields(x, `${under} ${i + 1}`.trim()))
      : Object.entries(v).flatMap(([k, x]) => fields(x, `${under} ${k.replace(/_/g, " ")}`.trim()));
  return [[under, String(v)]];
}

// Only a web address is a link: records and answers come from outside.
export const safeUrl = (u: string | null | undefined): string | undefined => (u && /^https?:\/\//i.test(u) ? u : undefined);

// Text with its web addresses apart, to make them links. A full stop after one isn't part of it.
export function linked(text: string): (string | { url: string })[] {
  const out: (string | { url: string })[] = [];
  let at = 0;
  for (const m of text.matchAll(/https?:\/\/[^\s<>()"'\]]+/g)) {
    const url = m[0].replace(/[.,;:!?]+$/, "");
    if (m.index > at) out.push(text.slice(at, m.index));
    out.push({ url });
    at = m.index + url.length;
  }
  if (at < text.length) out.push(text.slice(at));
  return out;
}

// ---- an answer's steps -----------------------------------------------------------------------

const TOOLS: Record<string, string> = {
  look_up_land: "Read what is on record about the ground",
  fetch_land: "Looked up what was missing",
  find_data_sources: "Looked for a source",
  query_data_source: "Asked a source",
  describe_land: "Read the lie of the land",
};
// "Tool look_up_land" in words; a tool without its own, by its name.
export const stepText = (s: string) => {
  const tool = /^Tool (\w+)$/.exec(s)?.[1];
  return tool ? TOOLS[tool] ?? `Used ${tool.replace(/_/g, " ")}` : s;
};

// ---- what is missing --------------------------------------------------------------------------

const LAYER: Record<string, string> = { alerts: "weather alerts", weather: "that day's weather", drought: "drought", place: "county and watershed", climate: "rain since 1895", photos: "satellite photo", records: "records of the place" };
export function missingText(layers: LayerName[]): string {
  const names = layers.map((l) => LAYER[l] ?? l);
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}
export const costText = (n: number) => `about ${plural(n, "credit")}`;
