// The bug's shading: neutral mirror chrome all over, with no colour or pattern of its own. It
// reflects a dim grey studio, over that the picture of the project (`picture.rs`), and one star
// (`star.rs`), whose glow is a soft sprite over the bug and a little past its edge. After
// `object3d/object.wgsl`: its uniforms, tone curve and composite are used as they are.

struct Bones {
    m: array<mat4x4<f32>, 16>,
    // The star on the shell and on the head: where (xyz), how squarely caught.
    hot: array<vec4<f32>, 2>,
    // Toward the star; the bug's size in the room.
    star: vec4<f32>,
    // How far the star shows on each (x: shell, y: head).
    seen: vec4<f32>,
};

@group(0) @binding(2) var<uniform> bones: Bones;
@group(0) @binding(3) var project: texture_2d<f32>;
@group(0) @binding(4) var smoothly: sampler;

struct BIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) part: f32,
};

struct BOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // How squarely this part catches the star.
    @location(2) @interpolate(flat) caught: f32,
};

@vertex
fn vs_bug(v: BIn) -> BOut {
    let part = i32(v.part + 0.5);
    let m = u.model * bones.m[part];
    let w = m * vec4<f32>(v.pos, 1.0);
    var o: BOut;
    o.clip = u.view_proj * w;
    o.world = w.xyz;
    o.normal = (m * vec4<f32>(v.normal, 0.0)).xyz;
    o.caught = 0.0;
    if (part < 2) {
        o.caught = bones.hot[part].w;
    }
    return o;
}

// How the sheets hang: their frame's across, up and toward the middle of the front one (which
// is above and behind whoever looks), turned back 0.62 and rolled 0.38 radians.
const SHEET_X: vec3<f32> = vec3<f32>(0.9287, 0.3709, 0.0);
const SHEET_Y: vec3<f32> = vec3<f32>(-0.3019, 0.7558, -0.5810);
const SHEET_Z: vec3<f32> = vec3<f32>(-0.2155, 0.5396, 0.8139);

// The studio in direction `d`: greys, a line of light at the horizon, two soft strips, a soft box
// overhead. `s`: how blurred.
fn studio(d: vec3<f32>, s: f32) -> f32 {
    let light = 1.0 - u.params.y;
    let up = sat(d.y);
    var c = mix(0.42 + 0.10 * light, 0.035 + 0.02 * light, smoothstep(0.0, 0.38, up)) + 0.13 * smoothstep(0.42, 1.0, up);
    c = mix(c, 0.012 + 0.20 * sat(-d.y), 1.0 - smoothstep(-0.03 - s, 0.01, d.y));
    let line = d.y / (0.022 + s);
    c += 0.75 * exp(-line * line);
    let az = atan2(d.x, d.z);
    let tall = band(d.y, 0.05, 0.62, 0.08 + s);
    c += 0.34 * tall * (band(az, -1.75, -1.25, 0.10 + s) + 0.7 * band(az, 1.35, 1.62, 0.08 + s));
    // Overhead, a long light box, brighter to one end.
    let lamp = band(d.x + 0.35 * d.z, -0.17, 0.17, 0.015 + s) * band(d.z - 0.35 * d.x, -0.62, 0.42, 0.015 + s) * step(0.0, d.y);
    c += lamp * (0.42 - 0.40 * d.z);
    return c;
}

@fragment
fn fs_bug(i: BOut) -> @location(0) vec4<f32> {
    let n = normalize(i.normal);
    let v = normalize(u.eye.xyz - i.world);
    let r = reflect(-v, n);
    let nv = max(dot(n, v), 1e-3);
    let spread = length(fwidth(r));

    // The project around it. The level is worked out from the direction, so the picture's seam
    // (behind the bug) does not show.
    // The sheets lean back and hang askew, off the bug's own axis.
    let q = vec3<f32>(dot(r, SHEET_X), dot(r, SHEET_Y), dot(r, SHEET_Z));
    let at = vec2<f32>(0.75 - atan2(q.x, q.z) / 6.2831853, acos(clamp(q.y, -1.0, 1.0)) / 3.1415927);
    let marks = textureSampleLevel(project, smoothly, at, log2(max(spread * 81.0, 1.0))).rgb;
    let room = vec3<f32>(0.95, 0.985, 1.04) * studio(r, min(spread, 0.2));

    // The star: a hot core and a streak along the curve, swelling as a face catches it.
    let l = bones.star.xyz;
    let e = r - l;
    let across = normalize(cross(l, vec3<f32>(0.0, 1.0, 0.0)));
    let ex = dot(e, across);
    let ey2 = max(dot(e, e) - ex * ex, 0.0);
    let c = i.caught;
    let wide = mix(0.17, 0.62, c);
    let thin = mix(0.045, 0.46, c);
    let streak = exp(-(ex * ex) / (wide * wide) - ey2 / (thin * thin)) * mix(1.4, 6.0, c * c);
    let core = exp(-dot(e, e) / 0.0035) * 9.0;

    let f = 0.74 + 0.26 * pow(1.0 - nv, 5.0);
    let rim = 0.22 * pow(1.0 - nv, 3.5);
    let col = (room + marks * 2.6 + vec3<f32>(streak + core)) * f + vec3<f32>(rim);
    return vec4<f32>(encode(tone(col)), 1.0);
}

// ---- the star's glow: one soft sprite per dome, over everything of the bug ---------------------

struct HOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) strength: vec2<f32>,
};

@vertex
fn vs_halo(@builtin(vertex_index) k: u32, @builtin(instance_index) which: u32) -> HOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let hot = bones.hot[which];
    let q = corners[k];
    // The head is half the shell's size, its glow so too.
    let size = bones.star.w * mix(1.45, 0.95, f32(which)) * mix(0.55, 1.0, hot.w);
    var o: HOut;
    o.clip = u.view_proj * vec4<f32>(hot.xyz + vec3<f32>(q * size, 0.0), 1.0);
    o.q = q;
    o.strength = vec2<f32>(bones.seen[which], hot.w);
    return o;
}

@fragment
fn fs_halo(i: HOut) -> @location(0) vec4<f32> {
    let d = length(i.q);
    let edge = sat(1.0 - d);
    let veil = edge * edge * (0.11 / (0.11 + d * d));
    var a = i.strength.x * (veil * mix(0.20, 1.25, i.strength.y));
    // Half a step of noise, so the glow has no rings on black.
    let grain = fract(sin(dot(floor(i.clip.xy), vec2<f32>(12.9898, 78.233))) * 43758.547) - 0.5;
    a = sat(a + grain * min(a, 1.0) * 0.06 + grain * step(0.002, a) / 255.0);
    return vec4<f32>(vec3<f32>(a), a);
}
