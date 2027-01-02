import { useEffect, useState, type ReactNode } from "react";
import type { Paddock } from "../../api";
import { land, type LandArea } from "../../api/land";
import { Spark } from "../../ui/Spark";
import { useUnits } from "../../units";
import { landLines } from "./words";

// The grass standing in this paddock, the lie of its ground, its soils, and how green it is for the time of year: what the
// agent reads for it too.
export function PaddockLand({ paddock }: { paddock: Paddock }) {
  const u = useUnits();
  const [a, setA] = useState<LandArea>();
  useEffect(() => {
    let live = true;
    setA(undefined);
    // Off the imported ground, or nothing imported yet: nothing to say.
    land.area(paddock.id).then((v) => live && setA(v), () => {});
    return () => {
      live = false;
    };
  }, [paddock.id, paddock.geometry]);
  if (!a) return null;
  const recent = [...(a.greenness?.recent ?? [])].reverse().map((s) => s.ndvi);
  const lines: [string, ReactNode][] = landLines(a, u, paddock.area_ha);
  // The past days only: the spark ends at now.
  const stood = (a.grass?.days ?? []).filter(([d]) => d <= a.grass!.date).map(([, kg]) => kg);
  if (stood.length > 1) lines.splice(1, 0, ["grass, 90 days", <Spark key="grass" values={stood} label="Standing grass over the last 90 days" />]);
  if (recent.length > 1) lines.push(["greenness, 90 days", <Spark key="spark" values={recent} label="Greenness over the last 90 days" />]);
  if (!lines.length) return null;
  return (
    <ul className="kv bfacts landfacts">
      {lines.map(([k, v]) => <li key={k}><span>{k}</span><b>{v}</b></li>)}
    </ul>
  );
}
