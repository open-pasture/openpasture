// What is on record about a piece of ground, read again while more is on its way.

import { useCallback, useEffect, useRef, useState } from "react";
import { library, type LayerName, type Look, type Where } from "../../api/library";
import { isAbort } from "../../api/http";
import { errorText } from "../../store/action";

const COMING_MS = 3000;
// Alerts are asked for by the server every quarter of an hour; the page follows.
const SETTLED_MS = 5 * 60_000;

export interface Looked { look?: Look; error?: string; again(): Promise<void>; ask(layers?: LayerName[], kinds?: string[]): Promise<Look>; }

// `where` null: nothing to read.
export function useLook(where: Where | null): Looked {
  const key = where ? `${where.paddock_id ?? ""}/${where.date ?? ""}` : "";
  const [got, setGot] = useState<{ key: string; look?: Look; error?: string }>({ key: "" });
  const at = useRef(key);
  at.current = key;
  const again = useCallback(async () => {
    if (!where) return;
    try {
      const look = await library.look(where);
      if (at.current === key) setGot({ key, look });
    } catch (e) {
      if (at.current === key && !isAbort(e)) setGot((g) => ({ key, look: g.key === key ? g.look : undefined, error: errorText(e) }));
    }
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps -- key is where
  useEffect(() => void again(), [again]);
  // Another place's answer is never shown as this one's.
  const look = got.key === key ? got.look : undefined;
  const coming = !!look?.asking;
  useEffect(() => {
    if (!key) return;
    const t = setInterval(() => document.visibilityState !== "hidden" && void again(), coming ? COMING_MS : SETTLED_MS);
    return () => clearInterval(t);
  }, [key, coming, again]);
  const ask = useCallback(async (layers?: LayerName[], kinds?: string[]) => {
    const asked = await library.fetch({ ...where, layers, kinds });
    // The answer is about the layers asked for; the page shows them all.
    const look = { ...(await library.look(where ?? {})), refused: asked.refused };
    if (at.current === key) setGot({ key, look });
    return look;
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps -- key is where
  return { look, error: got.key === key ? got.error : undefined, again, ask };
}
