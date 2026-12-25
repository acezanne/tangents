// tg-pop's contraption, in the sample object's studio (this follows `object.wgsl` in one
// module: its uniforms, its vertex stage, its lights). A vertex's first `side` value names its
// part: 0 the plate (brushed metal), 1 the stick (glossy plastic in the body colour), 2 the
// springs and the collar (chrome), 3 the base (matte), 4 the pickup's mark (the inlay colour);
// 5 … 9 rubber, plastic, wood, glass and steel (the second value: across the grain, of wood),
// 10 felt.

// A body's surface by what it is made of: 0 rubber … 4 steel (`MATERIALS`' order), 5 felt.
fn stuff(k: f32, across: f32, n: vec3<f32>, v: vec3<f32>, r: vec3<f32>, nv: f32, l1: vec3<f32>, l2: vec3<f32>) -> vec4<f32> {
    let dark = u.params.y;
    let lit = irradiance(n) * 0.6 + vec3<f32>(max(dot(n, l1), 0.0) * 0.8 + max(dot(n, l2), 0.0) * 0.25);
    var col = vec3<f32>(0.0);
    if (k < 0.5) {
        let base = mix(vec3<f32>(0.10, 0.10, 0.11), vec3<f32>(0.045, 0.045, 0.055), dark);
        col = base * lit + env(r, 0.7) * schlick(vec3<f32>(0.03), nv) * 0.25;
    } else if (k < 1.5) {
        let f = schlick(vec3<f32>(0.045), nv);
        let glints = vec3<f32>(glint(n, v, l1, 0.16) * 1.1 + glint(n, v, l2, 0.2) * 0.4);
        col = u.body.rgb * lit * (vec3<f32>(1.0) - f) + env(r, 0.1) * f + glints;
    } else if (k < 2.5) {
        // Lines along the grain, none as wide as the next.
        let g = 0.5 + 0.5 * sin(across * 61.0 + 2.6 * sin(across * 17.0) + 1.7 * sin(across * 37.0));
        let base = mix(vec3<f32>(0.30, 0.155, 0.065), vec3<f32>(0.50, 0.29, 0.135), g);
        col = base * lit + env(r, 0.4) * schlick(vec3<f32>(0.04), nv) * 0.6;
    } else if (k < 3.5) {
        let f = schlick(vec3<f32>(0.06), nv);
        let glints = vec3<f32>(glint(n, v, l1, 0.07) * 1.6 + glint(n, v, l2, 0.1) * 0.6);
        let tint = mix(vec3<f32>(0.42, 0.62, 0.60), vec3<f32>(0.30, 0.46, 0.48), dark);
        // Seen through, less so at its edges; what it mirrors lies over that.
        let a = clamp(0.3 + 0.5 * pow(1.0 - nv, 3.0), 0.0, 0.9);
        let over = encode(tone(env(r, 0.05) * f * mix(0.5, 1.0, dark) + glints));
        return vec4<f32>(min(encode(tone(tint * lit)) * a + over, vec3<f32>(1.0)), clamp(a + dot(over, vec3<f32>(0.33)), 0.0, 1.0));
    } else if (k < 4.5) {
        let f = schlick(vec3<f32>(0.60, 0.61, 0.64), nv);
        let glints = (glint(n, v, l1, 0.32) * 0.9 + glint(n, v, l2, 0.36) * 0.35) * f;
        col = env(r, 0.3) * f * 0.85 + glints + irradiance(n) * 0.07;
    } else {
        col = mix(vec3<f32>(0.52, 0.50, 0.47), vec3<f32>(0.40, 0.39, 0.38), dark) * lit;
    }
    return vec4<f32>(encode(tone(col)), 1.0);
}

@fragment
fn fs_pop(i: VOut) -> @location(0) vec4<f32> {
    let v = normalize(u.eye.xyz - i.world);
    var n = normalize(i.normal);
    // Lit from whichever side is seen (the parts are closed, so only edges show the far side).
    if (dot(n, v) < 0.0) {
        n = -n;
    }
    let nv = max(dot(n, v), 1e-3);
    let r = reflect(-v, n);
    let l1 = normalize(vec3<f32>(-0.45, 0.85, 0.55));
    let l2 = normalize(vec3<f32>(0.75, 0.25, 0.45));
    let part = i.side.x;
    let dark = u.params.y;
    var col = vec3<f32>(0.0);
    if (part < 0.5) {
        let f = schlick(vec3<f32>(0.60, 0.61, 0.64), nv);
        let glints = (glint(n, v, l1, 0.32) * 0.9 + glint(n, v, l2, 0.36) * 0.35) * f;
        col = env(r, 0.3) * f * 0.85 + glints + irradiance(n) * 0.07;
    } else if (part < 1.5) {
        let base = u.body.rgb;
        let diffuse = base * (irradiance(n) * 0.55 + vec3<f32>(max(dot(n, l1), 0.0) * 0.85 + max(dot(n, l2), 0.0) * 0.3));
        let f = schlick(vec3<f32>(0.045), nv);
        let glints = vec3<f32>(glint(n, v, l1, 0.12) * 1.4 + glint(n, v, l2, 0.18) * 0.5);
        let rim = pow(1.0 - nv, 3.0) * 0.25 * mix(base, vec3<f32>(1.0), 0.5);
        col = diffuse * (vec3<f32>(1.0) - f) + env(r, 0.0) * f + env(r, 0.22) * schlick(vec3<f32>(0.03), nv) * 0.6 + glints + rim;
    } else if (part < 2.5) {
        let f = schlick(vec3<f32>(0.88, 0.88, 0.9), nv);
        col = env(r, 0.05) * f + (glint(n, v, l1, 0.08) * 1.6 + glint(n, v, l2, 0.1) * 0.7) * f;
    } else if (part < 3.5) {
        let base = mix(vec3<f32>(0.20, 0.20, 0.22), vec3<f32>(0.035, 0.035, 0.05), dark);
        let lit = irradiance(n) * 0.6 + vec3<f32>(max(dot(n, l1), 0.0) * 0.7);
        col = base * lit + env(r, 0.5) * schlick(vec3<f32>(0.03), nv) * 0.35;
    } else if (part > 4.5) {
        return stuff(part - 5.0, i.side.y, n, v, r, nv, l1, l2);
    } else {
        let base = u.inlay.rgb;
        col = base * (irradiance(n) * 0.6 + vec3<f32>(max(dot(n, l1), 0.0) * 0.9 + 0.2)) + env(r, 0.1) * schlick(vec3<f32>(0.04), nv);
    }
    return vec4<f32>(encode(tone(col)), 1.0);
}
