// 2D quads (in normalized device coordinates, from the 320×256 canvas), model triangles and
// sprites, colour multiplied by the texel as POLY_FT4 does (1.0 = 0x80).

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec3f,
    /// View z of the pixel (models only).
    @location(2) depth: f32,
    /// Models only: where the pixel is in its polygon (`map_key` in render.rs), the model's
    /// `Sort::code`, the polygon's corner count and its corners as PS1 screen x, y times view z,
    /// and view z.
    @location(3) st: vec2f,
    @location(4) @interpolate(flat) sort: u32,
    @location(5) @interpolate(flat) count: u32,
    @location(6) @interpolate(flat) q0: vec3f,
    @location(7) @interpolate(flat) q1: vec3f,
    @location(8) @interpolate(flat) q2: vec3f,
    @location(9) @interpolate(flat) q3: vec3f,
}

@vertex
fn vs(@location(0) position: vec2f, @location(1) uv: vec2f, @location(2) color: vec3f) -> Varyings {
    var out: Varyings;
    out.position = vec4f(position, 0.0, 1.0);
    out.uv = uv;
    out.color = color;
    return out;
}

/// A sprite's corner, already in clip space.
@vertex
fn vs_sprite(@location(0) position: vec4f, @location(1) uv: vec2f, @location(2) color: vec3f) -> Varyings {
    var out: Varyings;
    out.position = position;
    out.uv = uv;
    out.color = color;
    return out;
}

/// Part-to-clip matrices of the frame's models.
@group(1) @binding(0) var<storage, read> parts: array<mat4x4f>;
/// How far each scrolling image has moved under the polygons, as a share of it; 0 — none.
@group(1) @binding(1) var<storage, read> scrolls: array<vec2f>;
/// `Sort::code` of each part.
@group(1) @binding(2) var<storage, read> sorts: array<u32>;

/// `screen` — PS1 screen pixels per unit of normalized device coordinates; the rest — `Division`.
struct Ot {
    screen: vec2f,
    divide_otz: i32,
    divide_size: i32,
}

@group(1) @binding(3) var<uniform> ot: Ot;

/// `first_part` (the instance index) — where the model's matrices start.
@vertex
fn vs_model(
    @location(0) position: vec3f,
    @location(1) uv: vec2f,
    @location(2) color: vec3f,
    @location(3) part: u32,
    @location(4) scroll: u32,
    @location(5) corner0: vec3f,
    @location(6) corner1: vec3f,
    @location(7) corner2: vec3f,
    @location(8) corner3: vec3f,
    @location(9) st: vec2f,
    @location(10) count: u32,
    @builtin(instance_index) first_part: u32,
) -> Varyings {
    var out: Varyings;
    let matrix = parts[first_part + part];
    out.position = matrix * vec4f(position, 1.0);
    out.uv = uv + scrolls[scroll];
    out.color = color;
    // Clip w is view z (`projection` in render.rs).
    out.depth = out.position.w;
    out.st = st;
    out.sort = sorts[first_part + part];
    out.count = count;
    out.q0 = screen_times_z(matrix * vec4f(corner0, 1.0));
    out.q1 = screen_times_z(matrix * vec4f(corner1, 1.0));
    out.q2 = screen_times_z(matrix * vec4f(corner2, 1.0));
    out.q3 = screen_times_z(matrix * vec4f(corner3, 1.0));
    return out;
}

fn screen_times_z(clip: vec4f) -> vec3f {
    return vec3f(clip.xy * ot.screen, clip.w);
}

override SORT_MAP: u32;
override SORT_NEAR_MAP: u32;
override SORT_BODY: u32;
override SORT_ZMAX: u32;
override NO_MAP: f32;
override NEAR_MAP_TAGS: i32;
override DIVISIONS: u32;

fn sz(q: vec3f) -> i32 {
    return i32(floor(q.z));
}

/// render.rs's `map_key` of the pixel's polygon, `NO_MAP` if not the map's.
fn map_key(in: Varyings) -> f32 {
    var p = array<vec3f, 4>(in.q0, in.q1, in.q2, in.q3);
    if in.sort == SORT_MAP {
        return f32(max(sz(p[0]), max(sz(p[1]), sz(p[2]))) >> 4u);
    }
    if in.sort != SORT_NEAR_MAP {
        return NO_MAP;
    }
    let sum = sz(p[0]) + sz(p[1]) + sz(p[2]);
    var otz = (sum * 0x155) >> 12u;
    if in.count == 4u {
        otz = ((sum + sz(p[3])) * 0x100) >> 12u;
    }
    if otz >= ot.divide_otz {
        return f32((otz >> 2u) + NEAR_MAP_TAGS);
    }
    var st = in.st;
    for (var level = 0u; level < DIVISIONS; level++) {
        var lo = vec2f(1e30);
        var hi = vec2f(-1e30);
        for (var c = 0u; c < in.count; c++) {
            let s = floor(p[c].xy / p[c].z);
            lo = min(lo, s);
            hi = max(hi, s);
        }
        let size = vec2i(hi - lo);
        if (size.x < ot.divide_size) && (size.y < ot.divide_size) {
            break;
        }
        if in.count == 4u {
            let grid = array<vec3f, 9>(
                p[0], (p[0] + p[1]) / 2.0, p[1],
                (p[0] + p[2]) / 2.0, (p[0] + p[3]) / 2.0, (p[1] + p[3]) / 2.0,
                p[2], (p[2] + p[3]) / 2.0, p[3],
            );
            let at = vec2u(st >= vec2f(0.5));
            let k = at.x + 3u * at.y;
            p = array<vec3f, 4>(grid[k], grid[k + 1u], grid[k + 3u], grid[k + 4u]);
            st = st * 2.0 - vec2f(at);
        } else {
            let m01 = (p[0] + p[1]) / 2.0;
            let m02 = (p[0] + p[2]) / 2.0;
            let m12 = (p[1] + p[2]) / 2.0;
            let rest = 2.0 - 2.0 * (st.x + st.y);
            if st.x >= 0.5 {
                p = array<vec3f, 4>(m12, m01, p[1], p[1]);
                st = vec2f(rest, 2.0 * st.x - 1.0);
            } else if st.y >= 0.5 {
                p = array<vec3f, 4>(m12, p[2], m02, m02);
                st = vec2f(2.0 * st.y - 1.0, rest);
            } else if st.x + st.y <= 0.5 {
                p = array<vec3f, 4>(p[0], m01, m02, m02);
                st = st * 2.0;
            } else {
                p = array<vec3f, 4>(m12, m01, m02, m02);
                st = vec2f(1.0) - 2.0 * st.yx;
            }
        }
    }
    return f32((sz(p[in.count - 1u]) >> 4u) + NEAR_MAP_TAGS);
}

// GTE depth cue as the original sets it: IR0 = (DQB + DQA · H · 2^16 / z) / 2^12, clamped to
// 0..0x1000; `dpcs` moves the colour that far towards the fog colour, black. None nearer than
// 12922, all from 19558.
const DQA: f32 = -32500.0;
const DQB: f32 = 49447648.0;
const H: f32 = 300.0;

fn shade(texel: vec4f, in: Varyings) -> vec4f {
    return vec4f(texel.rgb * in.color, 1.0);
}

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

/// Sprites sample as models do (`crisp`), 2D quads nearest as the PS1.
override CRISP: bool = false;

/// Texels square where larger than a screen pixel, their seams blending over one pixel; trilinear
/// where smaller (`filtering` is linear).
fn crisp(uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(image));
    let texels = uv * size;
    let footprint = clamp(fwidth(texels), vec2f(1e-5), vec2f(1.0));
    let corner = texels - 0.5 * footprint;
    let seam = smoothstep(1.0 - footprint, vec2f(1.0), fract(corner));
    let at = (floor(corner) + 0.5 + seam) / size;
    return textureSampleGrad(image, filtering, at, dpdx(uv), dpdy(uv));
}

fn texel_at(uv: vec2f) -> vec4f {
    if CRISP {
        return crisp(uv);
    }
    return textureSample(image, filtering, uv);
}

// Texel alpha: 0 — transparent (colour 0x0000), 0x80 — STP bit set, 0xff — opaque.
const STP_BELOW: f32 = 0.25;
const OPAQUE_FROM: f32 = 0.75;

/// Every drawn texel of an opaque quad.
@fragment
fn fs_all(in: Varyings) -> @location(0) vec4f {
    let texel = texel_at(in.uv);
    if texel.a < STP_BELOW {
        discard;
    }
    return shade(texel, in);
}

/// Texels of a semi-transparent quad drawn without blending: those without STP.
@fragment
fn fs_solid(in: Varyings) -> @location(0) vec4f {
    let texel = texel_at(in.uv);
    if texel.a < OPAQUE_FROM {
        discard;
    }
    return shade(texel, in);
}

/// The share of F in the blend of STP texels: B / 2 + F / 2 and B + F / 4 blend by it, the others
/// ignore it.
override STP_ALPHA: f32 = 1.0;

/// Texels of a semi-transparent quad that blend: those with STP.
@fragment
fn fs_stp(in: Varyings) -> @location(0) vec4f {
    let texel = texel_at(in.uv);
    if (texel.a < STP_BELOW) || (texel.a >= OPAQUE_FROM) {
        discard;
    }
    return vec4f(shade(texel, in).rgb, STP_ALPHA);
}

fn fogged(texel: vec4f, in: Varyings) -> vec4f {
    let cue = clamp((DQB + DQA * H * 65536.0 / in.depth) / 16777216.0, 0.0, 1.0);
    return vec4f(shade(texel, in).rgb * (1.0 - cue), STP_ALPHA);
}

struct Opaque {
    @location(0) color: vec4f,
    /// `map_key`.
    @location(1) key: f32,
    /// The pixel's depth, for `fs_body`.
    @location(2) depth: f32,
}

/// Model texels, `crisp`, fogged; `fs_model_*` pick them as `fs_*`.
@fragment
fn fs_model_all(in: Varyings) -> Opaque {
    let texel = crisp(in.uv);
    if texel.a < STP_BELOW {
        discard;
    }
    return Opaque(fogged(texel, in), map_key(in), in.position.z);
}

// `texture_2d` without MSAA (render.rs's `samples`), where `textureLoad`'s sample is level 0.
@group(2) @binding(0) var map_keys: texture_multisampled_2d<f32>;
@group(2) @binding(1) var map_depths: texture_multisampled_2d<f32>;

/// render.rs's `over_map`: the OT tag of the pixel's body polygon is below the map's.
fn over_map(in: Varyings, map: f32) -> bool {
    let sz = vec3i(sz(in.q0), sz(in.q1), sz(in.q2));
    var key = max(sz.x, max(sz.y, sz.z)) >> 4u;
    if (in.sort & SORT_ZMAX) == 0u {
        let sum = sz.x + sz.y + sz.z;
        key = ((sum >> 2u) + (sum >> 4u)) >> 4u;
    }
    return key - i32((in.sort & ~SORT_ZMAX) - SORT_BODY) < i32(map);
}

struct Body {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

/// How much nearer than the map, at most, a body over it lies: a share of the map's depth
/// (reversed, larger — nearer).
const OVER_MAP_LIFT: f32 = 1.0 / 1024.0;

/// A body's opaque texels as `fs_model_all`, per sample: over a map polygon by `over_map` alone,
/// then just nearer than it, so that what follows meets them in depth, yet growing with their own
/// depth, so that bodies keep their order among themselves; elsewhere by depth.
@fragment
fn fs_body(in: Varyings, @builtin(sample_index) sample: u32) -> Body {
    let texel = crisp(in.uv);
    if texel.a < STP_BELOW {
        discard;
    }
    let at = vec2i(in.position.xy);
    let map = textureLoad(map_keys, at, i32(sample)).r;
    var depth = in.position.z;
    if map != NO_MAP {
        if !over_map(in, map) {
            discard;
        }
        let under = textureLoad(map_depths, at, i32(sample)).r;
        depth = max(depth, under * (1.0 + OVER_MAP_LIFT * depth / (depth + under)));
    }
    return Body(fogged(texel, in), depth);
}

@fragment
fn fs_model_solid(in: Varyings) -> @location(0) vec4f {
    let texel = crisp(in.uv);
    if texel.a < OPAQUE_FROM {
        discard;
    }
    return fogged(texel, in);
}

@fragment
fn fs_model_stp(in: Varyings) -> @location(0) vec4f {
    let texel = crisp(in.uv);
    if (texel.a < STP_BELOW) || (texel.a >= OPAQUE_FROM) {
        discard;
    }
    return fogged(texel, in);
}
