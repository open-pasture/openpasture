import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";

// How long a press has to last.
const HOLD_MS = 600;
// "Hold it down" stays up this long after a press that was too short.
const HINT_MS = 1800;

// The primary action for something that moves animals: held down for a moment, so a stray click or
// a tap in a pocket does nothing. The fill shows how far along the press is. The keyboard and
// screen readers press it like any button: there a press is always meant.
export function HoldButton({ children, onHold, disabled, className }: {
  children: ReactNode; onHold: () => void; disabled?: boolean; className?: string;
}) {
  const [down, setDown] = useState(false);
  const [hint, setHint] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hintTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const latest = useRef(onHold);
  latest.current = onHold;
  const up = () => {
    clearTimeout(timer.current);
    timer.current = undefined;
    setDown(false);
  };
  useEffect(() => () => {
    clearTimeout(timer.current);
    clearTimeout(hintTimer.current);
  }, []);
  // Checking again, or sent some other way, while it was held: that press is off.
  useEffect(() => {
    if (disabled) up();
  }, [disabled]);
  const early = () => {
    if (!timer.current) return;
    up();
    setHint(true);
    clearTimeout(hintTimer.current);
    hintTimer.current = setTimeout(() => setHint(false), HINT_MS);
  };
  return (
    <button type="button" className={["btn primary hold", className ?? ""].filter(Boolean).join(" ")} disabled={disabled} data-down={down || undefined}
      style={{ "--hold": `${HOLD_MS}ms` } as CSSProperties}
      onPointerDown={(e) => {
        if (e.button !== 0 || disabled) return;
        setHint(false);
        setDown(true);
        timer.current = setTimeout(() => {
          up();
          latest.current();
        }, HOLD_MS);
      }}
      onPointerUp={early} onPointerLeave={early} onPointerCancel={up}
      // A long press on a touch screen isn't asking for a menu.
      onContextMenu={(e) => e.preventDefault()}
      // No pointer behind it: Enter, Space or an assistive press.
      onClick={(e) => e.detail === 0 && !disabled && latest.current()}>
      <span>{hint ? "Keep holding" : children}</span>
    </button>
  );
}
