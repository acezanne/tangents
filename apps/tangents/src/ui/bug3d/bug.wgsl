// The bug's shading, after `object3d/object.wgsl` (its uniforms, studio, lights, tone curve and
// composite are used as they are): dark lacquer under a clear coat, wearing a pattern of 16 × 16
// pixels seen from above (the seam down the back, lit spots, a sparse dither at the rim); a matte
// belly; the legs and antennae plain ink.

struct Bones {
    m: array<mat4x4<f32>, 16>,
};

@group(0) @binding(2) var<uniform> bones: Bones;

struct BIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // The part, the surface (0 lacquer, 1 belly, 2 ink).
    @location(3) part: vec2<f32>,
};

struct BOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) kind: f32,
};

@vertex
fn vs_bug(v: BIn) -> BOut {
    let m = u.model * bones.m[i32(v.part.x + 0.5)];
    let w = m * vec4<f32>(v.pos, 1.0);
    var o: BOut;
    o.clip = u.view_proj * w;
    o.world = w.xyz;
    o.normal = (m * vec4<f32>(v.normal, 0.0)).xyz;
    o.uv = v.uv;
    o.kind = v.part.y;
    return o;
}

// The pattern's pixel at `uv` (y from the tail to the head): its colour, linear; how it glows.
fn pixel(uv: vec2<f32>) -> vec4<f32> {
    let c = clamp(floor(uv * 16.0), vec2<f32>(0.0), vec2<f32>(15.0));
    // Pixels off the seam: 0 the seam itself.
    let off = abs(c.x - 7.5) - 0.5;
    let spot = (off >= 2.0 && off <= 3.0 && ((c.y >= 4.0 && c.y <= 5.0) || (c.y >= 10.0 && c.y <= 11.0)))
        || (off >= 3.0 && off <= 4.0 && c.y >= 7.0 && c.y <= 8.0);
    if (spot) {
        return vec4<f32>(decode(vec3<f32>(0.847, 0.933, 1.0)), 1.0);
    }
    if (off < 0.5 && c.y > 1.0 && c.y < 15.0) {
        return vec4<f32>(decode(vec3<f32>(0.027, 0.035, 0.047)), 0.0);
    }
    let r = length((c - vec2<f32>(7.5)) / 8.0);
    if (r > 0.8 && r <= 1.02 && i32(min(c.x, 15.0 - c.x) * 2.0 + c.y) % 5 == 0) {
        return vec4<f32>(decode(vec3<f32>(0.353, 0.455, 0.533)), 0.16);
    }
    return vec4<f32>(decode(vec3<f32>(0.11, 0.133, 0.161)), 0.0);
}

@fragment
fn fs_bug(i: BOut) -> @location(0) vec4<f32> {
    let n = normalize(i.normal);
    let dx = dpdx(i.uv) * 0.25;
    let dy = dpdy(i.uv) * 0.25;
    if (i.kind > 1.5) {
        // Ink: light on a dark app, dark on a light one.
        let ink = mix(vec3<f32>(0.16, 0.19, 0.23), vec3<f32>(0.90, 0.94, 0.97), u.params.y);
        return vec4<f32>(ink * (0.86 + 0.14 * n.y), 1.0);
    }
    if (i.kind > 0.5) {
        return vec4<f32>(0.03, 0.035, 0.045, 1.0);
    }
    let p = 0.25 * (pixel(i.uv + dx + dy) + pixel(i.uv + dx - dy) + pixel(i.uv - dx + dy) + pixel(i.uv - dx - dy));
    let v = normalize(u.eye.xyz - i.world);
    let r = reflect(-v, n);
    let nv = max(dot(n, v), 1e-3);
    let l1 = normalize(vec3<f32>(-0.45, 0.85, 0.55));
    let l2 = normalize(vec3<f32>(0.75, 0.25, 0.45));
    let f = schlick(mix(vec3<f32>(0.06), p.rgb, 0.15), nv);
    let diffuse = p.rgb * (irradiance(n) * 0.6 + vec3<f32>(max(dot(n, l1), 0.0) * 0.8 + max(dot(n, l2), 0.0) * 0.3));
    let coat = env(r, 0.02) * f * 1.5;
    let sheen = env(r, 0.3) * schlick(vec3<f32>(0.03), nv) * 0.7;
    let glints = glint(n, v, l1, 0.13) * 1.4 + glint(n, v, l2, 0.18) * 0.6;
    // The theme's hues along the edges, so the dark shell stands off a dark app.
    let edge = pow(1.0 - nv, 2.5) * mix(u.inlay.rgb, u.body.rgb, 0.5 + 0.5 * n.x) * 0.5;
    let col = diffuse * (vec3<f32>(1.0) - f) + coat + sheen + vec3<f32>(glints) + edge + p.rgb * p.a * 0.5;
    return vec4<f32>(encode(tone(col)), 1.0);
}
