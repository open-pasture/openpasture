// The farm's own land data where the farmer looks: the 3D map (View3D, on the map view), the slope,
// low ground, soil, greenness and grass layers, and the paddock sheet's lie of the land.

import type { OverlayCtx } from "../../map/overlays";
import { layers } from "../../map/overlays";
import { paddockSheet } from "../../registry";
import "../../styles/land.css";
import { lazyOverlay, lazySection } from "../lazy";
import type { LandKind } from "./cells";
import { landData, startLand, stored, type From } from "./state";

startLand();

const LAYERS: { kind: LandKind; label: string; from: From }[] = [
  { kind: "grass", label: "Grass by day", from: "grass" },
  { kind: "slope", label: "Slope", from: "elevation" },
  { kind: "low", label: "Low ground", from: "elevation" },
  { kind: "soil", label: "Soil", from: "soil" },
  { kind: "flood", label: "Flood zones", from: "flood" },
  { kind: "green", label: "Greenness by day", from: "satellite" },
];
LAYERS.forEach((l, i) =>
  layers.register({
    id: `land-${l.kind}`, label: l.label, order: 50 + i, only: "land",
    available: () => stored(landData.get(), l.from),
    overlay: lazyOverlay(`land-${l.kind}`, "slot-fill", () => import("./overlay").then((m) => (ctx: OverlayCtx) => m.mountLand(ctx, l.kind))),
  }));
landData.subscribe(() => layers.changed());

paddockSheet.register({ id: "land", order: 22, Section: lazySection(() => import("./Paddock").then((m) => m.PaddockLand)) });
