// How an animal in the 3D view gets from one of its collar's fixes to the next: it stands and grazes
// while they say it hasn't gone anywhere, and walks when they do. Where it is comes from the collar;
// the steps between, and when it lifts its head, are a guess.

export interface Spot { x: number; y: number }

// Nearer than this to what the fixes say is where it is: a collar's fix is a few metres off itself.
const STILL_M = 2.5;
// A fix this much farther than the last ones isn't noise.
const SURE_M = 8;
// Fixes this close together are averaged over about this long, s.
const SETTLE_S = 20;
// Metres a second: a slow walk, a brisk one, and a run.
const SLOW = 0.5, BRISK = 1.5, RUN = 5;
// Farther behind than this many seconds of running and it is put there.
const LOST_S = 20;
// Radians a second it turns.
const TURN = 1.8;
// A stride of a grown cow, m.
export const STRIDE = 1.5;

export class Walker {
  x: number;
  y: number;
  // Radians, from east toward south (as the grid runs), and metres a second.
  heading: number;
  speed = 0;
  // Of the stride, radians, and how much it is walking and has its head down, 0 to 1.
  stride = 0;
  stepping = 0;
  down = 0;
  private aim: Spot;
  private fix: Spot;
  private heard: number;
  private pace = BRISK;

  constructor(at: Spot, now: number, private readonly seed: number, private size = 1) {
    this.x = at.x;
    this.y = at.y;
    this.aim = at;
    this.fix = at;
    this.heard = now;
    this.heading = seed * 2 * Math.PI;
    this.stride = seed * 17;
    this.down = this.grazing(now);
  }

  // Where its collar says it is, `now` in ms. The same place again is no news.
  told(at: Spot, now: number) {
    if (at.x === this.fix.x && at.y === this.fix.y) return;
    const gap = Math.max((now - this.heard) / 1000, 0.5), off = Math.hypot(at.x - this.aim.x, at.y - this.aim.y);
    const trust = Math.max(1 - Math.exp(-gap / SETTLE_S), off > SURE_M ? 0.75 : 0);
    this.fix = at;
    this.heard = now;
    this.aim = { x: this.aim.x + (at.x - this.aim.x) * trust, y: this.aim.y + (at.y - this.aim.y) * trust };
    const far = Math.hypot(this.aim.x - this.x, this.aim.y - this.y);
    // There by about when the next fix comes.
    this.pace = Math.min(Math.max(far / Math.min(Math.max(gap, 4), 60), SLOW), RUN);
    if (far > RUN * LOST_S) this.put(this.aim);
  }

  put(at: Spot) {
    this.x = at.x;
    this.y = at.y;
    this.speed = 0;
  }

  // Head down most of the time, up now and then for a look, each in its own time.
  private grazing(now: number) {
    const t = now / 1000, s = this.seed * 100;
    return Math.sin(t * 0.11 + s) + 0.7 * Math.sin(t * 0.047 + s * 1.7) > -0.75 ? 1 : 0;
  }

  // On by `dt` seconds. True while it is on its way.
  step(dt: number, now: number, still = false): boolean {
    const dx = this.aim.x - this.x, dy = this.aim.y - this.y, far = Math.hypot(dx, dy);
    if (still) {
      if (far > STILL_M) this.put(this.aim);
      this.speed = this.stepping = 0;
      this.down = this.grazing(0);
      return false;
    }
    const going = far > (this.speed > 0 ? 0.4 : STILL_M);
    const ease = (from: number, to: number, per_s: number) => from + Math.min(Math.max(to - from, -per_s * dt), per_s * dt);
    // Slower while it turns, and into its last steps.
    let turn = 0;
    if (going) {
      turn = Math.atan2(Math.sin(Math.atan2(dy, dx) - this.heading), Math.cos(Math.atan2(dy, dx) - this.heading));
      this.heading += Math.min(Math.max(turn, -TURN * dt), TURN * dt);
    }
    const want = going ? Math.min(this.pace, 0.35 + far * 0.8) * Math.max(Math.cos(turn), 0.15) : 0;
    this.speed = ease(this.speed, want, 1.2);
    if (!going && this.speed < 0.02) this.speed = 0;
    const went = Math.min(this.speed * dt, far);
    if (going && far > 0) {
      this.x += (dx / far) * went;
      this.y += (dy / far) * went;
      this.stride += (went / (STRIDE * this.size)) * 2 * Math.PI;
    }
    this.stepping = ease(this.stepping, Math.min(this.speed / 0.45, 1), 2.5);
    this.down = ease(this.down, this.speed > SLOW * 0.7 ? 0.12 : this.grazing(now), 0.9);
    return going || this.speed > 0;
  }
}

// Room for each: two collars' fixes may say the same spot. Moves those nearer than `apart` metres away
// from each other, and hardly the rest.
export function roomy<T extends Spot>(all: readonly T[], apart: number): Spot[] {
  const out = all.map(({ x, y }) => ({ x, y }));
  for (let round = 0; round < 4; round++)
    for (let i = 0; i < out.length; i++)
      for (let j = i + 1; j < out.length; j++) {
        const a = out[i], b = out[j], dx = b.x - a.x, dy = b.y - a.y;
        if (Math.abs(dx) >= apart || Math.abs(dy) >= apart) continue;
        const d = Math.hypot(dx, dy), push = (apart - d) / 2;
        if (push <= 0) continue;
        // On the very same spot: apart in a way that is always the same.
        const [ux, uy] = d > 1e-3 ? [dx / d, dy / d] : [Math.cos(i * 2.4 + j), Math.sin(i * 2.4 + j)];
        a.x -= ux * push; a.y -= uy * push;
        b.x += ux * push; b.y += uy * push;
      }
  return out;
}
