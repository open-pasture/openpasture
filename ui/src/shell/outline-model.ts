// Which section of a scrolling view is being read, for the outline sidebar. Pure.

// The section being read sits within this many px of the top of the view.
export const READ_PX = 96;

export interface Scroll { top: number; client: number; height: number }

// Index of the section being read: the last whose top has passed the reading line. The line sits
// READ_PX down the view, and slides to its foot over the last screen of the scroll: the sections
// there can never reach the top, so each gets its turn as the end comes up.
// `tops` are each section's top, in order, from the top of the view as it shows now.
export function reading(tops: readonly number[], s: Scroll): number {
  if (!tops.length) return -1;
  const most = Math.max(0, s.height - s.client);
  const last = Math.min(most, s.client);
  const left = Math.max(0, most - s.top);
  const through = last > 0 && left < last ? 1 - left / last : 0;
  const line = READ_PX + through * Math.max(0, s.client - READ_PX);
  let at = 0;
  tops.forEach((t, i) => {
    if (t <= line) at = i;
  });
  return at;
}
