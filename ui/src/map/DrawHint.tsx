import { useTouchUI } from "../features/m/phone";
import type { DrawKind } from "./draw";
import { drawHint } from "./hint";
import "./drawing.css";

// The bar while a tool is on and nothing is drawn yet: the tool's name and what to do next.
export function DrawHint({ label, kind, corners = 0 }: { label: string; kind: DrawKind | "strip"; corners?: number }) {
  const touch = useTouchUI();
  return <span className="toolhint drawhint" role="status"><b>{label}</b> {drawHint(kind, corners, touch)}</span>;
}
