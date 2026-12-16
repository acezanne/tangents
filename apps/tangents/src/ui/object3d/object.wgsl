// The sample object's shading: glossy plastic with a clear coat, tinted chrome, or faked glass,
// lit by a procedural studio (a sky gradient, a floor, soft strip lights) and two lights for
// glints. Drawn into an offscreen, multisampled target with premultiplied alpha, then
// composited over the app (`vs_blit`/`fs_blit`).

struct U {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    eye: vec4<f32>,
    body: vec4<f32>,
    inlay: vec4<f32>,
    // x: material (0 glossy, 1 chrome, 2 glass), y: dark theme (1/0), z: target is sRGB (1/0)
    params: vec4<f32>,
    // x, z: the contact shadow's centre; y: the ground's height; w: its strength
    shadow: vec4<f32>,
    // x, y: its radii (along x and z); z, w: the composite's origin in the target, pixels
    extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;

struct VIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) side: vec2<f32>,
};

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) side: vec2<f32>,
};

@vertex
fn vs_main(v: VIn) -> VOut {
    var o: VOut;
    let w = u.model * vec4<f32>(v.pos, 1.0);
    o.world = w.xyz;
    o.normal = (u.model * vec4<f32>(v.normal, 0.0)).xyz;
    o.side = v.side;
    o.clip = u.view_proj * w;
    return o;
}

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

// 1 inside [a, b], soft edges `s` wide.
fn band(x: f32, a: f32, b: f32, s: f32) -> f32 {
    return smoothstep(a - s, a + s, x) * (1.0 - smoothstep(b - s, b + s, x));
}

// The studio seen in direction `d`; `rough` (0..1) softens its lights as a blurrier
// reflection would.
fn env(d: vec3<f32>, rough: f32) -> vec3<f32> {
    let dark = u.params.y;
    let s = 0.015 + rough * 0.45;
    let y = d.y;
    let sky = mix(vec3<f32>(0.34, 0.38, 0.48), vec3<f32>(0.035, 0.045, 0.085), dark);
    let horizon = mix(vec3<f32>(0.82, 0.80, 0.78), vec3<f32>(0.10, 0.10, 0.16), dark);
    let floor = mix(vec3<f32>(0.10, 0.095, 0.10), vec3<f32>(0.006, 0.007, 0.012), dark);
    var c = mix(horizon, sky, sat(y * 1.4));
    c = mix(c, floor, smoothstep(0.0 + s, -0.12 - s, y));
    // The horizon's bright line (the chrome look).
    c += vec3<f32>(1.0, 0.98, 0.96) * (0.5 + 0.5 * dark) * exp(-(y * y) / ((0.018 + s) * (0.018 + s))) * 0.9;
    let az = atan2(d.x, d.z);
    // The overhead softbox.
    let top = band(d.x, -0.5, 0.5, s) * band(d.z, -0.35, 0.55, s) * smoothstep(0.55 - s, 0.75 + s, y);
    c += vec3<f32>(1.0) * top * 3.2;
    // Two tall strips left and right, faintly tinted with the object's own two hues.
    let strip_y = band(y, -0.15, 0.75, s);
    let left = band(az, -1.42, -1.18, s) * strip_y;
    let right = band(az, 1.05, 1.22, s) * strip_y;
    c += mix(vec3<f32>(1.0), u.body.rgb * 1.6, 0.25) * left * 3.0;
    c += mix(vec3<f32>(1.0), u.inlay.rgb * 1.6, 0.3) * right * 2.6;
    // A wide low strip behind (rims at grazing angles).
    let back = band(abs(az), 2.4, 3.3, s) * band(y, 0.02, 0.32, s);
    c += vec3<f32>(1.0, 0.97, 0.95) * back * 1.6;
    return c;
}

// Roughly the light a matte surface facing `n` gathers.
fn irradiance(n: vec3<f32>) -> vec3<f32> {
    let dark = u.params.y;
    let sky = mix(vec3<f32>(0.95, 0.95, 1.0), vec3<f32>(0.42, 0.44, 0.58), dark);
    let floor = mix(vec3<f32>(0.22, 0.21, 0.22), vec3<f32>(0.04, 0.04, 0.06), dark);
    return mix(floor, sky, 0.5 + 0.5 * n.y);
}

// A GGX glint of a light from `l`, roughness `r` (perceptual).
fn glint(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, r: f32) -> f32 {
    let h = normalize(v + l);
    let nh = max(dot(n, h), 0.0);
    let nl = max(dot(n, l), 0.0);
    let a = r * r;
    let a2 = a * a;
    let k = nh * nh * (a2 - 1.0) + 1.0;
    let dist = a2 / (3.14159 * k * k);
    return dist * nl * 0.25;
}

fn schlick(f0: vec3<f32>, nv: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - nv, 5.0);
}

// Filmic curve (Narkowicz's ACES fit), then sRGB encoding.
fn tone(x: vec3<f32>) -> vec3<f32> {
    let c = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return c;
}

fn encode(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn decode(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(i: VOut) -> @location(0) vec4<f32> {
    let n = normalize(i.normal);
    let v = normalize(u.eye.xyz - i.world);
    // The inlay: the middle channel of the top face, its edge antialiased.
    let au = abs(i.side.x);
    let aa = fwidth(i.side.x) + 1e-4;
    let inlay = (1.0 - smoothstep(0.095 - aa, 0.095 + aa, au)) * smoothstep(0.5, 0.9, i.side.y);
    let base = mix(u.body.rgb, u.inlay.rgb, inlay);
    let nv = max(dot(n, v), 1e-3);
    let r = reflect(-v, n);
    let l1 = normalize(vec3<f32>(-0.45, 0.85, 0.55));
    let l2 = normalize(vec3<f32>(0.75, 0.25, 0.45));
    let mode = u.params.x;
    var col = vec3<f32>(0.0);
    var alpha = 1.0;
    if (mode < 0.5) {
        // Glossy plastic under a clear coat.
        let diffuse = base * (irradiance(n) * 0.55 + vec3<f32>(max(dot(n, l1), 0.0) * 0.85 + max(dot(n, l2), 0.0) * 0.3));
        let f = schlick(vec3<f32>(0.045), nv);
        let sheen = env(r, 0.22) * schlick(vec3<f32>(0.03), nv) * 0.6;
        let coat = env(r, 0.0) * f;
        let glints = vec3<f32>(glint(n, v, l1, 0.12) * 1.4 + glint(n, v, l2, 0.18) * 0.5);
        let rim = pow(1.0 - nv, 3.0) * 0.25 * mix(base, vec3<f32>(1.0), 0.5);
        col = diffuse * (vec3<f32>(1.0) - f) + coat + sheen + glints + rim;
    } else if (mode < 1.5) {
        // Chrome, tinted with the theme's hues (anodised): all reflection.
        let f0 = mix(base * 1.1, vec3<f32>(0.95), 0.22);
        let f = schlick(f0, nv);
        let refl = env(r, 0.04) * f;
        let glints = (glint(n, v, l1, 0.08) * 1.6 + glint(n, v, l2, 0.1) * 0.7) * f;
        col = refl + glints + base * 0.04;
    } else {
        // Glass (faked): the studio seen through, bent and tinted, under its reflection;
        // partly transparent, more opaque at grazing angles.
        let tr = refract(-v, n, 1.0 / 1.45);
        let f = 0.04 + 0.96 * pow(1.0 - nv, 5.0);
        let through = env(tr, 0.1) * base * 0.95 + base * 0.22;
        let refl = env(r, 0.0) * f;
        let glints = vec3<f32>(glint(n, v, l1, 0.06) * 2.0 + glint(n, v, l2, 0.08) * 0.8);
        let a_t = 0.36;
        let shown = tone(through) * (1.0 - f) * a_t + tone(refl + glints);
        alpha = clamp(a_t + f * 0.6 + dot(tone(glints), vec3<f32>(0.3)), 0.0, 1.0);
        return vec4<f32>(encode(clamp(shown, vec3<f32>(0.0), vec3<f32>(1.0))), alpha);
    }
    return vec4<f32>(encode(tone(col)), alpha);
}

// ---- the contact shadow: a soft blob on the ground under the object --------------------------

struct SOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) q: vec2<f32>,
};

@vertex
fn vs_shadow(@builtin(vertex_index) k: u32) -> SOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[k] * 1.9;
    let p = vec3<f32>(u.shadow.x + c.x * u.extra.x, u.shadow.y, u.shadow.z + c.y * u.extra.y);
    var o: SOut;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.q = c;
    return o;
}

@fragment
fn fs_shadow(i: SOut) -> @location(0) vec4<f32> {
    let d2 = dot(i.q, i.q);
    let a = u.shadow.w * (exp(-d2 * 0.9) * 0.7 + exp(-d2 * 4.0) * 0.3);
    let tint = mix(vec3<f32>(0.10, 0.09, 0.08), vec3<f32>(0.0), u.params.y);
    return vec4<f32>(tint * a, a);
}

// ---- the composite: the offscreen picture over the app ----------------------------------------

@group(0) @binding(1) var picture: texture_2d<f32>;

@vertex
fn vs_blit(@builtin(vertex_index) k: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(k & 1u) * 4 - 1);
    let y = f32(i32(k >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_blit(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(picture));
    let p = clamp(vec2<i32>(floor(at.xy - u.extra.zw)), vec2<i32>(0), size - vec2<i32>(1));
    let c = textureLoad(picture, p, 0);
    if (u.params.z > 0.5) {
        // An sRGB target takes linear values (premultiplied: undone, decoded, redone).
        if (c.a <= 0.0) {
            return vec4<f32>(decode(c.rgb), 0.0);
        }
        let straight = clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0));
        let extra = max(c.rgb - straight * c.a, vec3<f32>(0.0));
        return vec4<f32>(decode(straight) * c.a + decode(extra), c.a);
    }
    return c;
}
