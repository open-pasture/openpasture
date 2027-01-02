// The small parts the Land view is made of.

import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import type { Layer, LayerName, Source } from "../../api/library";
import { Button } from "../../ui";
import { dayText, linked, safeUrl } from "./words";

// One number and what it means beside it.
export function Stat({ label, value, sub, warn }: { label: string; value: ReactNode; sub?: ReactNode; warn?: boolean }) {
  return (
    <li className="lstat" data-warn={warn || undefined}>
      <span>{label}</span>
      <b>{value}</b>
      {sub && <small>{sub}</small>}
    </li>
  );
}

export function Out({ url, children }: { url: string | null | undefined; children: ReactNode }) {
  const to = safeUrl(url);
  return to ? <a className="llink" href={to} target="_blank" rel="noreferrer">{children}</a> : <>{children}</>;
}

// Prose from an engine or a record, its web addresses as links.
export function Prose({ text }: { text: string }) {
  return <>{linked(text).map((p, i) => (typeof p === "string" ? p : <Out key={i} url={p.url}>{p.url.replace(/^https?:\/\/(www\.)?/, "")}</Out>))}</>;
}

// The time today, the date before that.
export const when = (iso: string) => {
  const d = new Date(iso);
  return Date.now() - d.getTime() < 20 * 3600e3 ? d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" }) : dayText(d.toISOString());
};

// "U.S. Drought Monitor, asked Dec 30, 2026".
export function From({ sources, at, children }: { sources?: Source[]; at?: string; children?: ReactNode }) {
  if (!sources?.length && !children) return null;
  return (
    <p className="lfrom">
      {children}
      {(sources ?? []).map((s, i) => <span key={s.name}>{i > 0 && ", "}<Out url={s.url}>{s.name}</Out></span>)}
      {!!sources?.length && at && <>, asked {when(at)}</>}
    </p>
  );
}

// Why a layer has nothing to show, and the way to it when there is one.
export function Standing({ layer, name, ask }: { layer: Layer<unknown>; name: LayerName; ask?: (l: LayerName[]) => void }) {
  if (layer.status === "asking") return <p className="lnone">Asking. It shows here in a moment.</p>;
  const again = layer.status === "error" || layer.status === "not_asked";
  const to = safeUrl(layer.action_url);
  return (
    <p className="lnone">
      <span>{layer.reason ?? (layer.status === "empty" ? "Looked, and there is nothing on record." : "Not looked up yet.")}</span>
      {to && <a className="btn quiet sm" href={to} target="_blank" rel="noreferrer">Open Firecrawl</a>}
      {again && ask && <Button small onClick={() => ask([name])}>{layer.status === "error" ? "Try again" : "Look it up"}</Button>}
    </p>
  );
}

// How wide an element is, as it changes.
export function useWidth<T extends HTMLElement>(): [RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(Math.floor(el.clientWidth)));
    ro.observe(el);
    setW(Math.floor(el.clientWidth));
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

// What the mark under the pointer says, over it and inside the chart.
export function Tip({ x, y, width, children }: { x: number; y: number; width: number; children: ReactNode }) {
  const HALF = 96;
  return <div className="ltip" role="status" style={{ left: Math.max(HALF, Math.min(width - HALF, x)), top: y }}>{children}</div>;
}
