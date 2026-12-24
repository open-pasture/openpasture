// The map's tools bar. Group "bar" tools are buttons; group "draw" tools share one slot
// that is a plain button while it holds one tool and the Draw menu from two on. A tool's
// key starts it; Esc leaves it. While a tool is on, the bar shows its component instead.

import { createElement, lazy, useEffect, useState, type ComponentType } from "react";
import type { Map as MLMap } from "maplibre-gl";
import type { AppState, Collar, Herd, Role } from "../api";
import { createRegistry, interleave, sectionNodes, toolFooter, useSections, type ToolFooterProps } from "../registry";
import type { Draw, DrawKind } from "./draw";
import { corners as cornersOf, currentGeometry, finished, type DrawGeometry } from "./drawn";
import type { OverlayCtx } from "./overlays";
import { typing } from "../util";

// What `when` sees: the farm, the selected herd and that herd's collars.
export interface ToolCtx { state: AppState; herdId?: string; herd?: Herd; collars: Collar[] }

export interface ToolProps {
  map: MLMap;
  draw: Draw;
  herdId?: string;
  ctx: OverlayCtx;
  // Leave the tool: the drawing is cleared and the bar comes back.
  done(): void;
}

export interface ToolItem {
  id: string;
  label: string;
  // What it is for, under its name in the desktop's Draw menu.
  hint?: string;
  key?: string;
  group: "bar" | "draw";
  order: number;
  minRole: Role;
  when?: (ctx: ToolCtx) => boolean;
  // What it draws first. The map starts drawing it as the tool is picked, so the first click
  // counts even when the tool's code is still on its way.
  mode?: DrawKind;
  Tool: ToolComponent;
}

export type ToolComponent = ComponentType<ToolProps> & { preload?: () => Promise<unknown> };

// A tool whose code loads on demand, or ahead with preload() once the map is up. A tool loaded
// ahead renders at once: React.lazy would still wait, up to 300 ms, and lose the clicks meanwhile.
export function lazyTool(load: () => Promise<ComponentType<ToolProps>>): ToolComponent {
  let loaded: ComponentType<ToolProps> | undefined;
  const get = () => load().then((C) => (loaded = C));
  const Later = lazy(() => get().then((C) => ({ default: C })));
  function LazyTool(props: ToolProps) {
    // The same component for as long as the tool is open.
    const [C] = useState<ComponentType<ToolProps>>(() => loaded ?? Later);
    return createElement(C, props);
  }
  return Object.assign(LazyTool, { preload: get });
}

export const tools = createRegistry<ToolItem>("tools");

// A bar tool's order places it in the bar (Boundary 10, Strip 20, Lasso 40); the draw group
// sits at DRAW_ORDER, and a draw tool's order places it in the Draw menu (Paddock 10).
export const DRAW_ORDER = 30;

// Start drawing in `mode` and follow the shape. After the first finish the shape is
// selected for editing (unless edit is false), and every edit updates `geometry`, at most
// once a frame. Leaving clears the drawing. `corners` counts those placed, for the hint. While
// drawing, Enter finishes a shape that can close and Backspace or Ctrl+Z takes back the last corner.
export function useDrawing(draw: Draw, mode: DrawKind, opts: { edit?: boolean } = {}) {
  const edit = opts.edit ?? true;
  const [drawn, setDrawn] = useState(false);
  const [geometry, setGeometry] = useState<DrawGeometry>();
  const [corners, setCorners] = useState(0);
  useEffect(() => {
    // Already in this mode: picking the tool started it, and corners may be down.
    if (draw.getMode() !== mode) startDrawing(draw, mode);
    setDrawn(false);
    setGeometry(undefined);
    let raf = 0;
    const read = () => {
      raf = 0;
      setGeometry(currentGeometry(draw));
      setCorners(cornersOf(draw));
    };
    const onFinish = (id: string | number, ctx: { action: string }) => {
      if (ctx.action !== "draw") return;
      if (edit) {
        draw.setMode("edit");
        draw.selectFeature(id);
      }
      setDrawn(true);
      read();
    };
    const onChange = () => {
      if (!raf) raf = requestAnimationFrame(read);
    };
    draw.on("finish", onFinish);
    draw.on("change", onChange);
    const early = finished(draw, mode);
    if (early !== undefined) onFinish(early, { action: "draw" });
    else read();
    return () => {
      cancelAnimationFrame(raf);
      try {
        draw.off("finish", onFinish);
        draw.off("change", onChange);
        draw.clear();
        draw.setMode("static");
      } catch {
        /* the map went first (leaving the view) */
      }
    };
  }, [draw, mode, edit]);
  useEffect(() => {
    if (drawn) return;
    const f = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement;
      if (typing(e)) return;
      if (e.key === "Backspace" || (e.key.toLowerCase() === "z" && (e.ctrlKey || e.metaKey) && !e.shiftKey)) {
        e.preventDefault();
        draw.undo();
      }
      // On the map terra-draw hears Enter itself; a focused button keeps its own.
      if (e.key === "Enter" && !el.closest("button, a, .map")) {
        e.preventDefault(); // or the same press submits the form that opens
        finishShape();
      }
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [draw, drawn]);
  return { drawn, geometry, corners };
}

export function startDrawing(draw: Draw, mode: DrawKind) {
  draw.clear();
  draw.setMode(mode);
}

// terra-draw finishes on Enter, heard on the map's canvas only.
const finishShape = () =>
  document.querySelector(".mapview .maplibregl-canvas")?.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", bubbles: true }));

// toolFooter sections for a tool's current shape, in a box under the bar; nothing when none apply.
export function ToolFooter(props: ToolFooterProps) {
  const list = useSections(toolFooter, props);
  return list.length ? createElement("div", { className: "toolfoot" }, interleave([], sectionNodes(list, props))) : null;
}
