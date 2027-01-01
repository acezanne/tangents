// A contraption's surfaces, in the sample object's studio (this follows `object.wgsl` in one module:
// its uniforms, its noise-free helpers, its composite). Everything is made up here, no picture is
// loaded: brushed and polished metals, wood, glass, rubber, plastic, felt.
//
// What stands on a sheet throws a soft shadow on it and is mirrored in it, and the parts mirror the
// sheet: both from a short list of capsules and boxes (`s.solids`, `s.sheets`), not from the mesh.

const SHEETS: i32 = 3;
const SOLIDS: i32 = 16;

struct Sheet {
    // The middle of its top; w: its surface.
    at: vec4<f32>,
    // Half its length, half its width, its thickness; w: how high it is arched (over 0: it is round).
    half: vec4<f32>,
};

struct Solid {
    // One end; w: its radius. The other end; w: its surface.
    a: vec4<f32>,
    b: vec4<f32>,
};

struct Scene {
    // x: sheets, y: solids, z: the aura (0 … 1), w: pixels to a point
    count: vec4<f32>,
    // The aura's middle and half sizes, those of the controls it goes round too (no size: none);
    // where it and the shadow may be (left, top, right, bottom), pixels.
    aura: vec4<f32>,
    bar: vec4<f32>,
    room: vec4<f32>,
    // What the aura fades to (sRGB values); w: the highest arch of a sheet.
    back: vec4<f32>,
    // The floor's height under it; y: how dark the shadow there is.
    ground: vec4<f32>,
    sheets: array<Sheet, SHEETS>,
    solids: array<Solid, SOLIDS>,
    // The rings from the transducer (see `wave_at`): where from; w: how far out they start.
    wave: vec4<f32>,
    // x: where in its swing the transducer is, y: a turn's length in radians a unit, z: the levels to
    // a unit, w: how long ago the second level was, a share of the time between two.
    ring: vec4<f32>,
    // How loud it was, the newest first.
    levels: array<vec4<f32>, 4>,
};

@group(0) @binding(2) var<uniform> s: Scene;

struct CIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) along: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) part: f32,
};

struct COut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) along: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) part: f32,
};

@vertex
fn vs_part(v: CIn) -> COut {
    var o: COut;
    o.pos = v.pos;
    o.normal = v.normal;
    o.along = v.along;
    o.uv = v.uv;
    o.part = v.part;
    o.clip = u.view_proj * (u.model * vec4<f32>(v.pos, 1.0));
    return o;
}

// The contraption's own space to the studio's, and back (a turn and a pan).
fn out_of(d: vec3<f32>) -> vec3<f32> {
    return (u.model * vec4<f32>(d, 0.0)).xyz;
}
fn into(d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(u.model[0].xyz, d), dot(u.model[1].xyz, d), dot(u.model[2].xyz, d));
}

// ---- noise -----------------------------------------------------------------------------------

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let a = mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), w.x);
    let b = mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), w.x);
    return mix(a, b, w.y);
}

fn clouds(p: vec2<f32>) -> f32 {
    return noise(p) * 0.55 + noise(p * 2.13 + 7.1) * 0.3 + noise(p * 4.37 + 3.7) * 0.15;
}

// The same finely grained, `f` to a unit: what is finer than a pixel (`w`) left out. −0.5 … 0.5.
fn grain(uv: vec2<f32>, f: f32, w: vec2<f32>) -> f32 {
    let far = max(w.x, w.y) * f;
    return (noise(uv * f) - 0.5) * 0.6 * (1.0 - smoothstep(0.12, 0.45, far))
        + (noise(uv * f * 2.13 + 7.1) - 0.5) * 0.4 * (1.0 - smoothstep(0.12, 0.45, far * 2.13));
}

// Brushing: fine lines along `uv.x`, −1 … 1; lines finer than a pixel are left out rather than
// left to flicker (`w`: how far a pixel goes across them).
fn brushed(uv: vec2<f32>, w: f32) -> f32 {
    var sum = 0.0;
    var f = 70.0;
    var a = 0.34;
    for (var k = 0; k < 4; k++) {
        let seen = 1.0 - smoothstep(0.25, 0.8, w * f);
        sum += (noise(vec2<f32>(uv.x * (1.5 + f * 0.018) + f, uv.y * f)) - 0.5) * 2.0 * a * seen;
        f *= 2.3;
        a *= 0.92;
    }
    return sum;
}

// Granules pressed together, one a unit: the shade of the one at `p` (0 … 1), and how near its edge
// it is (0 … 1). What is finer than a pixel (`w`) is left out.
fn granules(p: vec2<f32>, w: f32) -> vec2<f32> {
    let i = floor(p);
    var near = 9.0;
    var next = 9.0;
    var shade = 0.5;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = i + vec2<f32>(f32(x), f32(y));
            let d = length(c + 0.5 + 0.8 * (vec2<f32>(hash(c), hash(c + 17.3)) - 0.5) - p);
            if (d < near) {
                next = near;
                near = d;
                shade = hash(c + 41.7);
            } else if (d < next) {
                next = d;
            }
        }
    }
    let seen = 1.0 - smoothstep(0.25, 0.9, w);
    return vec2<f32>(mix(0.5, shade, seen), (1.0 - smoothstep(0.02, 0.14, next - near)) * seen);
}

// ---- the studio --------------------------------------------------------------------------------

// A soft light, a rectangle about `c` (its sides along `x` and `y`, half sizes `half`), as a
// surface at `p` sees it in direction `d`; `blur`: how far the surface spreads it.
fn softbox(p: vec3<f32>, d: vec3<f32>, c: vec3<f32>, x: vec3<f32>, y: vec3<f32>, half: vec2<f32>, blur: f32) -> f32 {
    let n = cross(x, y);
    let dn = dot(d, n);
    let t = dot(c - p, n) / select(dn, 1e-4, abs(dn) < 1e-4);
    if (t <= 0.0) {
        return 0.0;
    }
    let q = p + d * t - c;
    let w = 0.10 + blur * t;
    let a = vec2<f32>(dot(q, x), dot(q, y));
    let on = smoothstep(-half - w, -half + w, a) * (1.0 - smoothstep(half - w, half + w, a));
    // Brighter in the middle, as a lamp behind a cloth is.
    let r = a / half;
    return on.x * on.y * (1.0 - 0.45 * sat(dot(r, r) * 0.5));
}

// What a surface at `p` mirrors in direction `d` (both the studio's); `rough` spreads it.
fn studio(p: vec3<f32>, d: vec3<f32>, rough: f32) -> vec3<f32> {
    let dark = u.params.y;
    let blur = rough * 0.8;
    let e = 0.05 + rough * 0.6;
    let zenith = mix(vec3<f32>(0.50, 0.53, 0.58), vec3<f32>(0.10, 0.11, 0.14), dark);
    let wall = mix(vec3<f32>(0.80, 0.80, 0.79), vec3<f32>(0.20, 0.205, 0.235), dark);
    let floor = mix(vec3<f32>(0.26, 0.25, 0.245), vec3<f32>(0.050, 0.052, 0.062), dark);
    var c = mix(wall, zenith, smoothstep(0.0, 0.9 + rough, d.y));
    c = mix(floor, c, smoothstep(-0.10 - e, 0.04 + e, d.y));
    // The large light over and behind it, a tall one at its right, one at its left, a faint one
    // behind the eye.
    let over = softbox(p, d, vec3<f32>(-1.0, 2.75, -1.35), vec3<f32>(0.891, 0.204, 0.405), vec3<f32>(-0.454, 0.401, 0.796), vec2<f32>(0.85, 1.5), blur);
    let right = softbox(p, d, vec3<f32>(3.0, 0.9, 0.6), vec3<f32>(0.25, 0.0, -0.968), vec3<f32>(0.0, 1.0, 0.0), vec2<f32>(0.45, 1.5), blur);
    let left = softbox(p, d, vec3<f32>(-3.0, 0.7, 1.2), vec3<f32>(0.3, 0.0, 0.954), vec3<f32>(0.0, 1.0, 0.0), vec2<f32>(0.35, 1.4), blur);
    let eye = softbox(p, d, vec3<f32>(0.8, 3.4, 4.6), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.8, -0.6), vec2<f32>(1.6, 0.7), blur);
    // And a weak one low in front: what faces the eye and leans down is not lost.
    let low = softbox(p, d, vec3<f32>(0.4, -2.6, 2.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.61, 0.793), vec2<f32>(1.7, 0.8), blur);
    c += vec3<f32>(1.0, 0.985, 0.96) * over * mix(1.0, 1.25, dark);
    c += vec3<f32>(1.0, 0.98, 0.95) * low * mix(0.35, 0.45, dark);
    c += vec3<f32>(0.90, 0.95, 1.0) * right * 1.9;
    c += vec3<f32>(1.0, 0.96, 0.92) * left * 1.5;
    c += vec3<f32>(1.0) * eye * 1.1;
    return c;
}

// The key light, the studio's: what throws the shadows.
const KEY: vec3<f32> = vec3<f32>(-0.42, 0.80, 0.43);

// ---- what is on it and under it -----------------------------------------------------------------

// The colour a surface has from afar.
fn plain(part: f32) -> vec3<f32> {
    let k = i32(part + 0.5) % 32;
    switch k {
        case 0: { return vec3<f32>(0.05, 0.05, 0.055); }
        case 1: { return u.body.rgb; }
        case 2: { return vec3<f32>(0.40, 0.22, 0.10); }
        case 3: { return vec3<f32>(0.35, 0.50, 0.48); }
        case 5: { return vec3<f32>(0.93, 0.52, 0.36); }
        case 6: { return vec3<f32>(0.82, 0.83, 0.84); }
        case 7: { return vec3<f32>(1.0, 0.70, 0.27); }
        case 8: { return vec3<f32>(0.47, 0.29, 0.155); }
        case 9: { return vec3<f32>(0.80, 0.57, 0.31); }
        case 10: { return vec3<f32>(0.88, 0.58, 0.37); }
        case 11: { return vec3<f32>(0.88, 0.75, 0.38); }
        case 12: { return vec3<f32>(0.74, 0.72, 0.66); }
        case 13: { return vec3<f32>(0.45, 0.44, 0.41); }
        case 16, 18: { return vec3<f32>(0.05, 0.05, 0.055); }
        case 17: { return u.body.rgb; }
        default: { return vec3<f32>(0.60, 0.60, 0.60); }
    }
}

// How near the ray from `p` along `d` passes a solid: its distance from the solid's surface, and
// how far along the ray that is.
fn passes(p: vec3<f32>, d: vec3<f32>, o: Solid) -> vec2<f32> {
    let ba = o.b.xyz - o.a.xyz;
    let oa = p - o.a.xyz;
    let baba = max(dot(ba, ba), 1e-7);
    let bard = dot(ba, d);
    let baoa = dot(ba, oa);
    var t = (bard * baoa - baba * dot(d, oa)) / max(baba - bard * bard, 1e-7);
    var h = clamp((baoa + t * bard) / baba, 0.0, 1.0);
    t = max(dot(o.a.xyz + ba * h - p, d), 1e-4);
    h = clamp((baoa + t * bard) / baba, 0.0, 1.0);
    return vec2<f32>(length(oa + d * t - ba * h) - o.a.w, t);
}

// How much of a sheet is over or under `q` (from its middle), its edge soft from `in_` within it to `out` past it.
fn covers(b: Sheet, q: vec2<f32>, in_: f32, out: f32) -> f32 {
    if (b.half.w > 0.0) {
        return 1.0 - smoothstep(b.half.x - in_, b.half.x + out, length(q));
    }
    let on = 1.0 - smoothstep(b.half.xy - in_, b.half.xy + out, abs(q));
    return on.x * on.y;
}

// How much of the key light (direction `l`, its own space) gets to `p`, facing `n`; and, second,
// how much of the light from everywhere.
fn lit_at(p: vec3<f32>, n: vec3<f32>, l: vec3<f32>) -> vec2<f32> {
    var key = 1.0;
    var all = 1.0;
    for (var i = 0; i < i32(s.count.y); i++) {
        let o = s.solids[i];
        let q = passes(p, l, o);
        let k = sat(5.5 * q.x / q.y + 0.5);
        key *= mix(1.0, k * k * (3.0 - 2.0 * k), 0.85);
        let ba = o.b.xyz - o.a.xyz;
        let h = clamp(dot(p - o.a.xyz, ba) / max(dot(ba, ba), 1e-7), 0.0, 1.0);
        let to = o.a.xyz + ba * h - p;
        let far = max(length(to), o.a.w);
        all *= 1.0 - 0.75 * sat(max(dot(n, to / far), 0.12) * o.a.w * o.a.w / (far * far));
    }
    // A sheet over this one.
    for (var i = 0; i < i32(s.count.x); i++) {
        let c = s.sheets[i];
        let up = c.at.y - c.half.z - p.y;
        if (up > 0.02 && l.y > 0.05) {
            let q = p.xz + l.xz * (up / l.y) - c.at.xz;
            let w = 0.02 + 0.25 * up;
            key *= 1.0 - 0.8 * covers(c, q, w, w);
            all *= 1.0 - 0.5 * covers(c, p.xz - c.at.xz, w, 2.0 * w) / (1.0 + 4.0 * up);
        }
    }
    return vec2<f32>(key, all);
}

// What stands on a sheet as the sheet mirrors it: its colour, and how much of it there is.
fn mirrored(p: vec3<f32>, d: vec3<f32>, rough: f32) -> vec4<f32> {
    var best = vec4<f32>(0.0);
    for (var i = 0; i < i32(s.count.y); i++) {
        let o = s.solids[i];
        let q = passes(p, d, o);
        let w = 0.002 + rough * 0.20 * q.y;
        let on = (1.0 - smoothstep(-w, w, q.x)) * min(1.0, 2.0 * o.a.w / max(w, 1e-4));
        if (on > best.a) {
            // Lighter where it faces up.
            let up = 0.55 + 0.45 * sat(q.y * 1.5);
            best = vec4<f32>(plain(o.b.w) * irradiance(vec3<f32>(0.0, 0.2, 0.9)) * up, on);
        }
    }
    return best;
}

// What a part at `p` mirrors: the sheets under it, else the studio. All in its own space.
fn around(p: vec3<f32>, d: vec3<f32>, rough: f32) -> vec3<f32> {
    let w = out_of(p) + u.model[3].xyz;
    var c = studio(w, out_of(d), rough);
    for (var i = 0; i < i32(s.count.x); i++) {
        let b = s.sheets[i];
        let t = (b.at.y - p.y) / select(d.y, -1e-4, abs(d.y) < 1e-4);
        // (Not the sheet it lies on itself.)
        if (t > 0.003) {
            let q = p.xz + d.xz * t - b.at.xz;
            let e = 0.01 + rough * t;
            // The light it throws back itself, the darker the nearer.
            let r = studio(w, out_of(vec3<f32>(d.x, -d.y, d.z)), 0.5);
            c = mix(c, plain(b.at.w) * r * (0.60 + 0.35 * sat(t * 5.0)), covers(b, q, e, e) * 0.92);
        }
    }
    return c;
}

// The mirror of a brushed surface: spread across the brushing, hardly along it.
fn spread(p: vec3<f32>, r: vec3<f32>, across: vec3<f32>, wide: f32, rough: f32, sheet: bool) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    var all = 0.0;
    let w = out_of(p) + u.model[3].xyz;
    for (var k = -3; k <= 3; k++) {
        let x = f32(k) / 3.0;
        let a = exp(-1.6 * x * x);
        let d = normalize(r + across * x * wide);
        if (sheet) {
            sum += studio(w, out_of(d), rough) * a;
        } else {
            sum += around(p, d, rough) * a;
        }
        all += a;
    }
    return sum / all;
}

// ---- the surfaces ---------------------------------------------------------------------------------

struct Seen {
    p: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    along: vec3<f32>,
    uv: vec2<f32>,
    // How far a pixel goes along and across.
    w: vec2<f32>,
    sheet: bool,
};

// A metal of colour `f0`: `lines` how deep it is brushed, `wide` how far that spreads its mirror,
// `rough` how matt it is besides.
fn metal(i: Seen, f0: vec3<f32>, lines: f32, wide: f32, rough: f32, light: vec2<f32>) -> vec3<f32> {
    let across = normalize(cross(i.n, i.along));
    let b = brushed(i.uv, i.w.y) * lines;
    let n = normalize(i.n + across * b * 0.10);
    let nv = max(dot(n, i.v), 1e-3);
    let r = reflect(-i.v, n);
    let f = schlick(f0, nv);
    var c = vec3<f32>(0.0);
    if (wide > 0.02) {
        c = spread(i.p, r, across, wide, rough, i.sheet);
    } else {
        c = around(i.p, r, rough);
    }
    if (i.sheet) {
        let m = mirrored(i.p, r, rough + 0.2 * wide);
        c = mix(c, m.rgb, m.a * 0.85);
    }
    c *= f * (1.0 + 0.28 * b);
    // The key light's own gleam, stretched as the mirror is.
    let l = into(KEY);
    let h = normalize(i.v + l);
    let hn = max(dot(h, n), 1e-3);
    let ha = dot(h, i.along) / (0.10 + rough);
    let hb = dot(h, across) / (0.10 + rough + wide);
    let gleam = exp(-(ha * ha + hb * hb) / (hn * hn)) * max(dot(n, l), 0.0);
    c += f * gleam * light.x * 0.7;
    return c * mix(0.42, 1.0, light.x) * mix(0.25, 1.0, light.y);
}

fn wood(i: Seen, light: vec3<f32>, k: vec2<f32>) -> vec3<f32> {
    // Year rings cut along a trunk: long ovals, wavering.
    let q = i.uv + vec2<f32>(3.1, 0.37);
    let sway = clouds(vec2<f32>(q.x * 0.9, q.y * 2.2)) - 0.5;
    let ring = q.y * 12.0 + sway * 3.4 + 0.8 * sin(q.x * 1.3);
    let g = fract(ring);
    let late = smoothstep(0.35, 0.92, g) * (1.0 - smoothstep(0.94, 1.0, g));
    let fibre = brushed(vec2<f32>(i.uv.x * 1.4, i.uv.y), i.w.y);
    let pore = smoothstep(0.80, 0.95, noise(vec2<f32>(q.x * 13.0, q.y * 210.0))) * (1.0 - smoothstep(0.2, 0.7, i.w.y * 210.0));
    var base = mix(vec3<f32>(0.47, 0.255, 0.115), vec3<f32>(0.235, 0.105, 0.040), late * 0.8);
    base *= 1.0 + 0.30 * fibre + 0.25 * (clouds(q * vec2<f32>(0.7, 1.6)) - 0.5);
    base *= 1.0 - 0.45 * pore;
    // Under a thin satin varnish.
    let n = normalize(i.n + normalize(cross(i.n, i.along)) * fibre * 0.03);
    let nv = max(dot(n, i.v), 1e-3);
    let r = reflect(-i.v, n);
    var shine = around(i.p, r, 0.22);
    if (i.sheet) {
        shine = studio(out_of(i.p) + u.model[3].xyz, out_of(r), 0.22);
        let m = mirrored(i.p, r, 0.2);
        shine = mix(shine, m.rgb, m.a);
    }
    return base * light + shine * schlick(vec3<f32>(0.04), nv) * mix(0.4, 1.0, k.x) * 1.2;
}

// The rings that run out over a sheet from the transducer: how it slopes at `p` for them (x, z), and how
// high they are there (−1 … 1).
fn wave_at(p: vec3<f32>) -> vec3<f32> {
    let d = p.xz - s.wave.xz;
    let r = length(d);
    let out = r - s.wave.w;
    // Another sheet's, or under the transducer.
    if (out < 0.0 || abs(p.y - s.wave.y) > 0.12 + s.back.w) {
        return vec3<f32>(0.0);
    }
    // What sounded when what is here now set out.
    let age = out * s.ring.z;
    var x = max(age - s.ring.w, 0.0) + 1.0;
    if (age < s.ring.w) {
        x = age / s.ring.w;
    }
    let k = i32(x);
    if (k > 14) {
        return vec3<f32>(0.0);
    }
    let a = mix(s.levels[k / 4][k % 4], s.levels[(k + 1) / 4][(k + 1) % 4], fract(x)) * smoothstep(0.0, 0.03, out) * exp(-2.2 * out)
        * (1.0 - smoothstep(10.0, 15.0, x));
    let turn = r * s.ring.y - s.ring.x;
    return vec3<f32>(d / r * a * cos(turn), a * sin(turn));
}

@fragment
fn fs_part(f: COut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let eye = into(u.eye.xyz - u.model[3].xyz);
    var i: Seen;
    i.p = f.pos;
    i.v = normalize(eye - f.pos);
    i.n = normalize(f.normal);
    if (dot(i.n, i.v) < 0.0) {
        i.n = normalize(i.n - 1.02 * dot(i.n, i.v) * i.v);
    }
    i.along = normalize(f.along - i.n * dot(f.along, i.n));
    i.uv = f.uv;
    i.w = fwidth(f.uv);
    i.sheet = f.part > 31.5;
    let part = i32(f.part + 0.5) % 32;
    // The wires: no light falls on them, they are of one colour, near or far.
    if (part >= 21 && part <= 23) {
        let ink = mix(vec3<f32>(0.10, 0.10, 0.11), vec3<f32>(0.62, 0.62, 0.64), u.params.y);
        let c = encode(select(ink, u.body.rgb, part == 22));
        let a = select(0.92, 0.20, part == 23);
        return vec4<f32>(c * a, a);
    }
    let l = into(KEY);
    var ring = 0.0;
    if (i.sheet && i.n.y > 0.5 && s.ring.y > 0.0) {
        let w = wave_at(i.p);
        i.n = normalize(i.n - vec3<f32>(w.x, 0.0, w.y) * 0.13);
        ring = w.z;
    }
    var k = vec2<f32>(1.0);
    if (i.sheet) {
        k = lit_at(i.p, i.n, l);
    } else {
        // A part near a sheet: darker low down on the side that faces it.
        for (var j = 0; j < i32(s.count.x); j++) {
            let b = s.sheets[j];
            let up = i.p.y - b.at.y;
            let on = covers(b, i.p.xz - b.at.xz, 0.0005, 0.0005);
            if (up > -0.002) {
                k.y *= 1.0 - on * 0.55 * exp(-up * 22.0) * (0.6 - 0.4 * i.n.y);
            }
        }
    }
    let wn = out_of(i.n);
    let l2 = normalize(vec3<f32>(0.75, 0.25, 0.45));
    let light = irradiance(wn) * 0.62 * k.y + vec3<f32>(1.0, 0.98, 0.95) * max(dot(i.n, l), 0.0) * 1.05 * k.x
        + vec3<f32>(0.9, 0.95, 1.0) * max(dot(wn, l2), 0.0) * 0.22 * k.y;
    let nv = max(dot(i.n, i.v), 1e-3);
    let r = reflect(-i.v, i.n);
    let dark = u.params.y;
    var c = vec3<f32>(0.0);
    switch part {
        // Rubber: near black, a fine grain, the dullest of gleams.
        case 0: {
            let g = grain(i.uv, 110.0, i.w);
            let base = mix(vec3<f32>(0.036, 0.036, 0.040), vec3<f32>(0.034, 0.034, 0.039), dark) * (1.0 + 0.7 * g + 0.25 * (clouds(i.uv * 2.0) - 0.5));
            c = base * light * 1.1 + around(i.p, r, 0.75) * schlick(vec3<f32>(0.03), nv) * (0.30 + 0.25 * g) * k.x;
        }
        // Plastic in the channel's colour, and the same under a clear coat.
        case 1, 17: {
            let a = schlick(vec3<f32>(0.045), nv);
            let ripple = vec3<f32>(clouds(i.uv * 7.0) - 0.5, 0.0, clouds(i.uv * 7.0 + 4.0) - 0.5) * 0.012;
            var shine = around(i.p, normalize(r + ripple), 0.05);
            if (i.sheet) {
                shine = studio(out_of(i.p) + u.model[3].xyz, out_of(normalize(r + ripple)), 0.05);
                let m = mirrored(i.p, r, 0.05);
                shine = mix(shine, m.rgb, m.a);
            }
            c = u.body.rgb * light * (vec3<f32>(1.0) - a) + shine * a * mix(0.5, 1.0, k.x);
        }
        case 2: { c = wood(i, light, k); }
        // Glass: a tint seen through, greener the longer the way through it, what it mirrors over it.
        case 3: {
            let a = schlick(vec3<f32>(0.045), nv);
            var shine = around(i.p, r, 0.02);
            if (i.sheet) {
                shine = studio(out_of(i.p) + u.model[3].xyz, out_of(r), 0.02);
                let m = mirrored(i.p, r, 0.01);
                shine = mix(shine, m.rgb, m.a);
            }
            let edge = select(pow(1.0 - nv, 2.5), 1.0, i.sheet && abs(i.n.y) < 0.8);
            let body = mix(vec3<f32>(0.55, 0.72, 0.69), vec3<f32>(0.10, 0.42, 0.34), edge) * mix(0.75, 0.55, dark);
            let see = mix(0.16, 0.86, edge);
            let over = encode(tone(shine * a * 1.3));
            let under = encode(tone(body * light * mix(1.0, 0.8, edge)));
            return vec4<f32>(min(under * see + over, vec3<f32>(1.0)), clamp(see + dot(over, vec3<f32>(0.33)), 0.0, 1.0));
        }
        // Steel, rolled and brushed along its length.
        case 4: { c = metal(i, vec3<f32>(0.53, 0.53, 0.54), 1.5, 0.34, 0.15, k); }
        // Copper: polished once, a little cloudy since.
        case 5: {
            let t = clouds(i.uv * vec2<f32>(1.7, 2.6) + 1.3);
            let f0 = mix(vec3<f32>(0.955, 0.56, 0.41), vec3<f32>(0.80, 0.36, 0.22), smoothstep(0.42, 0.75, t) * 0.7);
            c = metal(i, f0, 0.55, 0.16, 0.12 + 0.12 * t, k);
        }
        // Aluminum: pale, finely blasted.
        case 6: {
            let g = grain(i.uv, 150.0, i.w);
            c = metal(i, vec3<f32>(0.76, 0.775, 0.79) * (1.0 + 0.22 * g), 0.5, 0.20, 0.30, k);
        }
        // Gold: polished, beaten ever so slightly uneven.
        case 7: {
            let q = i.uv * 3.4;
            let e = 0.04;
            let h = clouds(q);
            let slope = vec2<f32>(clouds(q + vec2<f32>(e, 0.0)) - h, clouds(q + vec2<f32>(0.0, e)) - h) / e;
            let across = normalize(cross(i.n, i.along));
            i.n = normalize(i.n - (i.along * slope.x + across * slope.y) * 0.010);
            c = metal(i, vec3<f32>(1.0, 0.70, 0.27), 0.12, 0.05, 0.07, k);
        }
        // Cork: pressed from granules, each its own brown, dark in the gaps and here and there a pore.
        case 8: {
            let g = granules(i.uv * 15.0, max(i.w.x, i.w.y) * 15.0);
            let pore = smoothstep(0.80, 0.90, noise(i.uv * 34.0 + 5.0)) * (1.0 - smoothstep(0.15, 0.6, max(i.w.x, i.w.y) * 34.0));
            var base = mix(vec3<f32>(0.36, 0.205, 0.105), vec3<f32>(0.60, 0.385, 0.215), g.x);
            base *= (1.0 - 0.45 * g.y) * (1.0 - 0.6 * pore) * (1.0 + 0.5 * grain(i.uv, 90.0, i.w));
            c = base * light + base * pow(1.0 - nv, 3.0) * irradiance(wn) * 0.35;
        }
        // What cymbals are made of: bell bronze, a light bronze, brass and nickel silver, each turned on a
        // lathe and a little clouded with handling.
        case 9, 10, 11, 12: {
            var f0 = vec3<f32>(0.80, 0.57, 0.31);
            if (part == 10) { f0 = vec3<f32>(0.90, 0.60, 0.39); }
            if (part == 11) { f0 = vec3<f32>(0.91, 0.78, 0.40); }
            if (part == 12) { f0 = vec3<f32>(0.77, 0.75, 0.69); }
            let t = clouds(i.uv * vec2<f32>(1.3, 2.2) + 2.7);
            c = metal(i, f0 * mix(1.0, 0.82, smoothstep(0.45, 0.8, t)), 1.0, 0.22, 0.11 + 0.08 * t, k);
        }
        // Felt: gray, matt, fibrous, a pale fringe.
        case 13: {
            let g = grain(i.uv, 60.0, i.w);
            let base = mix(vec3<f32>(0.42, 0.42, 0.43), vec3<f32>(0.36, 0.36, 0.37), dark) * (1.0 + 0.5 * g);
            c = base * light + base * pow(1.0 - nv, 2.5) * irradiance(wn) * 0.7;
        }
        // A sensor's chip: clear glass with its circuit inside, a dark die, gold traces fanning out from
        // it to pads near the rim, and a dot of the channel's colour in a corner (two on the second).
        case 19, 20: {
            let a = schlick(vec3<f32>(0.045), nv);
            // (What it mirrors is held down: under a studio's lamp its circuit would be lost in the glare.)
            let over = min(encode(tone(around(i.p, r, 0.02) * a * 1.3)), vec3<f32>(0.22));
            let flank = i.uv.y > 2.0;
            let edge = select(pow(1.0 - nv, 2.5), 1.0, flank);
            let glass = mix(vec3<f32>(0.62, 0.76, 0.74), vec3<f32>(0.12, 0.44, 0.37), edge) * mix(0.75, 0.55, dark);
            var under = encode(tone(glass * light * mix(1.0, 0.8, edge)));
            var see = mix(0.20, 0.86, edge);
            if (!flank) {
                let q = i.uv;
                let px = max(i.w.x, i.w.y);
                // How far out, squarely, and where along the nearer side.
                let out = max(abs(q.x), abs(q.y));
                let fan = 1.0 + 1.2 * smoothstep(0.34, 0.66, out);
                let lane = select(q.y, q.x, abs(q.y) > abs(q.x)) / fan;
                let off = abs(fract(lane / 0.14) - 0.5) * 0.14 * fan;
                let lanes = 1.0 - smoothstep(0.28, 0.28 + px, abs(lane));
                let between = smoothstep(0.26, 0.26 + px, out) * (1.0 - smoothstep(0.80, 0.80 + px, out));
                let trace = (1.0 - smoothstep(0.020, 0.020 + px, off)) * lanes * between;
                let rim = smoothstep(0.70, 0.70 + px, out) * (1.0 - smoothstep(0.86, 0.86 + px, out));
                let pad = (1.0 - smoothstep(0.050, 0.050 + px, off)) * lanes * rim;
                let gold = max(trace, pad);
                let die = 1.0 - smoothstep(0.28, 0.28 + px, out);
                var lamp = 1.0 - smoothstep(0.075, 0.075 + px, length(q - vec2<f32>(0.84, 0.84)));
                if (part == 20) {
                    lamp = max(lamp, 1.0 - smoothstep(0.075, 0.075 + px, length(q - vec2<f32>(-0.84, 0.84))));
                }
                let lit = min(light, vec3<f32>(1.1));
                let metal_c = vec3<f32>(1.0, 0.70, 0.27) * (lit * 0.5 + min(around(i.p, r, 0.25), vec3<f32>(1.2)) * 0.4);
                let die_c = vec3<f32>(0.030, 0.031, 0.036) * lit + min(around(i.p, r, 0.3), vec3<f32>(1.0)) * 0.03;
                var inner = mix(metal_c, die_c, die);
                inner = mix(inner, u.body.rgb * (0.35 + lit), lamp);
                let there = max(max(gold, die), lamp);
                under = mix(under, encode(tone(inner)), there);
                see = mix(see, 1.0, there);
            }
            return vec4<f32>(min(under * see + over, vec3<f32>(1.0)), clamp(see + dot(over, vec3<f32>(0.33)), 0.0, 1.0));
        }
        // A microphone's cloth: a fine weave of wire over the dark.
        case 24: {
            let q = vec2<f32>(i.uv.x * 20.0, i.uv.y * 420.0);
            let fine = max(fwidth(q.x), fwidth(q.y));
            let thread = max(abs(sin(q.x + q.y)), abs(sin(q.x - q.y)));
            let weave = mix(smoothstep(0.55, 1.0, thread), 0.45, sat(fine - 0.6));
            c = mix(vec3<f32>(0.012, 0.012, 0.014) * light, metal(i, vec3<f32>(0.55, 0.55, 0.57), 0.0, 0.0, 0.25, k), weave);
        }
        case 14: { c = metal(i, vec3<f32>(0.66, 0.66, 0.67), 1.15, 0.42, 0.13, k); }
        case 15: { c = metal(i, vec3<f32>(0.80, 0.80, 0.81), 0.0, 0.0, 0.03, k); }
        case 18: {
            c = vec3<f32>(0.030, 0.030, 0.034) * light + around(i.p, r, 0.5) * schlick(vec3<f32>(0.035), nv) * 0.5;
        }
        // The case: dark, bead blasted.
        default: {
            c = mix(vec3<f32>(0.085, 0.087, 0.095), vec3<f32>(0.060, 0.062, 0.070), dark) * light
                + around(i.p, r, 0.42) * schlick(vec3<f32>(0.05), nv) * 0.8;
        }
    }
    return vec4<f32>(encode(tone(c * (1.0 + 0.3 * ring))), 1.0);
}

// ---- the shadow on the floor far under it ----------------------------------------------------------

struct GOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) q: vec2<f32>,
};

@vertex
fn vs_ground(@builtin(vertex_index) k: u32) -> GOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    var o: GOut;
    o.q = corners[k] * 4.0;
    o.clip = u.view_proj * (u.model * vec4<f32>(o.q.x, s.ground.x, o.q.y, 1.0));
    return o;
}

// The blurred step of a shadow's side.
fn side(x: f32, half: f32, w: f32) -> f32 {
    return smoothstep(-half - w, -half + w, x) * (1.0 - smoothstep(half - w, half + w, x));
}

// A sheet's shadow at `q` from its middle.
fn shadow(b: Sheet, q: vec2<f32>, w: f32) -> f32 {
    if (b.half.w > 0.0) {
        return 1.0 - smoothstep(b.half.x - w, b.half.x + w, length(q));
    }
    return side(q.x, b.half.x, w) * side(q.y, b.half.y, w);
}

// How far pixel `p` is inside the room what lies under the contraption is kept to, soft at its edge (a
// small picture has none: all of it).
fn roomy(p: vec2<f32>) -> f32 {
    if (s.room.z <= s.room.x) {
        return 1.0;
    }
    let e = 14.0 * s.count.w;
    let m = smoothstep(s.room.xy, s.room.xy + e, p) * (1.0 - smoothstep(s.room.zw - e, s.room.zw, p));
    return m.x * m.y;
}

@fragment
fn fs_ground(i: GOut) -> @location(0) vec4<f32> {
    let l = into(KEY);
    var a = 0.0;
    for (var j = 0; j < i32(s.count.x); j++) {
        let b = s.sheets[j];
        let down = b.at.y - s.ground.x;
        // (The light never comes from flatter than this: its shadow would be long gone.)
        let q = i.q - b.at.xz + l.xz * down / max(l.y, 0.55);
        let w = 0.10 + 0.42 * down;
        a = max(a, shadow(b, q, w));
        let near = i.q - b.at.xz;
        a = max(a, 0.55 * shadow(b, near, 1.4 * w));
    }
    a *= s.ground.y * mix(0.68, 1.0, u.params.y) * roomy(i.clip.xy);
    let tint = mix(vec3<f32>(0.10, 0.09, 0.09), vec3<f32>(0.0), u.params.y);
    return vec4<f32>(tint * a, a);
}

// ---- the aura: the app round it dimmed ---------------------------------------------------------------

struct AOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_aura(@builtin(vertex_index) k: u32) -> AOut {
    var o: AOut;
    o.clip = vec4<f32>(f32(i32(k & 1u) * 4 - 1), f32(i32(k >> 1u) * 4 - 1), 0.0, 1.0);
    return o;
}

@fragment
fn fs_aura(i: AOut) -> @location(0) vec4<f32> {
    let on = s.count.z;
    if (on <= 0.0) {
        return vec4<f32>(0.0);
    }
    let q = (i.clip.xy - s.aura.xy) / max(s.aura.zw, vec2<f32>(1.0));
    var far = length(q);
    let reach = mix(1.0, 4.6, on * on * 0.6 + on * 0.4);
    let near = 0.35 * reach;
    if (s.bar.z > 0.0) {
        // Round the controls as round the contraption: as dark to a little past their edge, then
        // out as far; the two joined softly (a smooth minimum).
        let out = length(max(abs(i.clip.xy - s.bar.xy) - s.bar.zw, vec2<f32>(0.0)));
        let unit = clamp(min(s.aura.z, s.aura.w), 60.0 * s.count.w, 170.0 * s.count.w);
        let bar = near + max(out - 10.0 * s.count.w, 0.0) / unit;
        let h = max(near - abs(far - bar), 0.0) / near;
        far = min(far, bar) - 0.25 * h * h * near;
    }
    let fade = 1.0 - smoothstep(near, reach, far);
    let m = roomy(i.clip.xy);
    // (A grain of noise: no bands.)
    let grain = (hash(i.clip.xy) - 0.5) / 160.0;
    let a = sat(smoothstep(0.0, 0.45, on) * 0.94 * fade + grain * fade) * m;
    return vec4<f32>(s.back.rgb * a, a);
}
