// The programs scene.ts runs on the graphics card. Places are metres east, south and up from the land
// grid's north-west corner; `u_m` takes them to the screen.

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
