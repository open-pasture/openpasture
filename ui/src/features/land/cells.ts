// How each land layer is coloured, cell by cell, and what its key and the cell under the pointer say.

import type { FloodZone, LandLayer, SoilUnit } from "../../api/land";
import { num, type Units } from "../../units";

export type LandKind = "slope" | "low" | "soil" | "flood" | "green" | "grass";
export const LAYER_OF = { slope: "slope", low: "wetness", soil: "soil", flood: "flood", green: "ndvi", grass: "grass" } as const;

export interface Step { color: string; opacity: number; label: string }
type Rule = { steps: Step[]; step(v: number): number | undefined; say(v: number): string };

// The step of the highest bound at or under v.
const at = (bounds: number[], v: number) => {
  const i = bounds.findLastIndex((b) => v >= b);
  return i < 0 ? undefined : i;
};

const SLOPE = [3, 8, 15, 25];
// In twentieths: dormant grass spans only two or three tenths.
const GREEN = [-1, ...Array.from({ length: 13 }, (_, i) => (i + 4) / 20)];
// Dormant straw to dense green, darker as it thickens.
const GREENS = ["#E2CD9C", "#D3C27A", "#B9BA5C", "#93AC48", "#6A9A38", "#45842A", "#22691F"];

// Standing grass, kg/ha: from grazed to the ground to more than most pastures ever hold.
const GRASS = Array.from({ length: 16 }, (_, i) => i * 300);

// Dry matter an area, as farmers count it: "2,700 lb/ac" | "3,030 kg/ha". To the ten: the model is no finer.
const LB_AC_PER_KG_HA = 0.892179;
export const perArea = (kg_ha: number, units: Units): string => {
  const v = units === "imperial" ? kg_ha * LB_AC_PER_KG_HA : kg_ha;
  return `${num(Math.abs(v) < 100 ? v : Math.round(v / 10) * 10)} ${units === "imperial" ? "lb/ac" : "kg/ha"}`;
};

// Evenly along GREENS, t from 0 to 1.
function greenAt(t: number): string {
  const x = t * (GREENS.length - 1), i = Math.min(Math.floor(x), GREENS.length - 2);
  const part = (hex: string, k: number) => parseInt(hex.slice(k, k + 2), 16);
  return "#" + [1, 3, 5].map((k) => Math.round(part(GREENS[i], k) + (part(GREENS[i + 1], k) - part(GREENS[i], k)) * (x - i)).toString(16).padStart(2, "0")).join("");
}

// In fixed order, told apart by every kind of colour vision next to each other; the ninth soil on is grey.
const SOILS = ["#338CED", "#E76624", "#00A888", "#D28E05", "#E24D8B", "#0AAC23", "#9887EF", "#EB6263"];
const OTHER = "#8A8980";

// Least to worst, as `rule` steps them.
const FLOOD: { kind: FloodZone["kind"]; label: string; step: Pick<Step, "color" | "opacity"> }[] = [
  { kind: "undetermined", label: "Flooding not worked out", step: { color: "#8A8980", opacity: 0.5 } },
  { kind: "moderate", label: "Under water in rarer floods, or behind a levee", step: { color: "#338CED", opacity: 0.3 } },
  { kind: "high", label: "Under water in the 100-year flood", step: { color: "#338CED", opacity: 0.6 } },
  { kind: "floodway", label: "In the path of the 100-year flood", step: { color: "#338CED", opacity: 0.9 } },
];
export const floodLabel = (k: FloodZone["kind"]) => FLOOD.find((f) => f.kind === k)?.label ?? k;

// "Florence-Labette complex" of "Florence-Labette complex, 2 to 12 percent slopes".
export const soilName = (name: string) => name.split(",")[0];
export const soilText = (u: SoilUnit) => [u.name, u.drainage?.toLowerCase()].filter(Boolean).join(", ");

export function rule(kind: LandKind, l: LandLayer, units: Units = "imperial"): Rule {
  switch (kind) {
    case "slope": return {
      steps: SLOPE.map((from, i) => ({ color: "#FF8A3D", opacity: [0.25, 0.45, 0.65, 0.88][i], label: SLOPE[i + 1] ? `${from} to ${SLOPE[i + 1]}%` : `${from}% and steeper` })),
      step: (v) => at(SLOPE, v),
      say: (v) => `${Math.round(v)}% slope`,
    };
    case "low": {
      // The wettest tenth of the farm by lie of the land, and the wettest fiftieth.
      const from = l.meta.wet_from ?? Infinity;
      const v = l.values.filter((x) => x !== null).sort((a, b) => a - b);
      const most = Math.max(v[Math.floor(v.length * 0.98)] ?? Infinity, from);
      return {
        steps: [{ color: "#338CED", opacity: 0.45, label: "Water gathers" }, { color: "#338CED", opacity: 0.85, label: "Gathers most" }],
        step: (x) => at([from, most], x),
        say: (x) => (x >= most ? "Water gathers most here" : x >= from ? "Water gathers here" : "Water runs off here"),
      };
    }
    case "soil": {
      const units = l.meta.units ?? [];
      const cells = new Map<number, number>();
      for (const v of l.values) if (v !== null) cells.set(v, (cells.get(v) ?? 0) + 1);
      const order = [...cells.keys()].sort((a, b) => cells.get(b)! - cells.get(a)! || a - b);
      const names = order.map((u) => units[u]?.name ?? "Unnamed soil");
      const short = names.map(soilName);
      // Two of one soil on different slopes keep their slopes.
      const label = (i: number) => (short.indexOf(short[i]) === short.lastIndexOf(short[i]) ? short[i] : names[i]);
      const steps = order.slice(0, SOILS.length).map((_, i) => ({ color: SOILS[i], opacity: 0.6, label: label(i) }));
      if (order.length > SOILS.length) steps.push({ color: OTHER, opacity: 0.6, label: "Other soils" });
      const slot = new Map(order.map((u, i) => [u, Math.min(i, SOILS.length)]));
      return { steps, step: (v) => slot.get(v), say: (v) => (units[v] ? soilText(units[v]) : "Unnamed soil") };
    }
    case "flood": {
      const zones = l.meta.zones ?? [];
      const has = FLOOD.filter((f) => zones.some((z) => z.kind === f.kind));
      return {
        steps: has.map((f) => ({ ...f.step, label: f.label })),
        step: (v) => {
          const i = has.findIndex((f) => f.kind === zones[v]?.kind);
          return i < 0 ? undefined : i;
        },
        say: (v) => (zones[v] ? `${floodLabel(zones[v].kind)} (zone ${zones[v].zone})` : "Unknown here"),
      };
    }
    case "green": return {
      steps: GREEN.map((from, i) => ({ color: greenAt(i / (GREEN.length - 1)), opacity: 0.85, label: from > 0 ? from.toFixed(2) : "0" })),
      step: (v) => at(GREEN, v),
      say: (v) => `Greenness ${v.toFixed(2)}`,
    };
    case "grass": return {
      steps: GRASS.map((from, i) => ({ color: greenAt(i / (GRASS.length - 1)), opacity: 0.85, label: perArea(from, units) })),
      step: (v) => at(GRASS, v),
      say: (v) => `About ${perArea(v, units)} standing`,
    };
  }
}

// The layer as an image, one pixel a cell; unknown cells and those under the first step stay clear.
export function paint(l: LandLayer, r: Rule): Uint8ClampedArray<ArrayBuffer> {
  const px = new Uint8ClampedArray(l.nx * l.ny * 4);
  const rgba = r.steps.map((s) => [...[1, 3, 5].map((i) => parseInt(s.color.slice(i, i + 2), 16)), Math.round(s.opacity * 255)]);
  l.values.forEach((v, i) => {
    const s = v === null ? undefined : r.step(v);
    if (s !== undefined) px.set(rgba[s], i * 4);
  });
  return px;
}

// The cell under a point: its value, null when unknown, undefined off the grid.
export function valueAt(l: LandLayer, lon: number, lat: number): number | null | undefined {
  const [w, s, e, n] = l.bbox;
  const x = Math.floor(((lon - w) / (e - w)) * l.nx), y = Math.floor(((n - lat) / (n - s)) * l.ny);
  return x < 0 || y < 0 || x >= l.nx || y >= l.ny ? undefined : l.values[y * l.nx + x];
}
