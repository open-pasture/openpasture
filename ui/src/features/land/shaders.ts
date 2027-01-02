// The programs scene.ts runs on the graphics card. Places are metres east, south and up from the land
// grid's north-west corner; `u_m` takes them to the screen.

import { JOINTS } from "./beasts";

const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
`;

const COMMON = `
uniform mat4 u_m;
uniform vec3 u_eye;
uniform sampler2D u_heights;
uniform vec4 u_lattice;
const vec3 SUN = vec3(0.26, 0.69, 0.68);
const vec3 HAZE = vec3(0.79, 0.82, 0.80);

float random(float x) { return fract(sin(x * 12.9898) * 43758.5453); }
float random(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

// The ground as the map draws it: between the same heights, in the same way.
float ground(vec2 xy) {
  vec2 p = u_lattice.xy + xy * u_lattice.zw, f = fract(p);
  ivec2 c = ivec2(floor(p)), top = textureSize(u_heights, 0) - 1;
  float a = texelFetch(u_heights, clamp(c, ivec2(0), top), 0).r, b = texelFetch(u_heights, clamp(c + ivec2(1, 0), ivec2(0), top), 0).r;
  float d = texelFetch(u_heights, clamp(c + ivec2(0, 1), ivec2(0), top), 0).r, e = texelFetch(u_heights, clamp(c + ivec2(1, 1), ivec2(0), top), 0).r;
  return mix(mix(a, b, f.x), mix(d, e, f.x), f.y);
}
vec3 hazed(vec3 c, float far) { return mix(c, HAZE, 0.5 * (1.0 - exp(-far / 5000.0))); }
`;

// Height in metres, green share, and how much of the cell is known, of the grass at a place.
const SWARD = `
uniform sampler2D u_sward;
uniform vec2 u_size;
vec3 sward(vec2 xy) {
  vec4 s = texture(u_sward, xy / u_size);
  return s.b < 0.02 ? vec3(0.0) : vec3(s.r / s.b * 1.275, s.g / s.b, s.b);
}
`;

const at = ([x, z]: readonly [number, number]) => `vec2(${x.toFixed(3)}, ${z.toFixed(3)})`;
const light = (v: [number, number, number]) => `vec3(${v.map((x) => x.toFixed(3)).join(", ")})`;
export const shaders = (c: { soil: [number, number, number]; green: [number, number, number]; straw: [number, number, number] }) => ({
  tree: {
    vertex: `${HEAD}${COMMON}
layout(location = 0) in vec3 a_at;
layout(location = 1) in vec2 a_corner;
layout(location = 2) in vec3 a_sort; // size, a random number, 0 leaves 1 trunk 2 limb
layout(location = 3) in vec4 a_tree; // east, south, ground, height
layout(location = 4) in vec3 a_more; // crown radius, a random number, evergreen
layout(location = 5) in float a_leaf;
uniform vec3 u_right;
uniform vec3 u_up;
uniform float u_autumn;
uniform float u_time;
out vec2 v_uv;
out vec3 v_colour;
out float v_far;

void main() {
  float tall = a_tree.w, wide = a_more.x, seed = a_more.y, ever = a_more.z;
  float base = tall * mix(0.26, 0.08, ever) * (0.7 + 0.6 * random(seed * 7.1));
  float deep = (tall - base) * 0.5;
  vec3 foot = a_tree.xyz;
  float turn = seed * 6.2832, size = a_sort.x;
  mat2 spin = mat2(cos(turn), sin(turn), -sin(turn), cos(turn));
  vec3 p, normal;
  if (a_sort.z > 0.5) {
    // An evergreen's limbs are hidden in it.
    float thick = (0.05 + 0.014 * tall) * size * (a_sort.z > 1.5 ? 1.0 - ever : 1.0);
    if (a_sort.z < 1.5) p = foot + vec3(a_corner * thick, a_at.z * tall - 0.15 * step(a_at.z, 0.0));
    else p = foot + vec3(spin * a_at.xy * wide, base + deep * (1.0 + a_at.z)) + vec3(a_corner * thick, 0.0);
    normal = vec3(a_corner, 0.2);
    v_uv = vec2(-1.0);
    v_colour = vec3(0.36, 0.31, 0.26) * (0.8 + 0.4 * random(seed * 3.3));
  } else {
    float rnd = random(a_sort.y * 91.7 + seed * 37.3);
    vec3 at = a_at;
    // No two crowns alike; an evergreen's narrows to its top.
    at.xy *= 0.84 + 0.3 * rnd;
    float h = at.z * 0.5 + 0.5, round_ = sqrt(max(1.0 - at.z * at.z, 0.06));
    at.xy *= mix(1.0, (1.12 * (1.0 - h) + 0.1) / round_, ever);
    size *= mix(1.0, 1.15 - 0.6 * h, ever) * mix(wide, deep, 0.3);
    float way = rnd * 6.2832 + 0.05 * sin(u_time * 1.3 + foot.x * 0.05 + rnd * 9.0);
    vec2 q = mat2(cos(way), sin(way), -sin(way), cos(way)) * a_corner;
    vec3 out_ = (u_right * q.x + u_up * q.y) * size;
    p = foot + vec3(spin * at.xy * wide, base + deep * (1.0 + at.z)) + out_;
    normal = normalize(vec3(spin * at.xy, at.z * 0.9 + 0.15) + 0.7 * out_ / max(wide, 1.0));
    float leafed = step(a_sort.y * 0.998, a_leaf);
    v_uv = vec2((a_corner.x * 0.5 + 0.5 + (1.0 - leafed)) * 0.5, a_corner.y * 0.5 + 0.5);
    vec3 green = mix(vec3(0.17, 0.25, 0.09), vec3(0.34, 0.41, 0.15), random(seed * 5.7) * 0.75 + rnd * 0.25);
    vec3 turned = mix(vec3(0.55, 0.42, 0.12), vec3(0.52, 0.24, 0.1), random(seed * 9.1));
    green = mix(green, turned, u_autumn * (1.0 - a_leaf));
    green = mix(green, mix(vec3(0.11, 0.18, 0.09), vec3(0.2, 0.28, 0.13), random(seed * 5.7)), ever);
    v_colour = mix(vec3(0.42, 0.385, 0.34) * (0.72 + 0.5 * random(seed * 2.9)), green, leafed);
    // Darker inside and underneath.
    v_colour *= mix(0.55, 1.0, smoothstep(0.2, 1.0, length(a_at))) * mix(0.72, 1.05, h);
  }
  v_colour *= 0.62 + 0.78 * max(dot(normalize(normal), SUN) * 0.6 + 0.4, 0.0);
  v_far = distance(p, u_eye);
  gl_Position = u_m * vec4(p, 1.0);
}`,
    fragment: `${HEAD}${COMMON}
uniform sampler2D u_leaf;
in vec2 v_uv;
in vec3 v_colour;
in float v_far;
out vec4 colour;
void main() {
  vec3 c = v_colour;
  if (v_uv.x >= 0.0) {
    vec4 t = texture(u_leaf, v_uv);
    // Small on the screen the card averages leaf and gap: let as much through as up close.
    vec2 s = v_uv * vec2(textureSize(u_leaf, 0));
    float small = max(0.5 * log2(max(dot(dFdx(s), dFdx(s)), dot(dFdy(s), dFdy(s)))), 0.0);
    if (t.a * (1.0 + small * 0.3) < 0.45) discard;
    c *= 0.55 + 0.65 * t.r;
  }
  colour = vec4(hazed(c, v_far), 1.0);
}`,
  },
  // An animal. Its shape is a grown cow's, standing, head up; the joints bend it here.
  beast: {
    vertex: `${HEAD}${COMMON}
layout(location = 0) in vec3 a_at; // ahead, left, up
layout(location = 1) in vec3 a_normal;
layout(location = 2) in vec3 a_part; // which part, how far along it, what it is made of
layout(location = 3) in vec4 a_where; // east, south, heading, size
layout(location = 4) in vec4 a_pose; // stride, stepping, head down, a random number
layout(location = 5) in vec2 a_feet; // the ground at its fore and hind feet
layout(location = 6) in vec4 a_coat; // colour, and how the second one goes
layout(location = 7) in vec3 a_other;
layout(location = 8) in vec4 a_tone; // its collar's colour, ringed or not
uniform float u_time;
out vec3 v_at;
out vec3 v_normal;
out vec3 v_to;
flat out vec3 v_part;
out vec2 v_along; // how far along its part, and how much it faces the other legs
flat out vec4 v_coat;
flat out vec3 v_other;
flat out vec3 v_tone;
flat out float v_seed;

vec3 p, n;
// Round a joint, in the plane it walks in: more than nothing lifts what is ahead of the joint.
void bend(vec2 joint, float by) {
  float c = cos(by), s = sin(by);
  vec2 q = p.xz - joint;
  p.xz = joint + vec2(c * q.x - s * q.y, s * q.x + c * q.y);
  n.xz = vec2(c * n.x - s * n.z, s * n.x + c * n.z);
}
void main() {
  p = a_at;
  n = a_normal;
  int part = int(a_part.x + 0.5);
  float stepping = a_pose.y, seed = a_pose.w, slow = u_time + seed * 60.0;
  if (part == 1) {
    float along = a_part.y, down = a_pose.z;
    bend(${at(JOINTS.poll)}, (0.66 * down + 0.05 * sin(slow * 0.9)) * smoothstep(0.75, 1.0, along));
    bend(${at(JOINTS.neck)}, (-1.4 * down + 0.05 * sin(a_pose.x * 2.0) * stepping) * along);
    // A look about, and a tug at the grass.
    p.y += (0.16 * sin(slow * 0.31) * (1.0 - 0.6 * down) + 0.05 * down * sin(slow * 2.3)) * along * along;
  } else if (part >= 2 && part <= 5) {
    bool hind = part > 3;
    // Left hind, left fore, right hind, right fore.
    float turn = a_pose.x + 6.2832 * (hind ? (part == 4 ? 0.0 : 0.5) : (part == 2 ? 0.25 : 0.75));
    float lift = max(cos(turn), 0.0) * stepping, top = hind ? ${JOINTS.hind[1].toFixed(2)} : ${JOINTS.fore[1].toFixed(2)};
    float joint = hind ? ${JOINTS.hock.toFixed(2)} : ${JOINTS.knee.toFixed(2)};
    bend(vec2(hind ? -0.66 : 0.5, joint), -lift * (hind ? 0.7 : 1.0) * smoothstep(joint + 0.05, joint - 0.05, a_at.z));
    bend(hind ? ${at(JOINTS.hind)} : ${at(JOINTS.fore)}, (0.4 * sin(turn) * stepping + 0.12 * lift) * smoothstep(top + 0.2, top - 0.1, a_at.z));
  } else if (part == 6) {
    float swish = sin(slow * 2.1) * (0.15 + 0.35 * smoothstep(0.2, 0.9, sin(slow * 0.37)));
    p.y += swish * a_part.y * a_part.y * 0.6;
    p.z += abs(swish) * a_part.y * 0.12;
  }
  float size = a_where.w, c = cos(a_where.z), s = sin(a_where.z);
  vec3 at = vec3(c * p.x + s * p.y, s * p.x - c * p.y, p.z) * size;
  at.xy += a_where.xy;
  at.z += mix(a_feet.y, a_feet.x, p.x / 1.1 + 0.5);
  v_normal = vec3(c * n.x + s * n.y, s * n.x - c * n.y, n.z);
  v_at = a_at;
  v_part = vec3(a_part.xz, size);
  v_along = vec2(a_part.y, part >= 2 && part <= 5 ? max(-a_normal.y * sign(a_at.y), 0.0) * smoothstep(0.95, 0.6, a_at.z) : 0.0);
  v_coat = a_coat;
  v_other = a_other;
  v_tone = a_tone.rgb;
  v_seed = seed;
  v_to = u_eye - at;
  gl_Position = u_m * vec4(at, 1.0);
}`,
    fragment: `${HEAD}${COMMON}
uniform float u_wool;
in vec3 v_at;
in vec3 v_normal;
in vec3 v_to;
flat in vec3 v_part;
in vec2 v_along;
flat in vec4 v_coat;
flat in vec3 v_other;
flat in vec3 v_tone;
flat in float v_seed;
out vec4 colour;
float random3(vec3 p) { return fract(sin(dot(p, vec3(12.9898, 78.233, 37.719))) * 43758.5453); }
float noise(vec3 p) {
  vec3 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  vec2 o = vec2(0.0, 1.0);
  return mix(mix(mix(random3(i), random3(i + o.yxx), f.x), mix(random3(i + o.xyx), random3(i + o.yyx), f.x), f.y),
    mix(mix(random3(i + o.xxy), random3(i + o.yxy), f.x), mix(random3(i + o.xyy), random3(i + o.yyy), f.x), f.y), f.z);
}
void main() {
  int part = int(v_part.x + 0.5), made = int(v_part.y + 0.5), how = int(v_coat.a + 0.5);
  float far = length(v_to), close = 1.0 - smoothstep(12.0, 40.0, far);
  bool head = part == 1, leg = part >= 2 && part <= 5;
  vec3 c = v_coat.rgb, n = normalize(v_normal), own = vec3(v_seed * 31.0, v_seed * 17.0, v_seed * 53.0);
  float blotch = noise(v_at * vec3(2.3, 2.9, 2.3) + own) * 0.75 + noise(v_at * 6.0 + own) * 0.25;
  float face = head ? smoothstep(0.82, 0.9, v_along.x + (blotch - 0.5) * 0.12) : 0.0, second = 0.0;
  if (how == 1) second = max(face, max(leg ? smoothstep(0.42, 0.34, v_at.z) : smoothstep(0.72, 0.64, v_at.z + (blotch - 0.5) * 0.2), head ? smoothstep(0.1, 0.0, v_at.z - 0.92) : 0.0));
  else if (how == 2) second = smoothstep(0.5, 0.53, blotch);
  else if (how == 3) second = max(head ? smoothstep(0.85, 1.0, v_along.x) * 0.85 : 0.0, leg ? smoothstep(0.6, 0.25, v_at.z) * 0.85 : 0.0);
  else if (how == 4) second = part == 0 ? smoothstep(0.27, 0.25, abs(v_at.x + 0.05 + (blotch - 0.5) * 0.08)) : 0.0;
  else if (how == 5) second = face;
  c = mix(c, v_other, second);
  // No two quite alike, and hair that catches the light.
  c *= 0.86 + 0.28 * fract(v_seed * 7.7);
  float hair = noise(v_at * vec3(38.0, 60.0, 90.0)) * 0.6 + noise(v_at * vec3(9.0, 14.0, 12.0) + own) * 0.4;
  c *= 1.0 + (hair - 0.5) * mix(0.25, 0.55, close);
  if (u_wool > 0.5 && !leg && v_along.x < 0.9) {
    float tuft = noise(v_at * 13.0 + own) * 0.6 + noise(v_at * 29.0 + own) * 0.4;
    c *= 0.8 + 0.32 * tuft;
    n = normalize(n + 0.45 * (vec3(noise(v_at * 13.0 + 3.1), noise(v_at * 13.0 + 7.7), tuft) - 0.5));
  }
  float sheen = 0.1;
  if (made == 1) c = mix(vec3(0.1, 0.085, 0.085), vec3(0.5, 0.34, 0.3), smoothstep(0.25, 0.6, c.r)), sheen = 0.22;
  else if (made == 2) c = vec3(0.09, 0.08, 0.07);
  else if (made == 3) c = vec3(0.015), sheen = 1.2;
  else if (made == 4) c = v_tone * 0.9, sheen = 0.08;
  else if (made == 5) c = vec3(0.07, 0.075, 0.07), sheen = 0.3;
  else if (made == 6) c = how == 1 ? v_other : c * 0.7;
  else if (made == 7) c = vec3(0.42, 0.38, 0.31);
  vec3 to = normalize(v_to);
  float sun = max(dot(n, SUN), 0.0), sky = n.z * 0.5 + 0.5;
  // Darker under the belly and between the legs.
  float under = mix(0.62, 1.0, smoothstep(-0.9, 0.1, n.z)) * (1.0 - 0.5 * v_along.y);
  vec3 lit = c * (vec3(1.02, 0.97, 0.88) * sun * 1.05 + vec3(0.5, 0.56, 0.6) * sky * 0.85 + vec3(0.12, 0.13, 0.07)) * under;
  lit += sheen * (pow(max(dot(n, normalize(SUN + to)), 0.0), 22.0) * vec3(1.0, 0.96, 0.88) + 0.35 * sky * pow(1.0 - max(dot(n, to), 0.0), 3.0) * vec3(0.7, 0.8, 0.9));
  colour = vec4(hazed(lit, far), 1.0);
}`,
  },
  // What it keeps from the sun, on the ground; or, over the grass, the ring round one that matters now.
  under: {
    vertex: `${HEAD}${COMMON}${SWARD}
uniform float u_ring;
layout(location = 0) in vec2 a_at;
layout(location = 3) in vec4 a_where;
layout(location = 8) in vec4 a_tone;
out vec2 v_at;
flat out vec2 v_way;
flat out vec4 v_tone;
out float v_far;
void main() {
  vec2 xy = a_where.xy + a_at * 2.6 * a_where.w;
  v_at = a_at * 2.6;
  v_way = vec2(cos(a_where.z), sin(a_where.z));
  v_tone = a_tone;
  vec3 p = vec3(xy, ground(xy) + 0.07 + u_ring * sward(xy).x);
  v_far = distance(p, u_eye) / a_where.w;
  gl_Position = u_m * vec4(p, 1.0);
}`,
    fragment: `${HEAD}${COMMON}
uniform float u_pixel;
uniform float u_ring;
in vec2 v_at;
flat in vec2 v_way;
flat in vec4 v_tone;
in float v_far;
out vec4 colour;
float round_(vec2 at, vec2 size) { return length(vec2(dot(at, v_way), dot(at, vec2(-v_way.y, v_way.x))) / size); }
void main() {
  if (u_ring > 0.5) {
    float wide = max(0.05, v_far * u_pixel * 1.6);
    vec3 c = v_tone.a > 1.5 ? vec3(0.95, 0.95, 0.92) : v_tone.rgb; // RING.picked
    colour = vec4(c, 1.0) * min(v_tone.a, 1.0) * 0.95 * (1.0 - smoothstep(wide * 0.6, wide, abs(length(v_at) - 1.75)));
    return;
  }
  // From its feet, lightly, to where its back's falls.
  vec2 away = -SUN.xy / SUN.z * 0.95;
  float along = clamp(dot(v_at, away) / dot(away, away), 0.0, 1.0);
  float dark = mix(0.34, 0.55, along) * (1.0 - smoothstep(0.4, 1.0, round_(v_at - away * along, vec2(1.25, 0.55))));
  colour = vec4(vec3(0.015, 0.02, 0.01) * dark, dark);
}`,
  },
  // The boundary the collars hold: a curtain of light on the line, since there is no fence to see.
  fence: {
    vertex: `${HEAD}${COMMON}
layout(location = 0) in vec3 a_at; // east, south, 0 on the ground or 1 up
out float v_up;
out float v_far;
void main() {
  vec3 p = vec3(a_at.xy, ground(a_at.xy));
  v_far = distance(p, u_eye);
  p.z += a_at.z * 1.25 + 0.05;
  v_up = a_at.z;
  gl_Position = u_m * vec4(p, 1.0);
}`,
    fragment: `${HEAD}${COMMON}
uniform vec3 u_tone;
uniform float u_pixel;
in float v_up;
in float v_far;
out vec4 colour;
void main() {
  float edge = max(0.02, v_far * u_pixel * 1.4) / 1.25;
  float a = 0.3 * (1.0 - v_up) * (1.0 - v_up) + 0.05 + 0.6 * smoothstep(1.0 - 2.0 * edge, 1.0 - edge, v_up);
  // Right at the eye it would be a wall; from afar the map's own line on the ground says it.
  a *= smoothstep(3.0, 8.0, v_far) * (1.0 - smoothstep(250.0, 600.0, v_far));
  colour = vec4(u_tone, 1.0) * a;
}`,
  },
  // What a tree keeps from the sun, on the ground north of it.
  shade: {
    vertex: `${HEAD}${COMMON}
layout(location = 0) in vec2 a_at;
layout(location = 3) in vec4 a_tree;
layout(location = 4) in vec3 a_more;
layout(location = 5) in float a_leaf;
out vec2 v_at;
out float v_dark;
void main() {
  vec2 away = -SUN.xy / SUN.z * a_tree.w * 0.55, along = normalize(away), across = vec2(-along.y, along.x);
  float long_ = a_more.x * 1.1 + length(away) * 0.55;
  vec2 xy = a_tree.xy + away * 0.8 + along * a_at.x * long_ + across * a_at.y * a_more.x * 1.1;
  v_at = a_at;
  v_dark = mix(0.2, 0.42, a_leaf);
  gl_Position = u_m * vec4(xy, ground(xy) + 0.06, 1.0);
}`,
    fragment: `${HEAD}
in vec2 v_at;
in float v_dark;
out vec4 colour;
void main() { colour = vec4(0.02, 0.03, 0.01, 1.0) * v_dark * (1.0 - smoothstep(0.35, 1.0, length(v_at))); }`,
  },
  // The ground between the blades: the photo is a blur this close.
  litter: {
    vertex: `${HEAD}${COMMON}${SWARD}
layout(location = 0) in vec2 a_at;
uniform vec2 u_patch;
uniform float u_side;
out vec2 v_xy;
out vec3 v_sward;
out float v_far;
void main() {
  vec2 xy = u_patch + a_at * u_side;
  // Over the map's own ground, which is a little coarser the farther off.
  vec3 p = vec3(xy, ground(xy));
  p.z += 0.02 + 0.003 * distance(p, u_eye);
  v_xy = xy;
  v_sward = sward(xy);
  v_far = distance(p, u_eye);
  gl_Position = u_m * vec4(p, 1.0);
}`,
    fragment: `${HEAD}${COMMON}
uniform float u_reach;
in vec2 v_xy;
in vec3 v_sward;
in float v_far;
out vec4 colour;
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(random(i), random(i + vec2(1, 0)), f.x), mix(random(i + vec2(0, 1)), random(i + vec2(1, 1)), f.x), f.y);
}
void main() {
  vec2 near = mod(v_xy, 512.0);
  float n = noise(near * 2.3) * 0.5 + noise(near * 11.0) * 0.3 + noise(near * 47.0) * 0.2;
  float cover = 1.0 - exp(-v_sward.x / 0.06);
  vec3 c = mix(${light(c.soil)} * 0.8, mix(${light(c.straw)}, ${light(c.green)}, v_sward.y) * 0.62, clamp(cover * (0.5 + n), 0.0, 1.0)) * (0.62 + 0.6 * n);
  float a = 0.9 * smoothstep(0.35, 0.75, v_sward.z) * (1.0 - smoothstep(u_reach * 0.3, u_reach, v_far));
  colour = vec4(c, 1.0) * a;
}`,
  },
  grass: {
    vertex: `${HEAD}${COMMON}${SWARD}
layout(location = 0) in vec3 a_at; // side, how far up, which blade of the tuft
layout(location = 1) in vec4 a_tuft; // place in the patch, two random numbers
layout(location = 2) in float a_turn; // its turn: a thinner patch draws the first ones
uniform vec2 u_patch;
uniform float u_side;
uniform float u_part; // of the tufts, this share is drawn
uniform float u_reach;
uniform float u_pixel; // width of a pixel one metre away
uniform float u_time;
out vec3 v_colour;
void main() {
  vec2 xy = u_patch + a_tuft.xy * u_side;
  vec3 s = sward(xy);
  float blade = a_tuft.z * 61.0 + a_at.z * 7.3, r1 = random(blade), r2 = random(blade + 3.1), r3 = random(blade + 5.7);
  vec3 foot = vec3(xy, 0.0);
  float around = r1 * 6.2832;
  vec2 lean = vec2(cos(around), sin(around));
  // Tufts are not all as high, nor the ground as full.
  float patchy = 0.75 + 0.5 * random(floor(xy * 1.7));
  float tall = s.x * (0.5 + 0.9 * r2) * patchy;
  foot.xy += lean * (0.02 + 0.05 * r3) * (1.0 + 0.6 / sqrt(u_part) - 0.6);
  foot.z = ground(foot.xy);
  float far = distance(foot, u_eye);
  // The last ones drawn, and the far edge, shrink away instead of winking out.
  tall *= smoothstep(0.0, 0.25, 1.0 - a_turn / u_part) * (1.0 - smoothstep(u_reach * 0.55, u_reach, far)) * smoothstep(0.35, 0.65, s.z + 0.3 * (r3 - 0.5));
  float green = step(r1 * 0.37 + random(blade + 9.4) * 0.63, s.y * 1.02 - 0.01);
  float bend = mix(0.75, 0.4, green) * (0.35 + r3), up = a_at.y;
  float wind = (sin(u_time * 1.7 + xy.x * 0.35 + xy.y * 0.21) + 0.5 * sin(u_time * 3.1 + xy.x * 0.9 + r1 * 4.0)) * 0.06;
  vec3 p = foot + vec3((lean * bend + vec2(wind, wind * 0.4)) * up * up * tall, tall * up * (1.0 - 0.3 * bend * up));
  vec3 look = normalize(p - u_eye), wide = normalize(cross(look, vec3(lean * bend * up, 1.0)) + vec3(1e-5, 0.0, 0.0));
  float width = max((0.0025 + 0.002 * r2) * (1.0 + 1.3 / sqrt(u_part) - 1.3), far * u_pixel * 0.55);
  p += wide * a_at.x * width * (1.0 - up * up * 0.9);
  vec3 alive = mix(${light(c.green)} * 0.75, vec3(0.5, 0.6, 0.25), r3), dead = mix(${light(c.straw)} * 0.72, vec3(0.86, 0.77, 0.55), r3);
  v_colour = mix(dead, alive, green) * mix(0.45, 1.12, up) * (0.85 + 0.25 * dot(normalize(vec3(lean, 1.0)), SUN));
  v_colour = hazed(v_colour, far);
  gl_Position = tall < 0.004 ? vec4(2.0, 2.0, 2.0, 1.0) : u_m * vec4(p, 1.0);
}`,
    fragment: `${HEAD}
in vec3 v_colour;
out vec4 colour;
void main() { colour = vec4(v_colour, 1.0); }`,
  },
});
