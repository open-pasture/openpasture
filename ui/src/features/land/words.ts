// A paddock's land data in a farmer's words.

import type { LandArea } from "../../api/land";
import type { Fmt } from "../../units";
import { soilName } from "./cells";

const pct = (v: number) => `${Math.round(v * 100)}%`;

export function landLines(a: LandArea, u: Fmt, area_ha: number): [string, string][] {
  const out: [string, string][] = [];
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
  // A normal year's whole growth over the paddock, where USDA gives it for most of the ground.
  const known = soils.filter((s) => s.production_kg_ha_yr !== undefined);
  const share = known.reduce((n, s) => n + s.share, 0);
  if (share >= 0.8) out.push(["grows a year", u.mass((known.reduce((n, s) => n + s.share * s.production_kg_ha_yr!, 0) / share) * area_ha)]);
  const g = a.greenness;
  if (g?.latest) out.push(["greenness", `${g.latest.ndvi.toFixed(2)}${g.usual_ndvi !== undefined ? `, usually ${g.usual_ndvi.toFixed(2)}` : ""}`]);
  return out;
}
