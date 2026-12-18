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
    // x: the composite's y; y: the grain (1/0); z: the piano's lines (0 … 1)
    extra: vec4<f32>,
    // x: the lines glow (added light; 0: ink over the room); y: the candles drawn (1/0);
    // z: where the floor's fade begins, as a share of the old walls' distance (the floor pad);
    // w: the piano's textures (0 the room's colour … 1 lit wood and brass)
    opts: vec4<f32>,
    // The floor's fade: the old walls' half width and half depth, the room's middle (z), and how
    // long the fade is, in the same measure (see `scene::floor_fade_of`).
    floor: vec4<f32>,
    // rgb: the piano's wood (linear); w: its gloss (0 satin … 1 mirror)
    wood: vec4<f32>,
    // x: hatch the piano (1/0); y: hatch the floor's shadows (1/0)
    hatch: vec4<f32>,
    // The roll mechanism (see `gpu::Frame::mech`): its frame (the origin's y, z; up's y, z); its
    // spools' axes (up, out: the supply's, the take-up's); the bar's place along the paper's path,
    // the roll mod (0 off, 1 mechanical, 2 holographic), the marks' count, the paper's travel;
    // the spools' turns, the paper's usable width, the pedal's track.
    mech0: vec4<f32>,
    mech1: vec4<f32>,
    mech2: vec4<f32>,
    mech3: vec4<f32>,
    // x: the tracker bar's middle (up), y: its half height
    mech4: vec4<f32>,
    // The holographic pane (see `gpu::Frame::holo`): its colour (linear) and alpha; its lines'
    // thickness, their glow, how much of it shows behind the piano, how far its cross lines have
    // run; the notes' glow, depth (metres), gloss, count; its near edge (y, z) and its rise
    // (sin, cos); its fade's length, a white key's width, the keyboard's.
    holo0: vec4<f32>,
    holo1: vec4<f32>,
    holo2: vec4<f32>,
    holo3: vec4<f32>,
    holo4: vec4<f32>,
    // rgb: the background's second colour (linear); w: its gradient (0 plain, 1 horizontal, 2
    // circular)
    back: vec4<f32>,
    // The keys' dips (0 … 1): 88 keys, then the three pedals.
    dips: array<vec4<f32>, 23>,
};

@group(0) @binding(0) var<uniform> u: U;
// The roll mod's marks (see `room3d::Marks`).
@group(0) @binding(2) var<uniform> marks: array<vec4<f32>, 256>;

// The roll mechanism's frame: its origin, up along the panel, out of it.
fn mech_o() -> vec3<f32> {
    return vec3<f32>(0.0, u.mech0.x, u.mech0.y);
}

fn mech_up() -> vec3<f32> {
    return vec3<f32>(0.0, u.mech0.z, u.mech0.w);
}

fn mech_out() -> vec3<f32> {
    return vec3<f32>(0.0, -u.mech0.w, u.mech0.z);
}

// `p` turned by `a` about spool `which`'s axis (0 the supply, 1 the take-up), and that axis's
// point in the frame's plane.
fn spool_axis(which: f32) -> vec3<f32> {
    let vw = select(u.mech1.xy, u.mech1.zw, which > 0.5);
    return mech_o() + mech_up() * vw.x + mech_out() * vw.y;
}

fn spin(p: vec3<f32>, which: f32, a: f32) -> vec3<f32> {
    let c0 = spool_axis(which);
    let q = p - c0;
    let qv = dot(q, mech_up());
    let qw = dot(q, mech_out());
    let c = cos(a);
    let s = sin(a);
    return c0 + vec3<f32>(q.x, 0.0, 0.0) + mech_up() * (qv * c - qw * s) + mech_out() * (qv * s + qw * c);
}

// A pitch's place across the paper (metres from its middle; the pedal's track below 0).
fn paper_x(pitch: f32) -> f32 {
    if (pitch < 0.0) {
        return u.mech3.w;
    }
    return -0.5 * u.mech3.z + (pitch - 21.0 + 0.5) * u.mech3.z / 88.0;
}

// The background at pixel `p` of the picture: its colour, or the gradient's there (mixed as the
// eye sees it, in sRGB). See `room3d::Gradient::at`.
fn bg_at(p: vec2<f32>) -> vec3<f32> {
    if (u.back.w < 0.5) {
        return u.bg.rgb;
    }
    let size = max(u.view.xy, vec2<f32>(1.0));
    var t = clamp(p.y / size.y, 0.0, 1.0);
    if (u.back.w > 1.5) {
        let q = p / size * 2.0 - vec2<f32>(1.0);
        t = clamp(length(q) / sqrt(2.0), 0.0, 1.0);
    }
    return decode(mix(encode(u.bg.rgb), encode(u.back.rgb), t));
}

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

// How much of the piano's lit surfaces shows (0: its parts in the room's own colour).
fn textures() -> f32 {
    return u.opts.w;
}

// A line's kind (its strength's tens, see `scene::Kind::code`): 0 the floor, 1 the piano, 2 the
// piano's fine details.
fn line_tag(code: f32) -> f32 {
    return floor(code / 10.0);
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

// The share of the light of the candle at `l` (x, z) that the piano's case keeps from the floor at
// `p` (0 … 1): the case's body, seen from the flame (which stands lower than the case's top, so its
// shadow runs on behind it); soft at its sides, the softer the further behind the case.
fn cast_by(p: vec2<f32>, l: vec2<f32>) -> f32 {
    let lo = vec2<f32>(-0.755, -0.345);
    let hi = vec2<f32>(0.755, 0.02);
    let d = p - l;
    let dist = length(d);
    let safe = select(d, vec2<f32>(1e-6), abs(d) < vec2<f32>(1e-6));
    let t0 = (lo - l) / safe;
    let t1 = (hi - l) / safe;
    let tin = max(min(t0.x, t1.x), min(t0.y, t1.y));
    let tout = min(max(t0.x, t1.x), max(t0.y, t1.y));
    if (tout <= max(tin, 0.0) || tin >= 1.0) {
        return 0.0;
    }
    // How long a way the light would have through the case to reach `p` (metres): nothing at
    // the shadow's edges.
    let chord = (min(tout, 1.0) - max(tin, 0.0)) * dist;
    let behind = max(1.0 - tin, 0.0) * dist;
    let soft = 0.03 + 0.12 * behind;
    return smoothstep(0.0, soft, chord) * exp(-max(behind - 0.4, 0.0) / 2.5);
}

// How much the piano shades the floor at `p` (x, z), 0 … 1: close under its case and toe blocks,
// and each candle's shadow cast away from it (one candle's shadow is a mid tone, where both fall
// or under the case it is dark).
fn floor_shadow(p: vec2<f32>) -> f32 {
    let lit = sat(u.flame0.w * 3.0);
    let lit1 = sat(u.flame1.w * 3.0);
    let c = 0.62 * (cast_by(p, u.flame0.xz) * lit + cast_by(p, u.flame1.xz) * lit1);
    return sat(contact(p) + c);
}

// ---- the hatching -----------------------------------------------------------------------------
//
// Tone drawn as pen strokes in the room's line colour: none in the light, one set of parallel
// strokes in the mid tones, a second set across them in the dark (`room3d::hatch_weights`). The
// strokes are lines of a coordinate on the surface (metres: they stay on it as the eye moves),
// spaced about [`HATCH_GAP`] points apart on the screen whatever the distance (two octaves of
// spacing blended by how far the surface is), wobbling and broken a little, as drawn.

const HATCH_GAP: f32 = 5.5;

fn hatch_weights(tone: f32) -> vec2<f32> {
    return vec2<f32>(smoothstep(0.0, 1.0, (tone - 0.30) / 0.15), smoothstep(0.0, 1.0, (tone - 0.62) / 0.15));
}

// One set of strokes across `c` at `spacing` metres, `along` the length of each: coverage 0 … 1
// for a stroke `w` pixels half wide; `fw` is `c`'s metres per pixel, `dash` how broken.
fn strokes(c: f32, along: f32, spacing: f32, fw: f32, w: f32, seed: f32, dash: f32) -> f32 {
    let k = c / spacing;
    let idx = floor(k + 0.5);
    let a = along / spacing;
    // A hand's wobble along the stroke, and a little of its own slant per stroke.
    let wob = (vnoise(vec3<f32>(a * 0.09, idx * 1.7, seed)) - 0.5) * 0.35;
    let d = abs(k - idx - wob) * spacing / fw;
    // Its pressure: fuller in the middle of a run, lifting at the breaks.
    let run = vnoise(vec3<f32>(a * 0.05 * (1.0 + 3.0 * dash), idx * 3.1, seed + 7.0));
    let lift = smoothstep(0.18 + 0.5 * dash, 0.42 + 0.5 * dash, run);
    let width = w * (0.75 + 0.5 * hash(vec3<f32>(idx, seed, 1.0))) * lift;
    return (1.0 - smoothstep(width - 0.5, width + 0.5, d)) * min(width * 2.0, 1.0);
}

// A set of strokes across `c` (`fw` its metres per pixel), steady on the screen and anchored on the
// surface.
fn hatch_set(c: f32, along: f32, w: f32, seed: f32, dash: f32, fw_c: f32) -> f32 {
    if (w <= 0.01) {
        return 0.0;
    }
    let fw = max(fw_c, 1e-7);
    let lvl = log2(HATCH_GAP * u.look.z * fw);
    let l0 = floor(lvl);
    let f = lvl - l0;
    let s0 = exp2(l0);
    let a = strokes(c, along, s0, fw, w, seed, dash);
    let b = strokes(c, along, s0 * 2.0, fw, w, seed + 13.0, dash);
    return mix(a, b, smoothstep(0.1, 0.9, f));
}

// The hatching at tone `tone` on a surface: its strokes run along `g` (in the plane of normal
// `n`), the dark's across them; `w` the strokes' half width in points; `dx`, `dy` the surface
// point's change a pixel across and down (taken where the control flow is uniform).
fn hatch(p: vec3<f32>, n: vec3<f32>, g: vec3<f32>, tone: f32, w: f32, dash: f32, dx: vec3<f32>, dy: vec3<f32>) -> f32 {
    let k = hatch_weights(tone);
    var along = g - n * dot(g, n);
    if (dot(along, along) < 0.04) {
        along = cross(n, vec3<f32>(0.0, 1.0, 0.0));
        if (dot(along, along) < 0.04) {
            along = vec3<f32>(1.0, 0.0, 0.0);
        }
    }
    along = normalize(along);
    let across = cross(n, along);
    let px = u.look.z;
    let fw = abs(dot(dx, across)) + abs(dot(dy, across));
    let first = hatch_set(dot(p, across), dot(p, along), w * px * k.x, 1.0, dash, fw);
    // The second set at about 55 degrees to the first.
    let a2 = normalize(along * 0.57 + across * 0.82);
    let c2 = cross(n, a2);
    let fw2 = abs(dot(dx, c2)) + abs(dot(dy, c2));
    let second = hatch_set(dot(p, c2), dot(p, a2), w * px * 0.9 * k.y, 5.0, dash, fw2);
    return sat(first + second - first * second);
}

// The light the piano's form is drawn by (0 … 1): a constant key light from above and in front
// (kept off the front under the key bed by the key bed), and the candles.
fn form_light(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let key_dir = normalize(vec3<f32>(0.35, 0.8, 0.6));
    var key = max(dot(n, key_dir), 0.0);
    if (p.y < 0.62 && p.z < 0.27) {
        // The key bed overhangs: where the way to the key light runs under it, shade.
        let t = (0.62 - p.y) / key_dir.y;
        let q = p + key_dir * t;
        let inside = min(min(0.73 - abs(q.x), q.z + 0.345), 0.264 - q.z);
        key = key * (1.0 - smoothstep(-0.02, 0.03, inside));
    }
    let v = normalize(u.eye.xyz - p);
    let a = light_from(u.flame0, p, n, v, 8.0).x;
    let b = light_from(u.flame1, p, n, v, 8.0).x;
    return sat(0.85 * key + 0.15 + 1.6 * (a + b));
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
    // Pixels per metre along it (how near it is).
    @location(4) @interpolate(flat) dens: f32,
};

const NEAR_W: f32 = 0.031;

@vertex
fn vs_line(l: LIn, @builtin(vertex_index) vi: u32) -> LOut {
    var o: LOut;
    var wa = l.a;
    var wb = l.b;
    let spoke = line_tag(l.strength) - 3.0;
    if (spoke > -0.5) {
        // A spoke of a spool or wheel: it turns with the paper.
        let a = select(u.mech3.x, u.mech3.y, spoke > 0.5);
        wa = spin(wa, spoke, a);
        wb = spin(wb, spoke, a);
    }
    // A floor line wholly past the fade is left out.
    let on_floor = line_tag(l.strength) < 0.5 && max(l.a.y, l.b.y) < 0.01;
    if (on_floor && !floor_shows(l.a, l.b)) {
        o.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        return o;
    }
    return line_quad(wa, wb, l.strength, vi, 5.0 * u.look.z);
}

// The quad round the line `wa` … `wb` on the screen (corner `vi`), reaching `reach` pixels
// round it; clipped at the near plane (a line running past the eye).
fn line_quad(a: vec3<f32>, b: vec3<f32>, strength: f32, vi: u32, reach: f32) -> LOut {
    var o: LOut;
    var wa = a;
    var wb = b;
    var ca = u.view_proj * vec4<f32>(wa, 1.0);
    var cb = u.view_proj * vec4<f32>(wb, 1.0);
    if (ca.w < NEAR_W && cb.w < NEAR_W) {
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
    o.dens = len / max(length(wb - wa), 1e-5);
    o.world = select(wa, wb, e > 0.5);
    o.strength = strength;
    return o;
}

@fragment
fn fs_line(i: LOut) -> @location(0) vec4<f32> {
    let px = u.look.z;
    let across = abs(i.at.x);
    // Past the ends the distance grows from the cap (the quad reaches past each end).
    let past = max(max(-i.at.y, i.at.y - i.len), 0.0);
    let fine = abs(line_tag(i.strength) - 2.0) < 0.5;
    // Fine lines end square at their ends (no round blob of a cap) and keep only a trace of
    // the halo.
    let dist = select(length(vec2<f32>(across, past)), across + past * 4.0, fine);
    // A fine core (a hair over half a point across) and a tight halo.
    let core_w = select(0.22, 0.16, fine) * px;
    let core = 1.0 - smoothstep(core_w - 0.5, core_w + 0.5, dist);
    let sigma = 1.4 * px;
    let halo = exp(-(dist * dist) / (sigma * sigma)) * select(1.0, 0.35, fine);
    let tag = line_tag(i.strength);
    var st = i.strength - 10.0 * tag;
    var warm = candle_light(i.world);
    if (tag < 0.5) {
        // The floor fades out past where the walls stood, and is warmer and brighter round the
        // candles' feet (glowing: more light; inked: the ink lighter there, so the lit floor
        // reads light and the floor under the piano dark in either).
        st = st * floor_fade(i.world);
        let pool = floor_pool(i.world);
        let shade = floor_shadow(i.world.xz) * textures();
        if (u.opts.x > 0.5) {
            st = st * (1.0 + 2.2 * pool) * (1.0 - 0.8 * shade);
        } else {
            st = st * (1.0 + 1.2 * shade) / (1.0 + 1.2 * pool);
        }
        warm = warm + u.flame_col.rgb * pool * 0.6;
    } else {
        st = st * u.extra.z;
        if (tag > 1.5 && tag < 2.5) {
            // Fine detail (the plate's scrollwork, its curls about 2 cm across): thin, and gone
            // where they get too small on the screen to read (far off), so they never clot.
            st = st * smoothstep(350.0, 900.0, i.dens / px);
        }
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
    // The roll's paper: how far along its path (metres; −1 elsewhere).
    @location(3) path: f32,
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
    o.path = -1.0;
    if (v.key <= -99.5) {
        o.path = (-v.key - 100.0) / 1000.0;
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

// The mirror image of the flame `f` in a polished surface: a tight lobe, unnormalised (a small
// soft spot whatever the surface's size, never a broad clamped glare).
fn mirror(f: vec4<f32>, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, shine: f32) -> f32 {
    let to = f.xyz + vec3<f32>(0.0, 0.035, 0.0) - p;
    let d2 = dot(to, to);
    let h = normalize(to * inverseSqrt(max(d2, 1e-6)) + v);
    return pow(max(dot(n, h), 0.0), shine) * f.w / (1.0 + d2 * 2.2);
}

// The case's parts (wood, its brass strips, the plate's cut-outs): drawn between the room's own
// colour and lit as far as the textures slider goes.
fn is_case(m: i32) -> bool {
    return (m >= 6 && m <= 10) || m == 12 || m == 13 || m == 16;
}

// The roll's paper at `p` (`s` along its path): cream, its perforations dark slots (the marks:
// across by pitch, along between their two places on the path), faint marks across it every few
// centimetres that run with it. `fu`, `fs` the metres a pixel across and along.
fn paper(p: vec3<f32>, s: f32, fu: f32, fs: f32) -> vec4<f32> {
    let x = p.x;
    let count = u32(u.mech2.z);
    let half = 0.42 * u.mech3.z / 88.0;
    var hole = 0.0;
    for (var k = 0u; k < count; k++) {
        let m = marks[k];
        let dx = abs(x - paper_x(m.x));
        if (dx > half + 2.0 * fu) {
            continue;
        }
        // A slot with round ends: a capsule along the path.
        let lo = min(m.y, m.z);
        let hi = max(m.y, m.z);
        let ds = max(max(lo - s, s - hi), 0.0);
        let d = length(vec2<f32>(dx, ds)) - half;
        hole = max(hole, 1.0 - smoothstep(-0.7, 0.7, d / max(max(fu, fs), 1e-6)));
    }
    let q = s - u.mech2.w;
    let rule = 1.0 - smoothstep(0.0, 1.5 * fs, abs(fract(q / 0.05 + 0.5) - 0.5) * 0.05);
    return vec4<f32>(vec3<f32>(0.93, 0.90, 0.81) * (1.0 - 0.06 * rule), hole);
}

// The spools' flanges and the drive's wheels turn: three dark cut-outs round each, turning with
// the paper (`a` the spool's turn).
fn turning(p: vec3<f32>) -> f32 {
    let mid = 0.5 * (u.mech1.x + u.mech1.z);
    let which = select(0.0, 1.0, dot(p - mech_o(), mech_up()) < mid);
    let q = p - spool_axis(which);
    let a = atan2(dot(q, mech_out()), dot(q, mech_up())) - select(u.mech3.x, u.mech3.y, which > 0.5);
    let r = length(vec2<f32>(dot(q, mech_up()), dot(q, mech_out())));
    return smoothstep(0.75, 0.9, cos(3.0 * a)) * smoothstep(0.006, 0.01, r);
}

// The floor round the piano at `p`: its shadows as a soft darkening (as far as the textures go),
// or, hatched, as strokes in the line colour (clear on a light floor, faint on a dark one).
fn floor_shade(p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    let sh = floor_shadow(p.xz) * floor_fade(p);
    if (u.hatch.y > 0.5) {
        let h = hatch(p, vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.16), sh, 0.42, 0.05, dx, dy);
        let a = h * mix(0.85, 0.42, u.ink.w);
        return vec4<f32>(encode(u.ink.rgb) * a, a);
    }
    let a = sh * 0.45 * textures();
    return vec4<f32>(0.0, 0.0, 0.0, a);
}

// The grain's direction of the case's material `m` (the brass strips run across).
fn grain(m: i32) -> vec3<f32> {
    if (m == 7) {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    if (m == 8) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return vec3<f32>(1.0, 0.0, 0.0);
}

@fragment
fn fs_solid(i: SOut) -> @location(0) vec4<f32> {
    // (Taken first, where every fragment still runs alike: the hatching's spacing.)
    let dx = dpdx(i.world);
    let dy = dpdy(i.world);
    let dpath = fwidth(i.path);
    let m = i32(round(i.mat));
    if (m == 11) {
        let c = floor_shade(i.world, dx, dy);
        if (c.a < 0.003) {
            discard;
        }
        return c;
    }
    let in_case = is_case(m);
    let tx = select(1.0, textures(), in_case);
    // The case hatched: its form (by a key light and the candles) as strokes along its grain.
    var ink = 0.0;
    let hatched = in_case && m != 10 && u.hatch.x > 0.5;
    if (hatched) {
        let nn = normalize(i.normal);
        let brass = m == 9 || m == 13 || m == 16;
        let tone = (1.0 - form_light(i.world, nn)) * select(1.0, 0.8, brass);
        // The legs are round: their strokes run round them (rings of height), as an engraver
        // would draw a turned leg; boards' along their grain.
        let leg = m == 7 && i.world.y < 0.62 && i.world.z > 0.1;
        let g = select(grain(m), cross(vec3<f32>(0.0, 1.0, 0.0), nn), leg);
        // Faded where the surface turns away edge-on (the strokes would crowd into dots there).
        let facing = smoothstep(0.12, 0.35, abs(dot(nn, normalize(u.eye.xyz - i.world))));
        ink = hatch(i.world, nn, g, tone, select(0.38, 0.32, brass), select(0.12, 0.7, brass), dx, dy) * mix(0.8, 0.55, u.ink.w) * facing;
    }
    if (tx <= 0.0) {
        return vec4<f32>(encode(mix(bg_at(i.clip.xy), u.ink.rgb, ink)), 1.0);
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
    let wood = m >= 6 && m <= 8;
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
    } else if (m == 12) {
        // The spool box: the dark wood inside the case.
        base = mahogany(i.world, 6) * 0.3;
        shine = 8.0;
        spec_k = 0.02;
    } else if (m == 13) {
        // The flanges and wheels: dark brass, their cut-outs turning with the paper.
        base = vec3<f32>(0.55, 0.38, 0.16);
        if (abs(n.x) > 0.7) {
            base = base * (1.0 - 0.85 * turning(i.world));
        }
        shine = 40.0;
        spec_k = 1.0;
        metal = 1.0;
    } else if (m == 14) {
        // The paper wound on a spool (its layers' edges turning).
        base = vec3<f32>(0.9, 0.87, 0.78) * (1.0 - 0.12 * turning(i.world));
        shine = 10.0;
        spec_k = 0.05;
    } else if (m == 15) {
        let pp = paper(i.world, i.path, abs(dx.x) + abs(dy.x), dpath);
        base = mix(pp.rgb, vec3<f32>(0.012, 0.008, 0.006), pp.a);
        shine = 10.0;
        spec_k = 0.05 * (1.0 - pp.a);
    } else if (m == 16) {
        // The tracker bar: brass, a row of small holes along its face, one under each note.
        base = vec3<f32>(0.78, 0.55, 0.22);
        let v = dot(i.world - mech_o(), mech_up()) - u.mech4.x;
        let pitch = clamp(floor((i.world.x + 0.5 * u.mech3.z) / u.mech3.z * 88.0) + 21.0, 21.0, 108.0);
        let d = length(vec2<f32>(i.world.x - paper_x(pitch), v)) - 0.0008;
        let facing = smoothstep(0.6, 0.8, dot(n, mech_out()));
        base = base * (1.0 - 0.95 * facing * (1.0 - smoothstep(-0.0002, 0.0002, d)) * step(abs(i.world.x), 0.5 * u.mech3.z));
        shine = 60.0;
        spec_k = 1.4;
        metal = 1.0;
    } else if (wood) {
        base = mahogany(i.world, m);
        if (hatched) {
            // Hatched: a flat, simpler wood (the strokes give the form), lit as if by day.
            base = mix(base, u.wood.rgb, 0.5);
        }
        // A broad, faint sheen (the mirror image of the flames is apart, below).
        shine = 40.0;
        spec_k = mix(0.05, 0.12, g);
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
    if (m == 14 || m == 15) {
        // The paper reads in a dark room: a little light of its own.
        amb = amb + vec3<f32>(0.16, 0.15, 0.13) * (0.45 + 0.55 * dark);
    }
    var diffuse = base * (amb + lc * (a.x + b.x) * 1.4) * (1.0 - 0.85 * metal);
    if (hatched && wood) {
        // Flat (a touch of the form left), as if by day: the strokes give the form.
        diffuse = base * mix(1.25, 1.0, dark) * (0.8 + 0.4 * form_light(i.world, n));
    }
    let spec_col = mix(vec3<f32>(1.0), base, metal);
    var spec = (a.y + b.y) * spec_k;
    if (wood) {
        // The polish mirrors each flame as a small soft spot (tighter the higher the gloss),
        // its peak eased off rather than clipped.
        let tight = mix(60.0, 9000.0, g * g);
        let spot = (mirror(u.flame0, i.world, n, v, tight) + mirror(u.flame1, i.world, n, v, tight)) * mix(0.4, 3.0, g);
        spec += 1.2 * (1.0 - exp(-spot / 1.2));
    }
    var col = diffuse + spec_col * lc * spec;
    // Brass and ebony catch the room's faint glow at grazing angles.
    let rim = pow(1.0 - max(dot(n, v), 0.0), 4.0);
    col += spec_col * rim * mix(0.12, 0.05, dark) * (0.3 + metal);
    if (wood) {
        // The clear coat mirrors the room, more at grazing angles (less, hatched).
        col += env(r, g) * fres * mix(0.2, 1.6, g) * select(1.0, 0.4, hatched);
    } else if (metal > 0.5) {
        // (the pedals and candlesticks mirror it as far as the textures go, as the case does)
        col += base * env(r, 0.75) * (0.6 + fres) * select(textures(), 1.0, is_case(m));
    }
    if (m == 4) {
        // Wax glows near the flame.
        let top = max(u.flame0.y, u.flame1.y);
        let glow = smoothstep(top - 0.09, top - 0.01, i.world.y);
        col += lc * glow * 0.55 * (u.flame0.w + u.flame1.w) * 0.5;
    }
    return vec4<f32>(encode(mix(mix(bg_at(i.clip.xy), tone(col), tx), u.ink.rgb, ink)), 1.0);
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
    // Laid over the background (at the same place in the picture as the fills took it, so
    // they meet it seamlessly), a gradient dithered a little against banding.
    var under = encode(bg_at(uv * fs));
    if (u.back.w > 0.5) {
        under += vec3<f32>((hash(vec3<f32>(floor(at.xy), 7.0)) - 0.5) / 255.0);
    }
    var rgb = c.rgb + under * (1.0 - c.a);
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

// ---- the holographic pane ---------------------------------------------------------------------
//
// A pane of lines from the keys' front edge away from the player, rising, fading out with
// distance; the notes on it as thin boxes (see `holo.rs`). Drawn last, over everything, with no
// depth written: twice, once where it lies in front of what is drawn, once where it lies behind
// (dimmed by the panel's "behind piano").

// The point of the pane `x` across, `d` out from the keys, `h` over it.
fn pane_at(x: f32, d: f32, h: f32) -> vec3<f32> {
    return vec3<f32>(x, u.holo3.x + d * u.holo3.z + h * u.holo3.w, u.holo3.y - d * u.holo3.w + h * u.holo3.z);
}

// How far out along the pane `p` is.
fn pane_d(p: vec3<f32>) -> f32 {
    return (p.y - u.holo3.x) * u.holo3.z - (p.z - u.holo3.y) * u.holo3.w;
}

// A note's colour, as the marks carry it (see `room3d::Holo`): 8-bit sRGB packed, plus 1; its
// sign the key's colour (black below 0).
fn note_rgb(w: f32) -> vec3<f32> {
    let v = abs(w) - 1.0;
    let r = floor(v / 65536.0);
    let g = floor((v - r * 65536.0) / 256.0);
    let b = v - r * 65536.0 - g * 256.0;
    return decode(vec3<f32>(r, g, b) / 255.0);
}

const LANES: u32 = 53u;
const CROSS: u32 = 80u;
const CROSS_GAP: f32 = 0.25;
const PANE_LEN: f32 = 20.0;

// The corner `c` (0 … 7: x, d, h each low or high) of mark `k`'s box.
fn note_corner(k: u32, c: u32) -> vec3<f32> {
    let m = marks[k];
    let hw = select(0.0098, 0.0058, m.w < 0.0);
    let x = m.x + select(-hw, hw, (c & 1u) != 0u);
    let d = select(m.y, m.z, (c & 2u) != 0u);
    let h = select(0.0015, 0.0015 + u.holo2.y, (c & 4u) != 0u);
    return pane_at(x, d, h);
}

@vertex
fn vs_holo_line(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> LOut {
    var o: LOut;
    var a = vec3<f32>(0.0);
    var b = vec3<f32>(0.0);
    var kind = -1.0;
    let ww = u.holo4.y;
    if (ii < LANES) {
        // A lane line at a white key's edge: the octaves' (at each C) and the outer ones
        // strong, the F's faint, the rest left out.
        let k = ii;
        let at_c = k % 7u == 2u;
        let at_f = k % 7u == 5u;
        if (!(at_c || at_f || k == 0u || k == 52u)) {
            o.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
            return o;
        }
        let x = -0.5 * u.holo4.z + f32(k) * ww;
        a = pane_at(x, 0.0, 0.0);
        b = pane_at(x, PANE_LEN, 0.0);
        kind = select(-1.0, -2.0, at_f);
    } else if (ii < LANES + CROSS) {
        // A line across, running out with time.
        let d = (f32(ii - LANES) + 1.0 - fract(u.holo1.w / CROSS_GAP)) * CROSS_GAP;
        a = pane_at(-0.5 * u.holo4.z, d, 0.0);
        b = pane_at(0.5 * u.holo4.z, d, 0.0);
        kind = -3.0;
    } else {
        // A note's box: its twelve edges.
        let n = ii - LANES - CROSS;
        let k = n / 12u;
        let e = n % 12u;
        if (k >= u32(u.holo2.w)) {
            o.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
            return o;
        }
        // Edges along x (4), along d (4), along h (4): the corner pairs.
        var c0 = array<u32, 12>(0u, 2u, 4u, 6u, 0u, 1u, 4u, 5u, 0u, 1u, 2u, 3u);
        var c1 = array<u32, 12>(1u, 3u, 5u, 7u, 2u, 3u, 6u, 7u, 4u, 5u, 6u, 7u);
        a = note_corner(k, c0[e]);
        b = note_corner(k, c1[e]);
        kind = abs(marks[k].w);
    }
    let reach = (2.0 + 6.0 * max(u.holo1.y, u.holo2.x) + 2.0 * u.holo1.x) * u.look.z;
    return line_quad(a, b, kind, vi, reach);
}

fn holo_line(i: LOut, k: f32) -> vec4<f32> {
    let px = u.look.z;
    let past = max(max(-i.at.y, i.at.y - i.len), 0.0);
    let dist = length(vec2<f32>(abs(i.at.x), past));
    let note = i.strength > 0.0;
    let core_w = mix(0.12, 1.1, u.holo1.x) * px * select(1.0, 0.8, note);
    let core = 1.0 - smoothstep(core_w - 0.5, core_w + 0.5, dist);
    let sigma = 2.6 * px;
    let glow = select(u.holo1.y, u.holo2.x, note);
    let halo = exp(-(dist * dist) / (sigma * sigma)) * glow * select(0.5, 0.35, note);
    var col = u.holo0.rgb;
    var st = 0.8;
    if (note) {
        col = note_rgb(i.strength);
        st = 0.9;
    } else if (i.strength < -2.5) {
        st = 0.3;
    } else if (i.strength < -1.5) {
        st = 0.35;
    }
    let f = exp(-max(pane_d(i.world), 0.0) / u.holo4.x);
    let a = (core + halo) * st * f * u.holo0.w * k;
    if (u.opts.x > 0.5) {
        return vec4<f32>(encode(min(col * a, vec3<f32>(1.0))), 0.0);
    }
    let al = sat(a);
    return vec4<f32>(encode(col) * al, al);
}

@fragment
fn fs_holo_line(i: LOut) -> @location(0) vec4<f32> {
    return holo_line(i, 1.0);
}

@fragment
fn fs_holo_line_behind(i: LOut) -> @location(0) vec4<f32> {
    return holo_line(i, u.holo1.z);
}

struct HOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) @interpolate(flat) colour: vec3<f32>,
};

// A note's box's faces: mark `ii`, six faces of two triangles each.
@vertex
fn vs_holo_face(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> HOut {
    var o: HOut;
    if (ii >= u32(u.holo2.w)) {
        o.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        return o;
    }
    // Each face: its four corners (in order round it).
    var faces = array<vec4<u32>, 6>(
        vec4<u32>(0u, 1u, 3u, 2u), vec4<u32>(4u, 5u, 7u, 6u),
        vec4<u32>(0u, 1u, 5u, 4u), vec4<u32>(2u, 3u, 7u, 6u),
        vec4<u32>(0u, 2u, 6u, 4u), vec4<u32>(1u, 3u, 7u, 5u),
    );
    var tri = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let f = faces[vi / 6u];
    let c = f[tri[vi % 6u]];
    let p = note_corner(ii, c);
    let q0 = note_corner(ii, f.x);
    let q1 = note_corner(ii, f.y);
    let q2 = note_corner(ii, f.z);
    var n = normalize(cross(q1 - q0, q2 - q0));
    let mid = 0.5 * (note_corner(ii, 0u) + note_corner(ii, 7u));
    if (dot(n, q0 - mid) < 0.0) {
        n = -n;
    }
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.normal = n;
    o.colour = note_rgb(marks[ii].w);
    return o;
}

fn holo_face(i: HOut, k: f32) -> vec4<f32> {
    let v = normalize(u.eye.xyz - i.world);
    let n = select(-i.normal, i.normal, dot(i.normal, v) > 0.0);
    let l = normalize(vec3<f32>(0.35, 0.8, 0.6));
    let gloss = u.holo2.z;
    let spec = pow(max(dot(reflect(-l, n), v), 0.0), mix(6.0, 90.0, gloss)) * gloss * 1.6;
    let rim = pow(1.0 - abs(dot(n, v)), 3.0) * 0.3;
    let f = exp(-max(pane_d(i.world), 0.0) / u.holo4.x);
    let fill = 0.08 + 0.14 * u.holo2.x;
    let a = (fill + rim) * f * u.holo0.w * k;
    let col = i.colour * a + vec3<f32>(spec * f * k);
    if (u.opts.x > 0.5) {
        return vec4<f32>(encode(min(col, vec3<f32>(1.0))), 0.0);
    }
    let al = sat(a + spec * f * k);
    return vec4<f32>(encode(min(col / max(al, 1e-4), vec3<f32>(1.0))) * al, al);
}

@fragment
fn fs_holo_face(i: HOut) -> @location(0) vec4<f32> {
    return holo_face(i, 1.0);
}

@fragment
fn fs_holo_face_behind(i: HOut) -> @location(0) vec4<f32> {
    return holo_face(i, u.holo1.z);
}
