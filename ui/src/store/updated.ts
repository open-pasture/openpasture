// Whether the server has a newer web app than the one on this page. The server is replaced under
// open tabs; the page goes on working until it asks for a file that only the old server had.

import { createSlice } from "./slice";

export const updated = createSlice(false);

// The app's own script in a page, by name: the build names it after its content.
export function scriptOf(page: string): string | undefined {
  for (const [tag] of page.matchAll(/<script\b[^>]*>/gi)) {
    const src = /\bsrc="([^"]+)"/i.exec(tag)?.[1];
    if (src && /\btype="module"/i.test(tag)) return src;
  }
  return undefined;
}

async function served(): Promise<string | undefined> {
  const r = await fetch("/", { cache: "no-store" });
  return r.ok ? scriptOf(await r.text()) : undefined;
}

// Asks the server for its page and compares. A page it can't read (offline, a proxy's own error) says nothing.
export async function checkUpdated(mine: string | undefined, ask: () => Promise<string | undefined> = served): Promise<void> {
  if (!mine || updated.get()) return;
  const theirs = await ask().catch(() => undefined);
  if (theirs && theirs !== mine) updated.set(true);
}

const here = () => document.querySelector<HTMLScriptElement>('script[type="module"][src]')?.getAttribute("src") ?? undefined;
export const lookForUpdate = () => void checkUpdated(here());
