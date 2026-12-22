// A sidebar that lists the view's sections: every element in the view marked data-outline="Label"
// that shows (an empty section hides, and drops out here too). Clicking one scrolls to it and marks
// it; the one being read is marked as the view scrolls.

import { useEffect, useRef, useState } from "react";
import { typing } from "../util";
import { reading } from "./outline-model";
import { closeDrawer } from "./panes";

interface Entry { label: string; el: HTMLElement }

const SCROLL_KEYS = new Set(["PageDown", "PageUp", "Home", "End", "ArrowDown", "ArrowUp", " "]);

export function OutlineSidebar() {
  const [list, setList] = useState<Entry[]>([]);
  const [cur, setCur] = useState<string>();
  // The section clicked here, or worked in, stays marked until the reader scrolls on: one near the
  // foot of the view can't be brought up to the top, so where it lands says nothing.
  const picked = useRef<string>(undefined);

  useEffect(() => {
    const main = document.querySelector<HTMLElement>(".bmain > main");
    if (!main) return;
    let frame = 0;
    const scan = () => {
      frame = 0;
      const found = [...main.querySelectorAll<HTMLElement>("[data-outline]")]
        .filter((el) => el.getClientRects().length > 0 && el.offsetHeight > 0)
        .map((el) => ({ label: el.dataset.outline!, el }));
      setList((prev) => (prev.length === found.length && prev.every((p, i) => p.el === found[i].el && p.label === found[i].label) ? prev : found));
      spy();
    };
    const later = () => {
      if (!frame) frame = requestAnimationFrame(scan);
    };
    const spy = () => {
      const els = [...main.querySelectorAll<HTMLElement>("[data-outline]")].filter((el) => el.offsetHeight > 0);
      if (!els.length) return setCur(undefined);
      const held = picked.current && els.find((el) => el.dataset.outline === picked.current);
      if (held) return setCur(picked.current);
      const box = scroller(els[0]) ?? main;
      const top = box.getBoundingClientRect().top;
      const i = reading(els.map((el) => el.getBoundingClientRect().top - top), { top: box.scrollTop, client: box.clientHeight, height: box.scrollHeight });
      setCur(els[i].dataset.outline);
    };
    scan();
    const mo = new MutationObserver(later);
    mo.observe(main, { childList: true, subtree: true });
    main.addEventListener("scroll", spy, true);
    const letGo = () => void (picked.current = undefined);
    const keyed = (e: KeyboardEvent) => SCROLL_KEYS.has(e.key) && !typing(e) && letGo();
    const worked = (e: Event) => {
      const el = (e.target as HTMLElement).closest<HTMLElement>("[data-outline]");
      picked.current = el?.dataset.outline;
      if (el) spy();
    };
    main.addEventListener("wheel", letGo, { passive: true });
    main.addEventListener("touchmove", letGo, { passive: true });
    main.addEventListener("keydown", keyed);
    main.addEventListener("pointerdown", worked);
    main.addEventListener("focusin", worked);
    window.addEventListener("resize", later);
    return () => {
      mo.disconnect();
      main.removeEventListener("scroll", spy, true);
      main.removeEventListener("wheel", letGo);
      main.removeEventListener("touchmove", letGo);
      main.removeEventListener("keydown", keyed);
      main.removeEventListener("pointerdown", worked);
      main.removeEventListener("focusin", worked);
      window.removeEventListener("resize", later);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  if (!list.length) return null;
  return (
    <ul className="olist" aria-label="Sections">
      {list.map((e) => (
        <li key={e.label}>
          <button type="button" aria-current={cur === e.label ? "true" : undefined}
            onClick={() => {
              closeDrawer();
              picked.current = e.label;
              setCur(e.label);
              e.el.scrollIntoView({ behavior: "smooth", block: "start" });
            }}>
            {e.label}
          </button>
        </li>
      ))}
    </ul>
  );
}

// The nearest ancestor that scrolls.
function scroller(el: HTMLElement): HTMLElement | undefined {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const o = getComputedStyle(p).overflowY;
    if ((o === "auto" || o === "scroll") && p.scrollHeight > p.clientHeight) return p;
  }
  return undefined;
}
