import { useEffect, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { createHold } from "./hold";

// How long a press has to last.
const HOLD_MS = 600;
// "Hold it down" stays up this long after a press that was too short.
const HINT_MS = 1800;

// The answer that moves animals in one press: held down for a moment, so a stray click or a tap in
// a pocket does nothing. The fill shows how far along the press is. The keyboard and screen readers
// press it like any button: there a press is always meant. A press belongs to what the button said
// when it began: give the button a `key` naming what it answers, so a new question ends it.
export function HoldButton({ children, onHold, disabled, className }: {
  children: ReactNode; onHold: () => void; disabled?: boolean; className?: string;
}) {
  const [down, setDown] = useState(false);
  const [hint, setHint] = useState(false);
  const hintTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const latest = useRef(onHold);
  latest.current = onHold;
  const [hold] = useState(() => createHold(HOLD_MS, {
    onDown: setDown,
    onDone: () => latest.current(),
    onShort: () => {
      setHint(true);
      clearTimeout(hintTimer.current);
      hintTimer.current = setTimeout(() => setHint(false), HINT_MS);
    },
  }));
  useEffect(() => () => {
    hold.cancel();
    clearTimeout(hintTimer.current);
  }, [hold]);
  // Checking again, or sent some other way, while it was held: that press is off.
  useEffect(() => {
    if (disabled) hold.cancel();
  }, [disabled, hold]);
  // So is one the app was left in the middle of: the finger may be up without a word.
  useEffect(() => {
    if (!down) return;
    const off = () => hold.cancel();
    window.addEventListener("blur", off);
    document.addEventListener("visibilitychange", off);
    return () => {
      window.removeEventListener("blur", off);
      document.removeEventListener("visibilitychange", off);
    };
  }, [down, hold]);
  const release = (e: PointerEvent) => hold.release(e.pointerId);
  const cancel = (e: PointerEvent) => hold.cancel(e.pointerId);
  return (
    <button type="button" className={["btn primary hold", className ?? ""].filter(Boolean).join(" ")} disabled={disabled} data-down={down || undefined}
      style={{ "--hold": `${HOLD_MS}ms` } as CSSProperties}
      onPointerDown={(e) => {
        if (e.button !== 0 || disabled) return;
        if (hold.press(e.pointerId)) setHint(false);
      }}
      // A touch stays with the button it began on, so sliding off it shows only in where it is.
      onPointerMove={(e) => {
        if (!hold.held(e.pointerId)) return;
        const r = e.currentTarget.getBoundingClientRect();
        if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) release(e);
      }}
      onPointerUp={release} onPointerLeave={release} onPointerCancel={cancel} onLostPointerCapture={cancel}
      // A long press on a touch screen isn't asking for a menu.
      onContextMenu={(e) => e.preventDefault()}
      // No pointer behind it: Enter, Space or an assistive press.
      onClick={(e) => e.detail === 0 && !disabled && latest.current()}>
      <span>{hint ? "Keep holding" : children}</span>
    </button>
  );
}
