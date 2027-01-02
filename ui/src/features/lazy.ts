// Registering a feature without loading its code: it comes when it is first shown.

import { createElement, lazy, Suspense, type ComponentType } from "react";
import type { Overlay, OverlayCtx, OverlayHandle } from "../map/overlays";

// A map overlay whose drawing code loads with the map, not with the app.
export function lazyOverlay(id: string, slot: Overlay["slot"], load: () => Promise<(ctx: OverlayCtx) => OverlayHandle>): Overlay {
  return {
    id, slot,
    mount(ctx) {
      let h: OverlayHandle | undefined;
      let gone = false;
      void load().then((mount) => {
        if (!gone) h = mount(ctx);
      });
      return {
        update: () => h?.update?.(),
        destroy() {
          gone = true;
          h?.destroy();
        },
      };
    },
  };
}

// A section that loads on first show, suspending only itself (not the view around it).
export function lazySection<P extends object>(load: () => Promise<ComponentType<P>>): ComponentType<P> {
  const L = lazy(() => load().then((c) => ({ default: c })));
  return (p: P) => createElement(Suspense, { fallback: null }, createElement(L as ComponentType<P>, p));
}
