// What Settings says about each land data source.

import type { LandData, LandSource } from "../../api/land";

export const LAND_NAMES: Record<LandSource["source"], string> = {
  elevation: "Elevation and slope",
  soil: "Soil",
  flood: "Flood zones",
  weather: "Weather and forecast",
  trees: "Trees",
  satellite: "Satellite greenness",
};

export function landLine(s: LandSource, satellite: LandData["satellite"]): string {
  switch (s.status) {
    case "pending": return "Waiting to import";
    case "importing": return s.total ? `Importing, ${s.done ?? 0} of ${s.total} days` : "Importing";
    case "unavailable": return s.reason ?? "Not available here";
    case "failed": return s.updated_at ? "The last update failed. It tries again within the hour." : "The import failed. It tries again within the hour.";
    case "ready":
      if (s.source !== "satellite") return "Imported";
      return satellite.last ? `${satellite.passes} clear days, latest ${satellite.last}` : "No clear days yet";
  }
}

// Something is under way or about to be: worth asking again soon.
export const landBusy = (d: LandData): boolean => d.boundary && d.sources.some((s) => s.status === "pending" || s.status === "importing");
