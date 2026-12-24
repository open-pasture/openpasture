import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { KnowledgeHit } from "../../api";
import { searchAll, type SearchHit } from "../../registry";
import { searchOpen } from "../../store/b";
import { closeDrawer } from "../../shell/panes";
import { searchKey } from "../../util";

// A 7×7 pixel magnifier, in the pixel marks' style.
const GLASS = [".###...", "#...#..", "#...#..", "#...#..", ".###...", ".....#.", "......#"];

function Glass() {
  return (
    <svg className="px" width={18} height={18} viewBox="0 0 7 7" aria-hidden>
      {GLASS.flatMap((row, y) => [...row].map((c, x) => (c === "#" ? <rect key={`${x},${y}`} x={x} y={y} width={1} height={1} /> : null)))}
    </svg>
  );
}

const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

// Top bar: "/", Ctrl+K (or the glass) opens a box that finds animals, paddocks and farm knowledge.
export function SearchBox() {
  const open = searchOpen.use((v) => v);
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [sel, setSel] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const glass = useRef<HTMLButtonElement>(null);
  // Closed with Esc: back to the glass, not to the top of the page.
  const back = useRef(false);

  // The app's other keys stay out of a text field and off the modifiers (useKey); this one is for
  // anywhere.
  useEffect(() => {
    const key = (e: globalThis.KeyboardEvent) => {
      if (!searchKey(e)) return;
      e.preventDefault();
      searchOpen.set(true);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  useEffect(() => {
    if (open) return;
    if (back.current) glass.current?.focus();
    back.current = false;
    setQ("");
    setHits([]);
    setSel(0);
  }, [open]);

  useEffect(() => {
    if (!q.trim()) return setHits([]);
    let live = true;
    const t = setTimeout(() => {
      void searchAll(q).then((h) => {
        if (!live) return;
        setHits(h.slice(0, 12));
        setSel(0);
      });
    }, 120);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [q]);

  // A click outside closes it.
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => box.current?.contains(e.target as Node) || searchOpen.set(false);
    window.addEventListener("mousedown", down);
    return () => window.removeEventListener("mousedown", down);
  }, [open]);

  if (!open)
    return (
      <button ref={glass} type="button" className="bfind" aria-label="Search" title={`Search (/ or ${MAC ? "\u2318K" : "Ctrl+K"})`} onClick={() => searchOpen.set(true)}>
        <Glass />
        <span className="blabel" aria-hidden="true">Search</span>
      </button>
    );

  const pick = (h: SearchHit | undefined) => {
    if (!h) return;
    searchOpen.set(false);
    closeDrawer();
    h.run();
  };
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      back.current = true;
      searchOpen.set(false);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (hits.length) setSel((s) => (s + (e.key === "ArrowDown" ? 1 : hits.length - 1)) % hits.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      pick(hits[sel]);
    }
  };
  return (
    <div className="bsearch" ref={box} role="search">
      <input className="input sm" autoFocus spellCheck={false} autoComplete="off" placeholder="Find an animal, paddock, collar or note" aria-label="Find"
        value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={onKey} />
      {hits.length > 0 && (
        <ul className="bhits" role="listbox" aria-label="Found">
          {hits.map((h, i) => (
            <li key={`${h.kind}:${h.label}:${i}`} role="option" aria-selected={i === sel}>
              <button type="button" onMouseEnter={() => setSel(i)} onClick={() => pick(h)}>
                <span>{h.label}</span>
                <span className="mono dim">{h.kind}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

// A knowledge entry in the map's side sheet.
export function KnowledgeSheet({ hit }: { hit: KnowledgeHit }) {
  return (
    <div className="bknow">
      <h3>{hit.title}</h3>
      <p className="mono dim">{hit.source}</p>
      <p className="body">{hit.body}</p>
    </div>
  );
}
