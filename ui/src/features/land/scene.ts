// What stands in the 3D view, on the ground the map draws: every tree at its height, the grass of the
// day as tall and as green as the server's model has it, the animals where their collars say, and the
// boundary that holds them. One custom layer of the map, in plain WebGL: a tree is a few hundred
// triangles near by and a few dozen far off; grass is drawn round the eye only, thinner with distance,
// once it is close enough to be seen.

import type { CustomLayerInterface, CustomRenderMethodInput, Map as MLMap } from "maplibre-gl";
import type { Polygon, Species } from "../../api";
import type { LandData, LandLayer, LandTrees } from "../../api/land";
import { STANDING_ZOOM } from "../../map/standing";
import { beast, BEAST_VERTEX } from "./beasts";
import { TILE, type Heights } from "./dem";
import { BEAST, type Herd } from "./herd";
import { crown, GREEN, leafing, plots, random, SOIL, STRAW, TREE, TREE_VERTEX, type Mesh, type Plot, type Sward } from "./plants";
import { shaders } from "./shaders";

// The zoom of the height tiles at full detail (terrain.ts), whose pixels are the ground's lattice.
export const DEM_ZOOM = 15;
// The earth as the map has it when it lifts the ground: another one would bury the grass.
const EARTH_M = 2 * Math.PI * 6_371_008.8;
// Tall on the screen, in pixels: a tree this big is drawn whole, or plainer.
const NEAR_PX = 220, MID_PX = 45;
// An animal taller than this on the screen is drawn whole.
const WHOLE_PX = 45;
// Grass: a square of it, its tufts, and how far it is drawn, metres.
const SIDE = 8, TUFTS = 6500, BLADES = 5, REACH = 170, LITTER = 120, FULL_TO = 7;
// Farther than this a blade is bent once, not twice.
const BENT_TO = 22;
// Slower than this between two frames of wind, and less grass is drawn.
const SLOW_MS = 55, WIND_MS = 33, LEAST = 0.2, CRAWLS = 20;
// A machine with no graphics card takes seconds over a picture with every tree: these say so by name.
const NO_CARD = /swiftshader|llvmpipe|softpipe|basic render/i;
// A weak card, or one that doesn't say: past the first of these for a picture the trees are all drawn
// plainer, and past the second even so nothing is planted. Looked at this often.
const PLAINER_MS = 350, HOPELESS_MS = 700, LOOK_MS = 3000;

// What to do about the time the last two pictures took: a single slow one may be something else's doing,
// unless it is far too slow.
export function burden(took: number, before: number, rough: boolean): "fine" | "plainer" | "hopeless" {
  const limit = rough ? HOPELESS_MS : PLAINER_MS, steady = took > 3 * limit ? took : Math.min(took, before);
  return steady <= limit ? "fine" : rough ? "hopeless" : "plainer";
}

export const webX = (lon: number) => (lon + 180) / 360;
export const webY = (lat: number) => (1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) / 2;

type Mat = ArrayLike<number>;
// A matrix for places in metres from one for places on the web map: first move, then stretch.
export function inMetres(m: Mat, at: [number, number], per: [number, number, number]): Float64Array {
  const out = new Float64Array(16);
  for (let r = 0; r < 4; r++) {
    for (let c = 0; c < 3; c++) out[c * 4 + r] = m[c * 4 + r] * per[c];
    out[12 + r] = m[r] * at[0] + m[4 + r] * at[1] + m[12 + r];
  }
  return out;
}

// Where the camera is: the one place a view squeezes to nothing across, up and deep.
export function eyeOf(m: Mat): [number, number, number] {
  const row = (r: number) => [m[r], m[4 + r], m[8 + r], -m[12 + r]];
  const [a, b, c] = [row(0), row(1), row(3)];
  const det = (i: number, j: number, k: number) => a[i] * (b[j] * c[k] - b[k] * c[j]) - a[j] * (b[i] * c[k] - b[k] * c[i]) + a[k] * (b[i] * c[j] - b[j] * c[i]);
  const d = det(0, 1, 2);
  return [det(3, 1, 2) / d, det(0, 3, 2) / d, det(0, 1, 3) / d];
}

// Whether any of a ball is in view: inside the four sides and in front.
export function seer(m: Mat): (x: number, y: number, z: number, r: number) => boolean {
  const sides = [[0, 1], [0, -1], [1, 1], [1, -1]].map(([r, s]) => {
    const p = [0, 4, 8, 12].map((c) => m[c + 3] + s * m[c + r]), n = Math.hypot(p[0], p[1], p[2]);
    return p.map((v) => v / n);
  });
  return (x, y, z, r) => sides.every((p) => p[0] * x + p[1] * y + p[2] * z + p[3] > -r);
}

export const RAD = Math.PI / 180;
// How far the camera is from the middle of the picture, metres, at a zoom.
export const farAt = (map: MLMap, zoom: number, lat: number) =>
  ((map.getContainer().clientHeight / 2 / Math.tan((map.getVerticalFieldOfView() * RAD) / 2)) * EARTH_M * Math.cos(lat * RAD)) / (512 * 2 ** zoom);

// Lifts a camera that would be lower than `EYE_M` over the ground under it straight up, still looking at
// the same spot: on a slope the map would put it in the grass.
const EYE_M = 1.6;
export function keepUp(far: number, pitch: number, bearing: number, over: (east: number, south: number) => number): { far: number; pitch: number } {
  const away = far * Math.sin(pitch * RAD), high = far * Math.cos(pitch * RAD);
  const least = over(-Math.sin(bearing * RAD) * away, Math.cos(bearing * RAD) * away) + EYE_M;
  return high >= least ? { far, pitch } : { far: Math.hypot(away, least), pitch: Math.atan2(away, least) / RAD };
}

// The nearest to level a map `high` pixels tall may look with `covered` more of them under something at
// its bottom (a phone's sheet) than at its top. The horizon has to stay in what is left: with it beyond,
// the map reckons the ground ends before its fog begins, and fogs all of it white.
export const levelest = (high: number, fov: number, covered: number) =>
  90 - Math.atan((1.25 * Math.max(covered, 0)) / 2 / (0.85 * (high / 2 / Math.tan((fov * RAD) / 2)))) / RAD;

// The ground's heights where the map's own height tiles have them, as far as the grid goes.
export function lattice(h: Heights, grid: NonNullable<LandData["grid"]>) {
  const [w, s, e, n] = grid.bbox, all = TILE * 2 ** DEM_ZOOM;
  const x0 = Math.floor(webX(w) * all) - 2, y0 = Math.floor(webY(n) * all) - 2;
  const nx = Math.ceil(webX(e) * all) + 2 - x0, ny = Math.ceil(webY(s) * all) + 2 - y0;
  const lons = Array.from({ length: nx }, (_, i) => ((x0 + i + 0.5) / all) * 360 - 180);
  const z = new Float32Array(nx * ny);
  for (let j = 0; j < ny; j++) {
    const lat = (Math.atan(Math.sinh(Math.PI * (1 - (2 * (y0 + j + 0.5)) / all))) * 180) / Math.PI;
    for (let i = 0; i < nx; i++) z[j * nx + i] = Math.round(h(lons[i], lat) * 256) / 256;
  }
  const width = grid.nx * grid.cell_m, height = grid.ny * grid.cell_m;
  const per: [number, number] = [(webX(e) - webX(w)) / width, (webY(s) - webY(n)) / height];
  // Lattice place = from + metres * step.
  const from: [number, number] = [webX(w) * all - 0.5 - x0, webY(n) * all - 0.5 - y0], step: [number, number] = [per[0] * all, per[1] * all];
  const at = (x: number, y: number) => {
    const px = Math.min(Math.max(from[0] + x * step[0], 0), nx - 1.001), py = Math.min(Math.max(from[1] + y * step[1], 0), ny - 1.001);
    const i = Math.floor(px), j = Math.floor(py), u = px - i, v = py - j, k = j * nx + i;
    return (z[k] * (1 - u) + z[k + 1] * u) * (1 - v) + (z[k + nx] * (1 - u) + z[k + nx + 1] * u) * v;
  };
  return { nx, ny, z, per, from, step, at, width, height };
}

// A line on the ground as a strip standing on it, in steps short enough to follow the slope: metres east
// and south, and 0 at its foot or 1 at its top, for both ends of every step. Two triangles each.
const STEP_M = 4;
export function curtain(rings: readonly (readonly { x: number; y: number }[])[]): Float32Array {
  const out: number[] = [];
  for (const r of rings)
    for (let i = 0; i < r.length - 1; i++) {
      const a = r[i], b = r[i + 1], n = Math.max(Math.ceil(Math.hypot(b.x - a.x, b.y - a.y) / STEP_M), 1);
      const at = (k: number) => [a.x + ((b.x - a.x) * k) / n, a.y + ((b.y - a.y) * k) / n];
      for (let k = 0; k < n; k++) {
        const [p, q] = [at(k), at(k + 1)];
        for (const [v, up] of [[p, 0], [q, 0], [q, 1], [p, 0], [q, 1], [p, 1]] as const) out.push(...v, up);
      }
    }
  return new Float32Array(out);
}

type GL = WebGL2RenderingContext;
interface Program { p: WebGLProgram; u: Record<string, WebGLUniformLocation | null> }

function program(gl: GL, src: { vertex: string; fragment: string }): Program {
  const p = gl.createProgram();
  for (const [kind, text] of [[gl.VERTEX_SHADER, src.vertex], [gl.FRAGMENT_SHADER, src.fragment]] as const) {
    const s = gl.createShader(kind)!;
    gl.shaderSource(s, text);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(`3D view: ${gl.getShaderInfoLog(s)}`);
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) throw new Error(`3D view: ${gl.getProgramInfoLog(p)}`);
  const u: Program["u"] = {};
  for (let i = 0; i < (gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS) as number); i++) {
    const { name } = gl.getActiveUniform(p, i)!;
    u[name] = gl.getUniformLocation(p, name);
  }
  return { p, u };
}

// A tuft of leaves, and one of bare twigs beside it.
function leafPicture(): ImageData {
  const S = 256, r = random(7), c = document.createElement("canvas");
  c.width = S * 2;
  c.height = S;
  const g = c.getContext("2d", { willReadFrequently: true })!;
  const inside = () => {
    const a = r() * 2 * Math.PI, d = Math.sqrt(r()) * S * 0.44;
    return [S / 2 + Math.cos(a) * d, S / 2 + Math.sin(a) * d] as const;
  };
  for (let i = 0; i < 260; i++) {
    const [x, y] = inside(), v = Math.round(110 + 145 * r());
    g.fillStyle = `rgb(${v},${v},${v})`;
    g.beginPath();
    g.ellipse(x, y, 6 + 7 * r(), 3 + 3 * r(), r() * Math.PI, 0, 2 * Math.PI);
    g.fill();
  }
  const twig = (x: number, y: number, a: number, long: number, wide: number) => {
    const v = Math.round(130 + 110 * r()), bx = x + Math.cos(a) * long, by = y + Math.sin(a) * long;
    g.strokeStyle = `rgb(${v},${v},${v})`;
    g.lineWidth = wide;
    g.beginPath();
    g.moveTo(x, y);
    g.lineTo(bx, by);
    g.stroke();
    if (wide > 1.3) for (let k = 0; k < 3; k++) twig(bx, by, a + (r() - 0.5) * 1.7, long * (0.55 + 0.3 * r()), wide * 0.66);
  };
  for (let k = 0; k < 7; k++) twig(S * 1.5, S / 2, (k / 7) * 2 * Math.PI + r() * 0.5, S * 0.17, 5);
  const px = g.getImageData(0, 0, S * 2, S);
  // Where there is nothing, mid grey: smaller copies mix it in at the edges.
  for (let i = 0; i < px.data.length; i += 4) if (px.data[i + 3] < 8) px.data.set([170, 170, 170], i);
  return px;
}

export class Scene implements CustomLayerInterface {
  readonly id = "land-scene";
  readonly type = "custom";
  readonly renderingMode = "3d";
  // A land layer lies on the ground: its colours are what is asked for, so the ground stays clear.
  plain = false;
  readonly ground: ReturnType<typeof lattice>;
  private at: [number, number];
  private planted: ReturnType<typeof plots>;
  private sward?: Sward;
  private autumn = 0;
  private map?: MLMap;
  private gl?: GL;
  private programs!: Record<keyof ReturnType<typeof shaders>, Program>;
  private heights?: WebGLTexture;
  private leaf?: WebGLTexture;
  private cells?: WebGLTexture;
  private stale = true;
  private trees!: { near: Drawn; mid: Drawn; far: Drawn; shade: Drawn; list: WebGLBuffer; leaves: WebGLBuffer };
  private tufts!: Drawn;
  private plainer = 0;
  private litter!: Drawn;
  private leaves: Float32Array;
  private share = 1;
  private drew = 0;
  private crawled = 0;
  private rough = false;
  private looked?: number;
  private took = 0;
  private idle = false;
  private timer?: ReturnType<typeof setTimeout>;
  private beasts!: { fine: Map<Species, Drawn>; plain: Map<Species, Drawn>; under: Drawn; list: WebGLBuffer };
  private fence!: { vao: WebGLVertexArrayObject; points: WebGLBuffer; count: number; of?: Polygon };
  private still = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

  constructor(heights: Heights, private grid: NonNullable<LandData["grid"]>, private found: LandTrees | undefined, private giveUp: () => void, private herd?: Herd, private held: () => Polygon | undefined = () => undefined) {
    this.ground = lattice(heights, grid);
    this.at = [webX(grid.bbox[0]), webY(grid.bbox[3])];
    this.planted = plots(found?.trees ?? [], this.ground.at);
    this.leaves = new Float32Array(this.planted.order.length).fill(1);
  }

  // The day to show. Without grass (none modelled yet) only the trees stand.
  show(day: { date: string; sward?: Sward; leaves?: LandLayer }) {
    this.sward = day.sward;
    this.leaves = leafing(this.found?.trees ?? [], this.planted.order, day.leaves, this.ground.width, this.ground.height);
    const month = Number(day.date.slice(5, 7)), north = this.grid.bbox[3] > 0;
    this.autumn = (north ? [10, 11] : [4, 5]).includes(month) ? 1 : 0.35;
    this.stale = true;
    this.map?.triggerRepaint();
  }

  // Only while the map lets this layer draw: it keeps track of what it set on the card itself.
  private upload(gl: GL) {
    this.stale = false;
    plainPixels(gl);
    gl.activeTexture(gl.TEXTURE0);
    if (!this.heights) {
      this.heights = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, this.heights);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.R32F, this.ground.nx, this.ground.ny, 0, gl.RED, gl.FLOAT, this.ground.z);
      smooth(gl, gl.NEAREST);
      this.leaf = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, this.leaf!);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, leafPicture());
      gl.generateMipmap(gl.TEXTURE_2D);
      smooth(gl, gl.LINEAR, gl.LINEAR_MIPMAP_LINEAR);
      this.cells = gl.createTexture();
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, this.trees.leaves);
    gl.bufferData(gl.ARRAY_BUFFER, this.leaves, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, null);
    if (!this.sward) return;
    gl.bindTexture(gl.TEXTURE_2D, this.cells!);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, this.sward.nx, this.sward.ny, 0, gl.RGBA, gl.UNSIGNED_BYTE, this.sward.cells);
    smooth(gl, gl.LINEAR);
  }

  onAdd(map: MLMap, context: WebGLRenderingContext | WebGL2RenderingContext) {
    const gl = context as GL;
    this.map = map;
    this.gl = gl;
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    if (NO_CARD.test(String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER)))) this.stop();
    const src = shaders({ soil: SOIL, green: GREEN, straw: STRAW });
    this.programs = { tree: program(gl, src.tree), shade: program(gl, src.shade), litter: program(gl, src.litter), grass: program(gl, src.grass), beast: program(gl, src.beast), under: program(gl, src.under), fence: program(gl, src.fence) };
    const list = buffer(gl, this.planted.data), leaves = gl.createBuffer();
    const tree = (m: Mesh) => drawn(gl, m.vertices, m.indices, [[0, 3, 0], [1, 2, 3], [2, 3, 5]], TREE_VERTEX);
    const corners = new Float32Array([-1, -1, 1, -1, 1, 1, -1, 1]), two = new Uint16Array([0, 1, 2, 0, 2, 3]);
    this.trees = { near: tree(crown(110, 7)), mid: tree(crown(34, 0)), far: tree(crown(11, 0)), shade: drawn(gl, corners, two, [[0, 2, 0]], 2), list, leaves };

    // Made when one is there to draw.
    this.beasts = { fine: new Map(), plain: new Map(), under: drawn(gl, corners, two, [[0, 2, 0]], 2), list: gl.createBuffer() };
    this.fence = { vao: gl.createVertexArray(), points: gl.createBuffer(), count: 0 };
    gl.bindVertexArray(this.fence.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.fence.points);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 12, 0);
    gl.bindVertexArray(null);

    // The plain shape of each blade's points first, then the finer one.
    const blades: number[] = [], plainer: number[] = [], finer: number[] = [], r = random(3);
    for (let b = 0; b < BLADES; b++) {
      const at = blades.length / 3;
      for (const [side, up] of [[-1, 0], [1, 0], [-0.9, 0.3], [0.9, 0.3], [-0.7, 0.62], [0.7, 0.62], [0, 1]]) blades.push(side, up, b);
      plainer.push(at, at + 1, at + 4, at + 4, at + 1, at + 5, at + 4, at + 5, at + 6);
      finer.push(at, at + 1, at + 2, at + 2, at + 1, at + 3, at + 2, at + 3, at + 4, at + 4, at + 3, at + 5, at + 4, at + 5, at + 6);
    }
    this.tufts = drawn(gl, new Float32Array(blades), new Uint16Array([...plainer, ...finer]), [[0, 3, 0]], 3);
    this.plainer = plainer.length;
    const tufts = new Float32Array(TUFTS * 5);
    for (let i = 0; i < TUFTS; i++) tufts.set([r(), r(), r(), r(), i / TUFTS], i * 5);
    gl.bindVertexArray(this.tufts.vao);
    buffer(gl, tufts);
    each(gl, 1, 4, 5, 0);
    each(gl, 2, 1, 5, 4);

    // Fine enough to follow the ground's own lattice.
    const N = 4, flat: number[] = [], fx: number[] = [];
    for (let y = 0; y <= N; y++) for (let x = 0; x <= N; x++) flat.push(x / N, y / N);
    for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) {
      const k = y * (N + 1) + x;
      fx.push(k, k + 1, k + N + 2, k, k + N + 2, k + N + 1);
    }
    this.litter = drawn(gl, new Float32Array(flat), new Uint16Array(fx), [[0, 2, 0]], 2);
    gl.bindVertexArray(null);
    gl.bindBuffer(gl.ARRAY_BUFFER, null);
  }

  onRemove() {
    clearTimeout(this.timer);
    const gl = this.gl;
    this.gl = this.map = undefined;
    if (!gl) return;
    for (const p of Object.values(this.programs)) gl.deleteProgram(p.p);
    for (const t of [this.heights, this.leaf, this.cells]) gl.deleteTexture(t ?? null);
    for (const b of [this.trees.list, this.trees.leaves, this.beasts.list, this.fence.points]) gl.deleteBuffer(b);
    for (const d of [this.trees.near, this.trees.mid, this.trees.far, this.trees.shade, this.tufts, this.litter, this.fence, this.beasts.under, ...this.beasts.fine.values(), ...this.beasts.plain.values()]) gl.deleteVertexArray(d.vao);
  }

  render(context: WebGLRenderingContext | WebGL2RenderingContext, view: CustomRenderMethodInput) {
    if (this.idle) return;
    const gl = context as GL, began = performance.now();
    if (this.stale) this.upload(gl);
    // Up is stretched for the middle of the picture, wherever that is.
    const up = 1 / (EARTH_M * Math.cos((this.map!.getCenter().lat * Math.PI) / 180));
    const m = inMetres(view.defaultProjectionData.mainMatrix as Mat, this.at, [...this.ground.per, up]);
    const eye = eyeOf(m), sees = seer(m), pixel = (2 * Math.tan(view.fov / 2)) / gl.drawingBufferHeight;
    const wind = this.still ? 0 : (performance.now() / 1000) % 3600;
    const begin = (p: Program) => {
      gl.useProgram(p.p);
      gl.uniformMatrix4fv(p.u.u_m, false, Float32Array.from(m));
      gl.uniform3fv(p.u.u_eye, eye);
      gl.uniform4f(p.u.u_lattice, ...this.ground.from, ...this.ground.step);
      gl.uniform2f(p.u.u_size, this.ground.width, this.ground.height);
      gl.uniform1f(p.u.u_time, wind);
      gl.uniform1f(p.u.u_pixel, pixel);
      for (const [unit, name, t] of [[0, "u_heights", this.heights], [1, "u_sward", this.cells], [2, "u_leaf", this.leaf]] as const) {
        gl.uniform1i(p.u[name], unit);
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, t!);
      }
      return p.u;
    };
    gl.disable(gl.CULL_FACE);

    const plotsSeen = this.planted.list
      .map((p) => ({ p, far: Math.max(Math.hypot(p.x - eye[0], p.y - eye[1], p.z - eye[2]) - PLOT_R, 1) }))
      .filter(({ p }) => sees(p.x, p.y, p.z + 12, PLOT_R + 20))
      .sort((a, b) => a.far - b.far);
    const grown = this.sward ? this.near(eye, sees) : [];
    const going = this.herd?.step(performance.now(), this.still) ?? false, per_m = (far: number) => 1 / (far * pixel);
    const beasts = this.herd?.seen(eye, sees, per_m, this.rough ? Infinity : WHOLE_PX);
    const css = this.map!.getCanvas(), [wide, high] = [css.clientWidth, css.clientHeight];
    this.herd?.onScreen(eye, (x, y, z) => {
      const at = (r: number) => m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r], w = at(3);
      return w > 0 ? [(at(0) / w + 1) * 0.5 * wide, (1 - at(1) / w) * 0.5 * high] : undefined;
    }, (far) => per_m(far) * (high / gl.drawingBufferHeight));

    // What lies flat goes first and hides nothing.
    gl.depthMask(false);
    gl.enable(gl.POLYGON_OFFSET_FILL);
    gl.polygonOffset(-2, -8);
    if (grown.length && !this.plain) {
      const u = begin(this.programs.litter);
      gl.uniform1f(u.u_side, SIDE);
      gl.uniform1f(u.u_reach, LITTER);
      gl.bindVertexArray(this.litter.vao);
      for (const g of grown) {
        if (g.far > LITTER) break;
        gl.uniform2f(u.u_patch, g.x, g.y);
        gl.drawElements(gl.TRIANGLES, this.litter.count, gl.UNSIGNED_SHORT, 0);
      }
    }
    if (plotsSeen.length) {
      begin(this.programs.shade);
      for (const { p, far } of plotsSeen) if (TALL / (far * pixel) > 12) this.stand(gl, this.trees.shade, p);
    }
    const under = (ring: number) => {
      for (const s of beasts?.seen ?? []) {
        gl.uniform1f(begin(this.programs.under).u_ring, ring);
        for (const rows of [s.fine, s.plain]) this.herdOf(gl, this.beasts.under, rows);
      }
    };
    under(0);
    gl.disable(gl.POLYGON_OFFSET_FILL);
    gl.depthMask(true);

    if (plotsSeen.length) {
      const u = begin(this.programs.tree);
      const across = (r: number) => {
        const v = [m[r], m[4 + r], m[8 + r]], n = Math.hypot(...v);
        return v.map((x) => x / n) as [number, number, number];
      };
      gl.uniform3fv(u.u_right, across(0));
      gl.uniform3fv(u.u_up, across(1));
      gl.uniform1f(u.u_autumn, this.autumn);
      for (const { p, far } of plotsSeen) {
        const px = TALL / (far * pixel);
        this.stand(gl, px > NEAR_PX && !this.rough ? this.trees.near : px > MID_PX && !this.rough ? this.trees.mid : this.trees.far, p);
      }
    }
    for (const s of beasts?.seen ?? []) {
      const u = begin(this.programs.beast);
      gl.uniform1f(u.u_wool, s.species === "sheep" ? 1 : 0);
      for (const [rows, kind] of [[s.fine, "fine"], [s.plain, "plain"]] as const) {
        if (!rows.length) continue;
        let d = this.beasts[kind].get(s.species);
        if (!d) {
          const made = beast(s.species, kind === "fine");
          this.beasts[kind].set(s.species, (d = drawn(gl, made.vertices, made.indices, [[0, 3, 0], [1, 3, 3], [2, 3, 6]], BEAST_VERTEX)));
        }
        this.herdOf(gl, d, rows);
      }
    }
    if (grown.length) {
      const u = begin(this.programs.grass);
      gl.uniform1f(u.u_side, SIDE);
      gl.uniform1f(u.u_reach, REACH);
      gl.bindVertexArray(this.tufts.vao);
      for (const g of grown) {
        const part = Math.min((FULL_TO / g.far) ** 1.4, 1) * this.share;
        gl.uniform2f(u.u_patch, g.x, g.y);
        gl.uniform1f(u.u_part, part);
        const fine = g.far < BENT_TO;
        gl.drawElementsInstanced(gl.TRIANGLES, fine ? this.tufts.count - this.plainer : this.plainer, gl.UNSIGNED_SHORT, fine ? this.plainer * 2 : 0, Math.ceil(TUFTS * part));
      }
    }
    // What one sees through, last.
    gl.depthMask(false);
    if (beasts?.ringed) under(1);
    this.fenced(gl);
    if (this.fence.count) {
      gl.uniform3fv(begin(this.programs.fence).u_tone, [0.62, 0.84, 0.38]);
      gl.bindVertexArray(this.fence.vao);
      gl.drawArrays(gl.TRIANGLES, 0, this.fence.count);
    }
    gl.depthMask(true);
    gl.bindVertexArray(null);
    gl.activeTexture(gl.TEXTURE0);
    if (!this.still && (grown.length || beasts?.big || (going && this.map!.getZoom() > STANDING_ZOOM))) this.blow();
    else this.drew = 0;
    this.weigh(gl, began);
  }

  // Now and then waits for the picture to be done, to know how long one takes on this machine.
  private weigh(gl: GL, began: number) {
    const first = this.looked === undefined;
    if (!first && began - this.looked! <= LOOK_MS && this.took <= PLAINER_MS) return;
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
    const now = performance.now(), took = now - began;
    // The first one also makes the programs ready: it says nothing, and the next is looked at too.
    this.looked = first ? -LOOK_MS : now;
    if (first) return;
    const is = burden(took, this.took, this.rough);
    this.took = is === "fine" ? took : 0;
    if (is === "plainer") this.rough = true;
    if (is === "hopeless") this.stop();
  }

  // Draws nothing more. Not taken away at once: the map is in the middle of this layer.
  private stop() {
    this.idle = true;
    setTimeout(this.giveUp);
  }

  // Draw again in a moment for the wind, with less grass when this machine is slow at it.
  private blow() {
    const now = performance.now(), took = now - this.drew;
    if (this.drew && took < 1000) {
      if (took > WIND_MS + SLOW_MS) this.share = Math.max(this.share * 0.85, LEAST);
      // It may only have been busy.
      else if (took < WIND_MS + SLOW_MS / 2) this.share = Math.min(this.share * 1.01, 1);
      // Slow even so, and for a while: stand still.
      this.crawled = this.share === LEAST && took > WIND_MS + 3 * SLOW_MS ? this.crawled + 1 : 0;
      if (this.crawled >= CRAWLS) this.still = true;
    }
    this.drew = now;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.map?.triggerRepaint(), WIND_MS);
  }

  // Squares of grass in view and near enough to see a blade, nearest first.
  private near(eye: [number, number, number], sees: ReturnType<typeof seer>) {
    const out: { x: number; y: number; far: number }[] = [], { nx, ny, known } = this.sward!, cell = this.grid.cell_m;
    if (eye[2] - this.ground.at(eye[0], eye[1]) > REACH) return out;
    const k = Math.ceil(REACH / SIDE), ci = Math.floor(eye[0] / SIDE), cj = Math.floor(eye[1] / SIDE);
    for (let j = Math.max(cj - k, 0); j <= cj + k && j * SIDE < this.ground.height; j++)
      for (let i = Math.max(ci - k, 0); i <= ci + k && i * SIDE < this.ground.width; i++) {
        const x = i * SIDE, y = j * SIDE, z = this.ground.at(x + SIDE / 2, y + SIDE / 2);
        const far = Math.max(Math.hypot(x + SIDE / 2 - eye[0], y + SIDE / 2 - eye[1], z - eye[2]) - SIDE * 0.7, 0.5);
        if (far > REACH || !sees(x + SIDE / 2, y + SIDE / 2, z, SIDE)) continue;
        const any = [0, SIDE].some((a) => [0, SIDE].some((b) => known[Math.min(Math.floor((y + b) / cell), ny - 1) * nx + Math.min(Math.floor((x + a) / cell), nx - 1)]));
        if (any) out.push({ x, y, far });
      }
    return out.sort((a, b) => a.far - b.far);
  }

  // The boundary that holds the herd now, when it is another than last time.
  private fenced(gl: GL) {
    const g = this.held();
    if (g === this.fence.of) return;
    this.fence.of = g;
    const line = curtain((g?.coordinates ?? []).map((r) => r.map((p) => this.spot(p[0], p[1]))));
    this.fence.count = line.length / 3;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.fence.points);
    gl.bufferData(gl.ARRAY_BUFFER, line, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, null);
  }

  // A place on the map in metres east and south of the grid's corner.
  spot(lng: number, lat: number) {
    return { x: (webX(lng) - this.at[0]) / this.ground.per[0], y: (webY(lat) - this.at[1]) / this.ground.per[1] };
  }

  // A species' animals, in a shape.
  private herdOf(gl: GL, d: Drawn, rows: Float32Array) {
    if (!rows.length) return;
    gl.bindVertexArray(d.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.beasts.list);
    gl.bufferData(gl.ARRAY_BUFFER, rows, gl.STREAM_DRAW);
    for (const [at, size, from] of [[3, 4, 0], [4, 4, 4], [5, 2, 8], [6, 4, 10], [7, 3, 14], [8, 4, 17]] as const) each(gl, at, size, BEAST, from);
    gl.drawElementsInstanced(gl.TRIANGLES, d.count, gl.UNSIGNED_SHORT, 0, rows.length / BEAST);
  }

  // One square's trees, in a shape.
  private stand(gl: GL, d: Drawn, p: Plot) {
    gl.bindVertexArray(d.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.trees.list);
    each(gl, 3, 4, TREE, p.first * TREE);
    each(gl, 4, 3, TREE, p.first * TREE + 4);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.trees.leaves);
    each(gl, 5, 1, 1, p.first);
    gl.drawElementsInstanced(gl.TRIANGLES, d.count, gl.UNSIGNED_SHORT, 0, p.count);
  }
}

const PLOT_R = 57;
// What a tree's place in the picture is judged by, m.
const TALL = 16;

interface Drawn { vao: WebGLVertexArrayObject; count: number }

function buffer(gl: GL, data: Float32Array<ArrayBuffer> | Float32Array): WebGLBuffer {
  const b = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, b);
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
  return b;
}

function drawn(gl: GL, vertices: Float32Array, indices: Uint16Array, parts: [at: number, size: number, from: number][], stride: number): Drawn {
  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);
  buffer(gl, vertices);
  for (const [at, size, from] of parts) {
    gl.enableVertexAttribArray(at);
    gl.vertexAttribPointer(at, size, gl.FLOAT, false, stride * 4, from * 4);
  }
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
  gl.bindVertexArray(null);
  return { vao, count: indices.length };
}

// An attribute that is one a tree or a tuft, from the buffer bound now.
function each(gl: GL, at: number, size: number, stride: number, from: number) {
  gl.enableVertexAttribArray(at);
  gl.vertexAttribPointer(at, size, gl.FLOAT, false, stride * 4, from * 4);
  gl.vertexAttribDivisor(at, 1);
}

// The map leaves its own way of reading pixels set.
function plainPixels(gl: GL) {
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
}

function smooth(gl: GL, large: number, small = large) {
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, large);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, small);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
}
