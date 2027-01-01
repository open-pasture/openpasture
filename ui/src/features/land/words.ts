// A paddock's land data in a farmer's words.

import type { LandArea } from "../../api/land";
import type { Fmt } from "../../units";
import { floodLabel, perArea, soilName } from "./cells";

const HELD = { cold: "too cold", heat: "too hot", "dry soil": "soil too dry" };
const pct = (v: number) => `${Math.round(v * 100)}%`;

export function landLines(a: LandArea, u: Fmt, area_ha: number): [string, string][] {
  const out: [string, string][] = [];
  const s = a.grass;
  if (s) {
    out.push(["grass", `about ${perArea(s.standing_kg_ha, u.units)}${s.green_share >= 0.02 ? `, ${pct(s.green_share)} green` : ", dormant"}`]);
    out.push(["likely between", `${perArea(s.likely_low_kg_ha, u.units).split(" ")[0]} and ${perArea(s.likely_high_kg_ha, u.units)}`]);
    if (s.open_share <= 0.95) out.push(["open ground", `${pct(s.open_share)}, the rest trees or buildings`]);
    // Under this much a day is no growth to plan on. A model that foretells past passes no better than "no change" only guesses.
    const guess = a.grass_model && a.grass_model.check.passes > 0 && !a.grass_model.check.beats_no_change ? ", a rough guess" : "";
    const grows = s.growth_kg_ha_day >= 2 ? `${perArea(s.growth_kg_ha_day, u.units)} a day${guess}` : "not now";
    out.push(["growing", `${grows}${s.held_by ? `, ${HELD[s.held_by]}` : ""}`]);
    if (s.eaten_kg_ha_week >= 5) out.push(["eaten this week", perArea(s.eaten_kg_ha_week, u.units)]);
  }
  const t = a.terrain;
  if (t) {
    out.push(["slope", `${Math.round(t.slope_mean_pct)}%${t.steep_share >= 0.01 ? `, ${pct(t.steep_share)} of it steep` : ""}`]);
    const [way, share] = Object.entries(t.faces).sort((x, y) => y[1] - x[1])[0] ?? [];
    if (way && share! >= 0.4) out.push(["faces", way === "flat" ? "level" : way]);
    out.push(["rise", u.len(t.elevation_max_m - t.elevation_min_m)]);
    if (t.wet_share >= 0.01) out.push(["low ground", pct(t.wet_share)]);
  }
  const soils = a.soils ?? [];
  if (soils[0]) out.push(["soil", `${soilName(soils[0].name)}${soils[0].share < 0.995 ? `, ${pct(soils[0].share)}` : ""}`]);
  // The worst zone first; in none, it says so once.
  if (a.flood) out.push(["flood zone", a.flood.length ? a.flood.map((f) => `${pct(f.share)} ${floodLabel(f.kind).toLowerCase()}`).join("\n") : "none"]);
  // A normal year over the paddock's open ground, where USDA gives it for most of the ground: a range's whole growth, else a pasture's yield.
  const year = (of: (s: (typeof soils)[number]) => number | undefined) => {
    const known = soils.filter((s) => of(s) !== undefined), share = known.reduce((n, s) => n + s.share, 0);
    return share >= 0.8 ? u.mass((known.reduce((n, s) => n + s.share * of(s)!, 0) / share) * area_ha * (s?.open_share ?? 1)) : undefined;
  };
  const grown = year((s) => s.production_kg_ha_yr), yields = year((s) => s.pasture_kg_ha_yr);
  if (grown) out.push(["grows a year", grown]);
  else if (yields) out.push(["yields a year", yields]);
  const g = a.greenness;
  if (g?.latest) out.push(["greenness", `${g.latest.ndvi.toFixed(2)}${g.usual_ndvi !== undefined ? `, usually ${g.usual_ndvi.toFixed(2)}` : ""}`]);
  return out;
}
