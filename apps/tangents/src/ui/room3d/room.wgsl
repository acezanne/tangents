// The piano room (an open floor in dark space, no walls): glowing wireframe lines (instanced quads, expanded on the screen, a thin core
// and a soft halo), lit solids (keys, brass, wax; the case's occluders in the room's own colour),
// the candle flames (a pixel-cell flame in the manner of warped golf's candelabra, and a halo),
// then the composite over the app with the security camera's lens (a barrel, a vignette) and a
// little grain.

struct U {
    view_proj: mat4x4<f32>,
    // xyz: the eye; w: time, s
    eye: vec4<f32>,
    // rgb: the lines' ink (linear); w: a dark room (1/0)
    ink: vec4<f32>,
    // rgb: the room's colour (linear); w: the target is sRGB (1/0)
    bg: vec4<f32>,
    // xyz: a wick's tip; w: its light now
    flame0: vec4<f32>,
    flame1: vec4<f32>,
    // rgb: the candles' light colour (linear); w: the flames' height
    flame_col: vec4<f32>,
    // xy: the target's size, pixels; z: the barrel; w: the lens (0 … 1)
    view: vec4<f32>,
    // x: warmth (0 … 1); y: brightness (0 … 1); z: pixels per point; w: the composite's x
    look: vec4<f32>,
    // x: the composite's y; y: the grain (1/0)
    extra: vec4<f32>,
    // x: the lines glow (added light; 0: ink over the room); y: the candles drawn (1/0);
    // z: where the floor's fade begins, as a share of the old walls' distance (the floor pad);
    // w: the piano model (0 the sketch, 1 the mahogany upright as lines, 2 as real)
    opts: vec4<f32>,
    // The floor's fade: the old walls' half width and half depth, the room's middle (z), and how
    // long the fade is, in the same measure (see `scene::floor_fade_of`).
    floor: vec4<f32>,
    // rgb: the real model's wood (linear); w: its gloss (0 satin … 1 mirror)
    wood: vec4<f32>,
    // The keys' dips (0 … 1): 88 keys, then the three pedals.
    dips: array<vec4<f32>, 23>,
};

@group(0) @binding(0) var<uniform> u: U;

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

fn encode(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn decode(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn tone(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn dip(k: i32) -> f32 {
    let v = u.dips[k / 4];
    let i = k % 4;
    if (i == 0) { return v.x; }
    if (i == 1) { return v.y; }
    if (i == 2) { return v.z; }
    return v.w;
}

// The light the candles give at `p` (their colour times their falloff), without direction.
fn candle_light(p: vec3<f32>) -> vec3<f32> {
    let a = u.flame0.xyz + vec3<f32>(0.0, 0.035, 0.0) - p;
    let b = u.flame1.xyz + vec3<f32>(0.0, 0.035, 0.0) - p;
    let fa = u.flame0.w / (1.0 + dot(a, a) * 2.2);
    let fb = u.flame1.w / (1.0 + dot(b, b) * 2.2);
    return u.flame_col.rgb * (fa + fb);
}

// How much of the floor shows at `p` (as `scene::floor_fade_of`).
fn floor_fade(p: vec3<f32>) -> f32 {
    let across = max(abs(p.x) / u.floor.x - u.opts.z, 0.0);
    let along = max(abs(p.z - u.floor.z) / u.floor.y - u.opts.z, 0.0);
    return 1.0 - smoothstep(0.0, max(u.floor.w, 1e-4), length(vec2<f32>(across, along)));
}

// Whether any of the floor line `a` … `b` shows: its ends, or its point nearest the room's
// middle (in the room's proportions).
fn floor_shows(a: vec3<f32>, b: vec3<f32>) -> bool {
    let s = vec2<f32>(u.floor.x, u.floor.y);
    let pa = vec2<f32>(a.x, a.z - u.floor.z) / s;
    let pb = vec2<f32>(b.x, b.z - u.floor.z) / s;
    let ab = pb - pa;
    let t = clamp(-dot(pa, ab) / max(dot(ab, ab), 1e-8), 0.0, 1.0);
    let m = mix(a, b, t);
    return floor_fade(a) > 0.0 || floor_fade(b) > 0.0 || floor_fade(m) > 0.0;
}

// The real model is shown (the mahogany upright as lit solids).
fn real() -> bool {
    return u.opts.w > 1.5;
}

// How much the upright's case darkens the floor at `p` (x, z), 0 … 1: close under its body and
// its toe blocks (as `upright::FOOTPRINT`'s parts).
fn contact(p: vec2<f32>) -> f32 {
    let body = abs(p - vec2<f32>(0.0, -0.1625)) - vec2<f32>(0.755, 0.1825);
    let toe = abs(vec2<f32>(abs(p.x), p.y) - vec2<f32>(0.695, 0.15)) - vec2<f32>(0.06, 0.17);
    let d_body = length(max(body, vec2<f32>(0.0))) + min(max(body.x, body.y), 0.0);
    let d_toe = length(max(toe, vec2<f32>(0.0))) + min(max(toe.x, toe.y), 0.0);
    let d = min(d_body, d_toe);
    return 1.0 - smoothstep(-0.03, 0.14, d);
}

// The warm pool each candle leaves on the floor round its foot (0 … about 1).
fn floor_pool(p: vec3<f32>) -> f32 {
    let a = p.xz - u.flame0.xz;
    let b = p.xz - u.flame1.xz;
    return u.flame0.w * exp(-dot(a, a) / 0.28) + u.flame1.w * exp(-dot(b, b) / 0.28);
}

// ---- the lines --------------------------------------------------------------------------------

struct LIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) strength: f32,
};

struct LOut {
    @builtin(position) clip: vec4<f32>,
    // x: across the line, pixels from its middle; y: past its end, pixels (0 along it)
    @location(0) @interpolate(linear) at: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) @interpolate(flat) strength: f32,
    @location(3) @interpolate(flat) len: f32,
};

const NEAR_W: f32 = 0.031;

@vertex
fn vs_line(l: LIn, @builtin(vertex_index) vi: u32) -> LOut {
    var o: LOut;
    var ca = u.view_proj * vec4<f32>(l.a, 1.0);
    var cb = u.view_proj * vec4<f32>(l.b, 1.0);
    var wa = l.a;
    var wb = l.b;
    // Clipped at the near plane (a line running past the eye); a floor line wholly past the
    // fade is left out.
    let on_floor = max(l.a.y, l.b.y) < 0.01;
    if ((ca.w < NEAR_W && cb.w < NEAR_W) || (on_floor && !floor_shows(l.a, l.b))) {
        o.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        return o;
    }
    if (ca.w < NEAR_W) {
        let t = (NEAR_W - ca.w) / (cb.w - ca.w);
        ca = mix(ca, cb, t);
        wa = mix(wa, wb, t);
    } else if (cb.w < NEAR_W) {
        let t = (NEAR_W - cb.w) / (ca.w - cb.w);
        cb = mix(cb, ca, t);
        wb = mix(wb, wa, t);
    }
    let half_size = u.view.xy * 0.5;
    let sa = ca.xy / ca.w * half_size;
    let sb = cb.xy / cb.w * half_size;
    var d = sb - sa;
    let len = length(d);
    if (len < 1e-4) {
        d = vec2<f32>(1.0, 0.0);
    } else {
        d = d / len;
    }
    let n = vec2<f32>(-d.y, d.x);
    let px = u.look.z;
    // The halo's reach (the core is thin inside it).
    let reach = 5.0 * px;
    // Corners: (end, side), two triangles.
    var ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    var sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    let e = ends[vi];
    let s = sides[vi];
    let base = select(sa, sb, e > 0.5);
    let c = select(ca, cb, e > 0.5);
    let along = select(-1.0, 1.0, e > 0.5);
    let p = base + n * s * reach + d * along * reach;
    // A hair toward the eye, so lines on a face are not lost in it.
    let z = c.z - 0.00002 * c.w;
    o.clip = vec4<f32>(p / half_size * c.w, z, c.w);
    o.at = vec2<f32>(s * reach, select(-reach, len + reach, e > 0.5));
    o.len = len;
    o.world = select(wa, wb, e > 0.5);
    o.strength = l.strength;
    return o;
}

@fragment
fn fs_line(i: LOut) -> @location(0) vec4<f32> {
    let px = u.look.z;
    let across = abs(i.at.x);
    // Past the ends the distance grows from the cap (the quad reaches past each end).
    let past = max(max(-i.at.y, i.at.y - i.len), 0.0);
    let dist = length(vec2<f32>(across, past));
    // A fine core (a hair over half a point across) and a tight halo.
    let core_w = 0.22 * px;
    let core = 1.0 - smoothstep(core_w - 0.5, core_w + 0.5, dist);
    let sigma = 1.4 * px;
    let halo = exp(-(dist * dist) / (sigma * sigma));
    // The floor fades out past where the walls stood, and is warmer and brighter round the
    // candles' feet.
    var st = i.strength * floor_fade(i.world);
    var warm = candle_light(i.world);
    if (i.world.y < 0.01) {
        if (real()) {
            st = st * (1.0 - 0.8 * contact(i.world.xz));
        }
        let pool = floor_pool(i.world);
        st = st * (1.0 + 2.2 * pool);
        warm = warm + u.flame_col.rgb * pool * 0.6;
    }
    if (u.opts.x > 0.5) {
        // Glowing: added light, the ink warmed near the candles.
        let ink = u.ink.rgb * (0.8 + 0.25 * u.look.y) + warm * 0.9;
        let c = ink * (core * 1.05 + halo * 0.17) * st;
        return vec4<f32>(encode(min(c, vec3<f32>(1.0))), 0.0);
    }
    // Inked: the lines' colour over the room, a faint glow round it.
    let ink = u.ink.rgb + warm * 0.15;
    let a = sat((core * 1.05 + halo * 0.10) * st * 1.25);
    return vec4<f32>(encode(ink) * a, a);
}

// ---- the solids -------------------------------------------------------------------------------

struct SIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) mat: f32,
    @location(3) key: f32,
};

struct SOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) mat: f32,
};

// `p` turned by `a` about the axis along x through (y, z) = `pivot`.
fn tilt(p: vec3<f32>, pivot: vec2<f32>, a: f32) -> vec3<f32> {
    let q = p.yz - pivot;
    let c = cos(a);
    let s = sin(a);
    // Down at the front: the front (+z) end falls.
    let r = vec2<f32>(q.x * c - q.y * s, q.x * s + q.y * c);
    return vec3<f32>(p.x, r + pivot);
}

fn tilt_n(n: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(n.x, n.y * c - n.z * s, n.y * s + n.z * c);
}

@vertex
fn vs_solid(v: SIn) -> SOut {
    var o: SOut;
    var p = v.pos;
    var n = v.normal;
    let k = i32(round(v.key));
    if (k >= 0 && k < 88) {
        let a = dip(k) * 0.018;
        p = tilt(p, vec2<f32>(0.72, -0.38), a);
        n = tilt_n(n, a);
    } else if (k >= 88) {
        let a = dip(k) * 0.14;
        p = tilt(p, vec2<f32>(0.06, 0.0), a);
        n = tilt_n(n, a);
    } else if (k == -2) {
        // The candlesticks stand where their flames are.
        p = p + vec3<f32>(u.flame0.x, 0.0, u.flame0.z);
    } else if (k == -3) {
        p = p + vec3<f32>(u.flame1.x, 0.0, u.flame1.z);
    }
    o.world = p;
    o.normal = n;
    o.mat = v.mat;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    return o;
}

fn light_from(f: vec4<f32>, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, shine: f32) -> vec2<f32> {
    let to = f.xyz + vec3<f32>(0.0, 0.035, 0.0) - p;
    let d2 = dot(to, to);
    let l = to * inverseSqrt(max(d2, 1e-6));
    let att = f.w / (1.0 + d2 * 2.2);
    // Wrapped a little round: the candles stand low on the floor, and the keys' tops still
    // catch some of their glow.
    let diff = sat((dot(n, l) + 0.55) / 1.55) * att;
    let h = normalize(l + v);
    let spec = pow(max(dot(n, h), 0.0), shine) * att * (shine + 2.0) / 8.0;
    return vec2<f32>(diff, spec);
}

// Smooth value noise, 0 … 1.
fn vnoise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let a = mix(hash(i), hash(i + vec3<f32>(1.0, 0.0, 0.0)), w.x);
    let b = mix(hash(i + vec3<f32>(0.0, 1.0, 0.0)), hash(i + vec3<f32>(1.0, 1.0, 0.0)), w.x);
    let c = mix(hash(i + vec3<f32>(0.0, 0.0, 1.0)), hash(i + vec3<f32>(1.0, 0.0, 1.0)), w.x);
    let d = mix(hash(i + vec3<f32>(0.0, 1.0, 1.0)), hash(i + vec3<f32>(1.0, 1.0, 1.0)), w.x);
    return mix(mix(a, b, w.y), mix(c, d, w.y), w.z);
}

// The mahogany at `p` (its grain along x, y or z for materials 6, 7, 8): the wood's colour with
// darker streaks along the board, a fine pore texture and a broad figure; the satin end (low
// gloss) shows the grain more.
fn mahogany(p: vec3<f32>, m: i32) -> vec3<f32> {
    var q = p;
    if (m == 7) {
        q = vec3<f32>(p.y, p.x, p.z);
    } else if (m == 8) {
        q = vec3<f32>(p.z, p.x, p.y);
    }
    let wobble = 2.5 * vnoise(q * vec3<f32>(3.0, 6.0, 6.0));
    let streak = vnoise(vec3<f32>(q.x * 1.6, q.y * 70.0 + wobble, q.z * 70.0 + wobble));
    let fine = vnoise(vec3<f32>(q.x * 7.0, q.y * 450.0, q.z * 450.0));
    let figure = vnoise(vec3<f32>(q.x * 0.9, q.y * 11.0, q.z * 11.0));
    let open = 1.0 - u.wood.w;
    let dark = smoothstep(0.45, 0.9, streak) * 0.42 + fine * (0.08 + 0.2 * open) + figure * 0.16;
    return u.wood.rgb * (1.0 - dark * 0.75);
}

// What a polished surface mirrors along `r` (no room to reflect: the dark above, a soft band of
// the glowing floor's far edge at the horizon, the candles' warmth below), blurred for `g` low.
fn env(r: vec3<f32>, g: f32) -> vec3<f32> {
    let dark = u.ink.w;
    let sky = u.bg.rgb * mix(0.6, 0.8, dark) + vec3<f32>(0.012, 0.012, 0.016);
    let w = mix(0.35, 0.06, g);
    let band = exp(-pow((r.y + 0.04) / w, 2.0)) * sqrt(0.06 / w);
    let horizon = u.ink.rgb * band * mix(0.12, 0.3, dark);
    let below = u.flame_col.rgb * (u.flame0.w + u.flame1.w) * 0.12 * smoothstep(0.0, -0.4, r.y);
    return sky + horizon + below;
}

@fragment
fn fs_solid(i: SOut) -> @location(0) vec4<f32> {
    let m = i32(round(i.mat));
    if (m == 11) {
        // The floor's darkening under the upright (real only).
        let a = contact(i.world.xz) * 0.55;
        if (!real() || a < 0.003) {
            discard;
        }
        return vec4<f32>(0.0, 0.0, 0.0, a);
    }
    if (m == 0 || (m >= 6 && !real())) {
        return vec4<f32>(encode(u.bg.rgb), 1.0);
    }
    let n = normalize(i.normal);
    let v = normalize(u.eye.xyz - i.world);
    let r = reflect(-v, n);
    let fres = 0.04 + 0.96 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    let g = u.wood.w;
    var base = vec3<f32>(0.80, 0.76, 0.66);
    var shine = 24.0;
    var spec_k = 0.18;
    var metal = 0.0;
    var key = false;
    if (m == 1) {
        // Ivory: a warm white; the front under the lip a little shaded.
        base = vec3<f32>(0.88, 0.85, 0.78);
        if (n.z > 0.7 && i.world.y < 0.74 - 0.0045) {
            base = base * 0.8;
        }
        key = true;
    } else if (m == 2) {
        // Ebony: satin.
        base = vec3<f32>(0.022, 0.02, 0.02);
        shine = 40.0;
        spec_k = 0.45;
        key = true;
    } else if (m == 3 || m == 9) {
        base = vec3<f32>(0.78, 0.55, 0.22);
        shine = 60.0;
        spec_k = 1.6;
        metal = 1.0;
    } else if (m == 4) {
        base = vec3<f32>(0.90, 0.84, 0.70);
        shine = 12.0;
        spec_k = 0.1;
    } else if (m == 5) {
        base = vec3<f32>(0.32, 0.035, 0.05);
        shine = 4.0;
        spec_k = 0.02;
    } else if (m == 10) {
        // The plate's cut-outs: the dark wood behind.
        base = vec3<f32>(0.012, 0.004, 0.003);
        shine = 4.0;
        spec_k = 0.0;
    } else if (m >= 6 && m <= 8) {
        base = mahogany(i.world, m);
        shine = mix(16.0, 4000.0, g * g);
        spec_k = mix(0.1, 0.45, g);
    }
    let a = light_from(u.flame0, i.world, n, v, shine);
    let b = light_from(u.flame1, i.world, n, v, shine);
    var lc = u.flame_col.rgb;
    let dark = u.ink.w;
    // A dim room: a little light from everywhere (more in the light theme), cool.
    var amb = mix(vec3<f32>(0.42, 0.44, 0.48), vec3<f32>(0.016, 0.018, 0.026), dark) * (0.6 + 0.4 * max(n.y, 0.0));
    if (key) {
        // The keys read as ivory and ebony even by dim candles: their light less orange, and
        // a small warm ambient of their own.
        lc = mix(lc, vec3<f32>(dot(lc, vec3<f32>(0.3, 0.55, 0.15))), 0.65);
        amb = amb + vec3<f32>(0.2, 0.19, 0.175) * dark * (0.5 + 0.5 * max(n.y, 0.0));
    }
    let diffuse = base * (amb + lc * (a.x + b.x) * 1.4) * (1.0 - 0.85 * metal);
    let spec_col = mix(vec3<f32>(1.0), base, metal);
    var spec = (a.y + b.y) * spec_k;
    if (m >= 6 && m <= 8) {
        // The polish mirrors each flame as a small bright spot, not a broad glare.
        spec = min(spec, 1.1);
    }
    var col = diffuse + spec_col * lc * spec;
    // Brass and ebony catch the room's faint glow at grazing angles.
    let rim = pow(1.0 - max(dot(n, v), 0.0), 4.0);
    col += spec_col * rim * mix(0.12, 0.05, dark) * (0.3 + metal);
    if (real()) {
        if (m >= 6 && m <= 8) {
            // The clear coat mirrors the room, more at grazing angles.
            col += env(r, g) * fres * mix(0.2, 1.6, g);
        } else if (metal > 0.5) {
            col += base * env(r, 0.75) * (0.6 + fres);
        }
    }
    if (m == 4) {
        // Wax glows near the flame.
        let top = max(u.flame0.y, u.flame1.y);
        let glow = smoothstep(top - 0.09, top - 0.01, i.world.y);
        col += lc * glow * 0.55 * (u.flame0.w + u.flame1.w) * 0.5;
    }
    return vec4<f32>(encode(tone(col)), 1.0);
}

// ---- the flames -------------------------------------------------------------------------------

struct FOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) which: u32,
};

fn hash(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Instances: 0, 1 the two flames; 2, 3 their halos.
@vertex
fn vs_flame(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> FOut {
    var o: FOut;
    let f = select(u.flame0, u.flame1, (ii & 1u) == 1u);
    let halo = ii >= 2u;
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let c = corners[vi];
    // Facing the eye about the upright axis.
    let to = u.eye.xyz - f.xyz;
    let r = normalize(vec3<f32>(to.z, 0.0, -to.x) + vec3<f32>(1e-5, 0.0, 0.0));
    let hs = u.flame_col.w;
    var w = 0.06 * hs;
    var h = 0.12 * hs;
    var base = f.xyz - vec3<f32>(0.0, 0.006, 0.0);
    if (halo) {
        let s = 0.9 * (0.6 + 0.4 * hs);
        w = s;
        h = s;
        base = f.xyz + vec3<f32>(0.0, 0.03 - s * 0.5, 0.0);
    }
    let p = base + r * (c.x - 0.5) * w + vec3<f32>(0.0, c.y * h, 0.0);
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.uv = c;
    o.which = ii;
    return o;
}

fn hsv(c: vec3<f32>) -> vec3<f32> {
    let k = vec3<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0);
    let p = abs(fract(vec3<f32>(c.x) + k) * 6.0 - vec3<f32>(3.0));
    return c.z * mix(vec3<f32>(1.0), clamp(p - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0)), c.y);
}

// The candelabra's heat ramp: deep red, orange, yellow, a near-white core.
fn ramp(heat: f32) -> vec3<f32> {
    var stops = array<vec4<f32>, 6>(
        vec4<f32>(0.0, 0.0, 0.9, 0.55),
        vec4<f32>(0.3, 0.045, 0.93, 0.9),
        vec4<f32>(0.55, 0.095, 0.86, 1.0),
        vec4<f32>(0.75, 0.135, 0.6, 1.0),
        vec4<f32>(0.9, 0.15, 0.3, 1.0),
        vec4<f32>(1.0, 0.15, 0.08, 1.0),
    );
    var hsv_v = stops[0].yzw;
    for (var k = 1; k < 6; k++) {
        let a = stops[k - 1];
        let b = stops[k];
        if (heat >= a.x && heat <= b.x) {
            hsv_v = mix(a.yzw, b.yzw, (heat - a.x) / max(b.x - a.x, 1e-4));
        }
    }
    if (heat > 1.0) {
        hsv_v = stops[5].yzw;
    }
    // Warmth: deeper and redder to the left, paler to the right.
    let warm = u.look.x;
    hsv_v.x = clamp(hsv_v.x + (warm - 0.4) * 0.035, 0.0, 0.2);
    hsv_v.y = hsv_v.y * (1.08 - 0.25 * warm);
    return hsv(hsv_v);
}

@fragment
fn fs_flame(i: FOut) -> @location(0) vec4<f32> {
    let which = f32(i.which & 1u);
    let dark = u.ink.w;
    let light = select(u.flame0.w, u.flame1.w, (i.which & 1u) == 1u);
    if (i.which >= 2u) {
        // The halo: the bloom the lobby's flames get.
        let q = (i.uv - vec2<f32>(0.5)) * 2.0;
        let r2 = dot(q, q);
        // Down to nothing at the quad's rim (no edge shows on an open background).
        let rim = sat(1.0 - r2);
        let g = (exp(-r2 * 9.0) * 0.55 + exp(-r2 * 2.6) * 0.16) * light * 0.55 * rim * rim;
        let c = u.flame_col.rgb * g;
        return vec4<f32>(encode(min(c, vec3<f32>(1.0))), g * 0.25 * (1.0 - dark));
    }
    // The cells: 12 across, 24 up, changing 12 times a second.
    let t = u.eye.w;
    let tick = floor(t * 12.0);
    let cell = floor(i.uv * vec2<f32>(12.0, 24.0));
    let x = cell.x + 0.5;
    let y = cell.y;
    let r = hash(vec3<f32>(cell.x + which * 31.0, cell.y, tick));
    let r2 = hash(vec3<f32>(cell.y * 7.0 + which, tick, 3.0));
    let flick = 0.86 + 0.24 * hash(vec3<f32>(which, tick, 9.0)) * (0.5 + 0.5 * (1.0 - u.look.x));
    let phase = tick * 0.6 + which * 2.3 + 0.35 * hash(vec3<f32>(which, tick, 5.0));
    let hf = 11.0 * flick;
    let uu = (y + 0.5) / max(hf, 0.5);
    let sway = 0.55 * (1.2 - 0.6 * u.look.x);
    let ax = 6.0 + sway * pow(min(uu, 1.4), 1.5) * sin(phase + y * 0.35);
    let um = min(uu, 0.999);
    let env = 2.6 * sqrt(um) * pow(1.0 - um, 1.1);
    let hw = 3.1 * env;
    let e = 1.0 - abs(x - ax) / max(hw, 1e-3);
    var alive = false;
    if (e > 0.4) {
        alive = uu < 0.8 || r < 0.85;
    } else if (e > 0.0) {
        alive = r < 0.55;
    }
    if (y <= 1.0 && e > 0.0) {
        alive = true;
    }
    if (!alive) {
        return vec4<f32>(0.0);
    }
    let heat = sat(0.22 + 0.85 * max(e, 0.0) - 0.32 * min(uu, 1.2));
    var c = ramp(heat) * (0.94 + 0.12 * r2);
    if (y < 1.0 && e < 0.45) {
        c = hsv(vec3<f32>(0.62, 0.75, 0.55));
    }
    c = min(c * (0.65 + 0.7 * u.look.y), vec3<f32>(1.0));
    return vec4<f32>(encode(c), 1.0 - dark);
}

// ---- the composite ----------------------------------------------------------------------------

@group(0) @binding(1) var picture: texture_2d<f32>;

@vertex
fn vs_blit(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(k & 1u) * 4 - 1);
    let y = f32(i32(k >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn texel(p: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(picture, clamp(p, vec2<i32>(0), size - vec2<i32>(1)), 0);
}

@fragment
fn fs_blit(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(picture));
    let fs = vec2<f32>(size);
    let px = at.xy - vec2<f32>(u.look.w, u.extra.x);
    var uv = px / fs;
    // The lens: the frame's corners stay, the middle swells.
    let barrel = u.view.z;
    if (barrel > 0.0) {
        let aspect = fs.x / fs.y;
        let bs = vec2<f32>(aspect, 1.0) / sqrt(aspect * aspect + 1.0);
        let q = uv - vec2<f32>(0.5);
        let n = q * 2.0 * bs;
        uv = q * ((dot(n, n) * barrel + 1.0) / (barrel + 1.0)) + vec2<f32>(0.5);
    }
    // Bilinear, by hand (the picture is read unfiltered).
    let s = uv * fs - vec2<f32>(0.5);
    let i0 = vec2<i32>(floor(s));
    let f = fract(s);
    let c = mix(mix(texel(i0, size), texel(i0 + vec2<i32>(1, 0), size), f.x), mix(texel(i0 + vec2<i32>(0, 1), size), texel(i0 + vec2<i32>(1, 1), size), f.x), f.y);
    var rgb = c.rgb;
    // The vignette: always a little in the dark, more through the corner's lens.
    let uvc = px / fs - vec2<f32>(0.5);
    let vig = smoothstep(0.95, 0.25, length(uvc * vec2<f32>(1.25, 1.0)));
    let lens = u.view.w;
    let vig_k = mix(0.12, 0.45, u.ink.w);
    rgb = rgb * mix(1.0, vig * 0.85 + 0.15, vig_k) * mix(1.0, vig, 0.5 * lens);
    // Grain, 24 times a second.
    if (u.extra.y > 0.5) {
        let g = hash(vec3<f32>(floor(at.xy), floor(u.eye.w * 24.0))) - 0.5;
        rgb += vec3<f32>(g * mix(0.012, 0.03, u.ink.w));
    }
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.bg.w > 0.5) {
        return vec4<f32>(decode(rgb), 1.0);
    }
    return vec4<f32>(rgb, 1.0);
}
