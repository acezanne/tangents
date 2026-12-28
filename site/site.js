// The downloads. Put each build's address in its `href`: its button is a link from then on. While
// `href` is empty the button says "coming soon" and does nothing. `note` is the small line under the
// label (add the file's size there, e.g. 'universal · 48 mb').
const DOWNLOADS = {
  version: '0.79 beta',
  macos: { label: 'macos', href: 'https://github.com/acezanne/tangents/releases/download/v0.79-beta/tangents-macos-universal.zip', note: 'universal · 221 mb' },
  windows: { label: 'windows', href: 'https://github.com/acezanne/tangents/releases/download/v0.79-beta/tangents-windows-x86_64.zip', note: 'x86_64 · 107 mb' },
  linux: { label: 'linux', href: 'https://github.com/acezanne/tangents/releases/download/v0.79-beta/tangents-linux-x86_64.tar.gz', note: 'x86_64 · 115 mb' },
};

// One line runs through the site: the wordmark's. "tangents" is drawn as the app draws it
// (apps/tangents/src/ui/wordmark.rs): hand-traced strokes joined by Catmull-Rom curves, a neon
// line whose handles bend it like a heated tube, every point moved by the handles' offsets, each
// weighed by a Gaussian of its distance from that handle at rest.
// Here the two outer handles (the line's first end, and the s's tail) follow the visitor through
// the page, and from the tail a second line runs on: to the dot that opens the tour, then to the
// bead of the stop in view. That line is its own path; the word never bends for it. It moves as a
// thread does: its head goes with the page, the rest of it follows, each part a little later.
(() => {
  const STROKES = [[[34,108],[15,116],[2,134],[8,156],[28,168],[70,169],[102,160],[140,151],[180,142],[222,134]],[[146,4],[133,55],[118,110],[104,165],[101,205],[105,246]],[[354,83],[332,84],[298,110],[262,154],[232,200],[228,218],[244,220],[274,188],[310,132],[334,90],[326,120],[316,170],[310,200],[316,216],[332,208],[362,175],[400,126],[426,102],[420,126],[408,166],[398,196],[410,198],[440,162],[475,124],[500,105],[496,132],[490,166],[492,188],[508,182],[540,154],[575,125],[607,102],[585,110],[562,138],[554,162],[566,172],[588,160],[608,134],[606,170],[592,235],[565,300],[536,350],[516,382],[510,386],[518,370],[538,320],[570,260],[605,215],[640,180],[665,150],[688,118],[694,110],[686,120],[670,150],[656,180],[655,196],[670,188],[710,158],[745,134],[760,126],[756,146],[750,175],[746,196],[760,188],[790,162],[820,142],[828,150],[830,190],[832,232],[842,228],[870,195],[900,155],[904,120],[902,92],[910,68],[932,53],[954,62],[962,90],[961,118],[970,126],[1000,122],[1040,115],[1075,100],[1102,75],[1115,55],[1120,42],[1110,36],[1103,46],[1112,62],[1140,90],[1175,132],[1205,165],[1220,192],[1215,206],[1180,211],[1140,203],[1108,188],[1086,165],[1082,145],[1095,128],[1112,120]],[[992,7],[982,50],[970,110],[960,160],[956,186]]];
  const HANDLES = [[0, 0], [2, 5], [2, 43], [2, 59], [3, 0], [2, 92], [2, STROKES[2].length - 1]];
  const FIRST = 0, TAIL = HANDLES.length - 1;
  const REACH = 110, STEPS = 10, MARGIN = 24, WIDE = 900;
  // The colour's place in the cycle at the word's first end, and how much of it the word spans:
  // fixed, so light blue at the t runs to lavender at the s, always.
  const INK_AT = 0.128, SPAN = 0.55;
  const INKS = [[0x7f, 0xe3, 0xff], [0x7f, 0x9b, 0xff], [0xa7, 0x7b, 0xff], [0xc9, 0xa2, 0xff], [0xff, 0x8f, 0xd8]];
  const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)];

  const back = $('#line'), front = $('#logo'), mark = $('#mark');
  const bx = back.getContext('2d'), fx = front.getContext('2d');
  if (!bx || !fx) { document.documentElement.classList.add('no-line'); return; }
  const still = window.matchMedia('(prefers-reduced-motion: reduce)');

  // ---- small maths
  const clamp = (x, a, b) => Math.min(Math.max(x, a), b);
  const mix = (a, b, t) => a + (b - a) * t;
  const mix2 = (a, b, t) => [mix(a[0], b[0], t), mix(a[1], b[1], t)];
  const ease = (t) => { t = clamp(t, 0, 1); return t * t * (3 - 2 * t); };
  const len = (a, b) => Math.hypot(b[0] - a[0], b[1] - a[1]);
  const unit = (v) => { const l = Math.hypot(v[0], v[1]) || 1; return [v[0] / l, v[1] / l]; };
  const cubic = ([p0, p1, p2, p3], t) => {
    const u = 1 - t, a = u * u * u, b = 3 * u * u * t, c = 3 * u * t * t, d = t * t * t;
    return [a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0], a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1]];
  };

  // ---- the word
  const REST = STROKES.map((s) => {
    const at = (i) => s[clamp(i, 0, s.length - 1)];
    const out = [s[0]];
    for (let i = 0; i + 1 < s.length; i++) {
      const a = at(i - 1), b = at(i), c = at(i + 1), d = at(i + 2);
      const seg = [b, [b[0] + (c[0] - a[0]) / 6, b[1] + (c[1] - a[1]) / 6], [c[0] - (d[0] - b[0]) / 6, c[1] - (d[1] - b[1]) / 6], c];
      for (let k = 1; k <= STEPS; k++) out.push(cubic(seg, k / STEPS));
    }
    return out;
  });
  const all = REST.flat(), xs = all.map((p) => p[0]), ys = all.map((p) => p[1]);
  const x0 = Math.min(...xs), x1 = Math.max(...xs), y0 = Math.min(...ys), y1 = Math.max(...ys);

  const rest = (i) => STROKES[HANDLES[i][0]][HANDLES[i][1]];
  const weight = (j, p) => { const h = rest(j); return Math.exp(-((p[0] - h[0]) ** 2 + (p[1] - h[1]) ** 2) / (2 * REACH * REACH)); };
  // Each point's weights are fixed (they are taken at rest): worked out once.
  const WEIGHTS = REST.map((s) => s.map((p) => HANDLES.map((_, j) => weight(j, p))));
  const HW = HANDLES.map((_, i) => HANDLES.map((_, j) => weight(j, rest(i))));
  const bend = HANDLES.map(() => [0, 0]);
  const moved = (p, w) => { let x = p[0], y = p[1]; for (let j = 0; j < bend.length; j++) { x += w[j] * bend[j][0]; y += w[j] * bend[j][1]; } return [x, y]; };
  const handleAt = (i) => moved(rest(i), HW[i]);
  const bendTo = (i, to) => {
    const h = rest(i); let ox = 0, oy = 0;
    for (let j = 0; j < bend.length; j++) if (j !== i) { ox += HW[i][j] * bend[j][0]; oy += HW[i][j] * bend[j][1]; }
    bend[i] = [to[0] - h[0] - ox, to[1] - h[1] - oy];
  };

  // ---- its ink
  const ink = (x) => {
    x = (((x % 1) + 1) % 1) * INKS.length;
    const i = Math.floor(x) % INKS.length, a = INKS[i], b = INKS[(i + 1) % INKS.length], t = ease(x - Math.floor(x));
    return [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)];
  };
  const rgba = (c, a) => `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${a})`;
  const toWhite = (c, t) => c.map((v) => mix(v, 255, t));
  const disc = (g, p, r, style) => { g.beginPath(); g.arc(p[0], p[1], r, 0, 7); g.fillStyle = style; g.fill(); };
  // The neon tube along pts: a thin bright core in tight, faint halos (the app's own widths and
  // strengths). `colour(i)` and `alpha(i)` along it. The opaque core's runs overlap: no seams.
  const HALOS = [[11, 0.04], [6, 0.08], [3.2, 0.2]], CORE = 1.6;
  const tube = (g, pts, scale, colour, alpha) => {
    g.lineCap = 'butt'; g.lineJoin = 'round';
    for (let i = 0; i + 1 < pts.length;) {
      const j = Math.min(i + 6, pts.length - 1), m = (i + j) >> 1, a = alpha ? alpha(m) : 1;
      if (a > 0.004) {
        const c = colour(m), run = (to) => { g.beginPath(); g.moveTo(pts[i][0], pts[i][1]); for (let k = i + 1; k <= to; k++) g.lineTo(pts[k][0], pts[k][1]); };
        run(j);
        for (const [w, o] of HALOS) { g.lineWidth = w * scale; g.strokeStyle = rgba(c, o * a); g.stroke(); }
        if (a === 1) run(Math.min(j + 1, pts.length - 1));
        g.lineWidth = CORE * Math.max(scale, 0.85); g.strokeStyle = rgba(toWhite(c, 0.35), a); g.stroke();
      }
      i = j;
    }
  };
  // A bead in the same light: a bright core in the same halos.
  const bead = (g, p, r, c) => {
    for (const [w, o] of HALOS) disc(g, p, r + w * 0.9, rgba(c, o * 1.3));
    disc(g, p, r, rgba(toWhite(c, 0.72), 1));
  };
  const ring = (g, p, r, w, style) => { g.beginPath(); g.arc(p[0], p[1], r, 0, 7); g.lineWidth = w; g.strokeStyle = style; g.stroke(); };
  // The wide light behind the word, as the app draws it (`ui::glow`) with its pad's dot at
  // (0.21, 0.045): a little of each corner's character, the bottom right's (scanlines) most. Soft
  // discs along the strokes, widest first, blended in whole steps of 8 bits as on the app's screen:
  // the rounding is what turns it from lilac to that grey. The light is worked out coarsely, then
  // spread smooth and dithered; the scanlines lie over it in the ground's own colour.
  const GROUND = [5, 5, 15];
  const GLOW = (() => {
    const x = 0.21, y = 0.045, u = (x + 1) / 2, v = (y + 1) / 2, w = [(1 - u) * (1 - v), u * (1 - v), (1 - u) * v, u * v];
    const of = (cs) => [0, 1, 2].map((k) => cs.reduce((s, c, i) => s + w[i] * ((c >> (16 - 8 * k)) & 255), 0));
    const inner = of([0xd2b0ff, 0x7fe3ff, 0x93efb2, 0xffc47a]), outer = of([0xa8bfff, 0xd2b0ff, 0x7fe3ff, 0xff9ed6]);
    const reach = 1 - (1 - x) ** 2, strength = 0.05 + 0.26 * reach, bands = w[1], layers = [];
    for (const [n, share] of [[8, 1 - bands], [5, bands]]) for (let i = n; i > 0; i--) layers.push([i / n, strength * share / n, inner.map((c, k) => mix(c, outer[k], i / n))]);
    // Its radius, in the word's own units (120 points with the word at 0.6 of its size).
    return { layers, r: 200, grain: w[2], scan: w[3], n: Math.round(2600 * w[2] * (0.4 + 0.6 * reach)), inner };
  })();
  const light = document.createElement('canvas'), small_ = document.createElement('canvas'), field = { key: '' };
  const hash = (i, s) => { let h = Math.imul(i, 0x9e3779b9) ^ Math.imul(s, 0x85ebca6b); h ^= h >>> 15; h = Math.imul(h, 0x2c1b3c6d); h ^= h >>> 12; h = Math.imul(h, 0x297a2d39); h ^= h >>> 15; return (h & 0xffffff) / 0x1000000; };
  const shine = (k, dpr) => {
    const key = [k.toFixed(4), dpr, ...bend.flat().map((v) => Math.round(v / 3))].join();
    if (key === field.key) return;
    const r = GLOW.r * k, cell = Math.max(r / 26, 1), pad = r + 2 * cell;
    const strokes = REST.map((s, si) => s.map((p, pi) => { const q = moved(p, WEIGHTS[si][pi]); return [q[0] * k, q[1] * k]; })), flat = strokes.flat();
    let l = 1e9, t = 1e9, rr = -1e9, bb = -1e9;
    for (const [x, y] of flat) { l = Math.min(l, x); rr = Math.max(rr, x); t = Math.min(t, y); bb = Math.max(bb, y); }
    l -= pad; t -= pad; const w = Math.ceil(rr + pad - l), h = Math.ceil(bb + pad - t), cw = Math.ceil(w / cell) + 2, ch = Math.ceil(h / cell) + 2;
    const pts = [], step = Math.max(r / 3, 6), share = step / r;
    for (const s of strokes) {
      let left = step; pts.push(s[0]);
      for (let i = 1; i < s.length; i++) {
        const d = len(s[i - 1], s[i]); let a = left;
        for (; a <= d; a += step) pts.push(mix2(s[i - 1], s[i], a / d));
        left = a - d;
      }
      pts.push(s[s.length - 1]);
    }
    const a = new Float32Array(cw * ch * 3); for (let i = 0; i < a.length; i++) a[i] = GROUND[i % 3];
    for (const [px, py] of pts) {
      const x = (px - l) / cell, y = (py - t) / cell;
      for (const [q, al, c] of GLOW.layers) {
        const R = r * q / cell, o = al * share, k0 = c[0] * o + 0.5, k1 = c[1] * o + 0.5, k2 = c[2] * o + 0.5, n = 1 - o;
        for (let j = Math.max(Math.ceil(y - R), 0); j <= Math.min(y + R, ch - 1); j++) {
          const half = Math.sqrt(R * R - (j - y) ** 2);
          for (let i = Math.max(Math.ceil(x - half), 0), e = Math.min(x + half, cw - 1); i <= e; i++) {
            const z = (j * cw + i) * 3; a[z] = (a[z] * n + k0) | 0; a[z + 1] = (a[z + 1] * n + k1) | 0; a[z + 2] = (a[z + 2] * n + k2) | 0;
          }
        }
      }
    }
    small_.width = w; small_.height = h;
    const g = small_.getContext('2d'), img = g.createImageData(w, h), d = img.data;
    for (let y = 0, o = 0; y < h; y++) {
      const v = y / cell, j = v | 0, fv = v - j;
      for (let x = 0; x < w; x++, o += 4) {
        const u = x / cell, i = u | 0, fu = u - i, z = (j * cw + i) * 3, y2 = z + cw * 3, n = Math.random();
        for (let c = 0; c < 3; c++) d[o + c] = (a[z + c] * (1 - fu) + a[z + 3 + c] * fu) * (1 - fv) + (a[y2 + c] * (1 - fu) + a[y2 + 3 + c] * fu) * fv + n;
        d[o + 3] = 255;
      }
    }
    g.putImageData(img, 0, 0);
    light.width = Math.round(w * dpr); light.height = Math.round(h * dpr);
    const f = light.getContext('2d'); f.scale(dpr, dpr); f.drawImage(small_, 0, 0, w, h);
    for (let i = 0; i < GLOW.n; i++) {
      const p = flat[(hash(i, 1) * flat.length) | 0], e = r * Math.sqrt(hash(i, 2)) * 0.9, th = 6.28319 * hash(i, 3);
      f.fillStyle = i % 2 ? rgba(GROUND, 0.55 * GLOW.grain) : rgba(GLOW.inner, 0.3 * (1 - e / r) * GLOW.grain);
      f.fillRect(p[0] - l + e * Math.cos(th), p[1] - t + e * Math.sin(th), 1, 1);
    }
    f.fillStyle = rgba(GROUND, 0.5 * GLOW.scan);
    for (let y = 0; y < h; y += 4) f.fillRect(0, y, w, 1.6);
    Object.assign(field, { key, k, l, t, w, h });
  };

  // ---- the page, measured (in page coordinates; again whenever it changes size)
  const track = $('.tour'), stops = $$('.stop'), rail = $('.rail'), dot = $('.dot'), beads = $$('.bead'), fade = $('.fade'), homeward = $('.homeward');
  const LAST = stops.length - 1, page = {};
  let W = 0, H = 0, wide = true;
  const box = (el) => { const r = el.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top + scrollY, b: r.bottom + scrollY, w: r.width, h: r.height }; };
  const measure = () => {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    W = document.documentElement.clientWidth; H = window.innerHeight; wide = W > WIDE;
    for (const [c, g] of [[back, bx], [front, fx]]) {
      const w = Math.round(W * dpr), h = Math.round(H * dpr);
      if (c.width !== w || c.height !== h) { c.width = w; c.height = h; c.style.width = W + 'px'; c.style.height = H + 'px'; }
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
    }
    page.mark = box(mark); page.shot = box($('.split')); page.info = box($('.info'));
    const d = box(dot); page.dot = [(d.l + d.r) / 2, (d.t + d.b) / 2];
    page.tour = box(track).t;
    // The first stop's picture stands for every stop's: where it is when its stop is in view.
    const g = box(stops[0].querySelector('figure')), x = track.scrollLeft;
    page.fig = { l: g.l + x, r: g.r + x, w: g.w, t: g.t - page.tour, h: g.h };
    page.beads = beads.map((b) => { const r = b.getBoundingClientRect(); return (r.left + r.right) / 2; });
    // The beads sit midway between the small logo's foot and the highest content of any stop: one
    // height for them all.
    const foot = (wide ? 22 : 18) + (wide ? 244 : 160) / (x1 - x0) * (y1 - y0);
    const content = Math.min(...stops.flatMap((s) => [...s.children].map((e) => box(e).t + s.scrollTop))) - page.tour;
    page.beadY = Math.max((foot + content) / 2, foot + 14); rail.style.top = page.beadY - 15 + 'px';
    wake();
  };
  const beadX = (u) => { u = clamp(u, 0, LAST); const i = Math.min(Math.floor(u), LAST - 1); return mix(page.beads[i], page.beads[i + 1], u - i); };

  // ---- where the visitor is, read once a frame
  // `small`, 0..1: the logo gone from its place at the top to the corner; `tour`, 0..1: from home
  // to the tour; `u`: the stop in view, with its fraction while the stops go by.
  const where = () => {
    const y = scrollY, small = ease(y / Math.max(page.mark.t + page.mark.h * 0.95, 1));
    const from = clamp(page.dot[1] - H * 0.62, 0, page.tour - 2);
    const tour = ease((y - from) / (page.tour - from)), u = clamp(track.scrollLeft / Math.max(track.clientWidth, 1), 0, LAST);
    return { y, small, tour: still.matches ? Math.round(tour) : tour, u: still.matches ? Math.round(u) : u };
  };
  let at = { y: 0, small: 0, tour: 0, u: 0 };

  // ---- springs, all close to critical: they arrive, with at most a breath of overshoot
  const spring = (x, k, z) => ({ x, v: 0, to: x, k, c: 2 * z * Math.sqrt(k) });
  const pair = (p, k, z) => p.map((x) => spring(x, k, z));
  // The outer handles: the tail quick, the first end trailing behind it.
  const tail = pair([10, 4], 120, 0.8), first = pair([-8, 6], 38, 0.72);
  // The long line's knots, from the word to its head: where each believes the page to be. The head
  // goes with the page; the pull runs back along the thread.
  const KNOTS = [70, 62, 58, 88, 150, 420];
  const inTour = KNOTS.map((k) => spring(0, k, 0.95)), atStop = KNOTS.map((k) => spring(0, k, 0.86));
  const springs = [...tail, ...first, ...inTour, ...atStop], fine = new Set([...inTour, ...atStop]);
  const settle = (dt) => {
    let busy = false;
    for (const s of springs) {
      const eps = fine.has(s) ? 0.0004 : 0.04;
      if (Math.abs(s.to - s.x) < eps && Math.abs(s.v) < eps * 12) { s.x = s.to; s.v = 0; continue; }
      s.v += (s.k * (s.to - s.x) - s.c * s.v) * dt; s.x += s.v * dt; busy = true;
    }
    return busy;
  };
  // Where the page draws the outer handles (design units, off their places at rest). In the tour
  // the tail is pulled toward the stop's bead: down for the first ones, out to the right for the
  // last, and further the way the stops are going while they go; the line's first end is held back
  // the other way. Bounded, so the word stays a word.
  const aim = () => {
    const { tour, u } = at, f = u / LAST, lean = clamp((u - atStop[2].x) * 60, -46, 46);
    const t = mix2([10, 4], [mix(16, 122, f) + lean, mix(104, -34, f)], tour);
    const b = mix2([-8, 6], [mix(-22, -104, f) - lean * 0.6, mix(-92, 70, f)], tour);
    tail[0].to = t[0]; tail[1].to = t[1]; first[0].to = b[0]; first[1].to = b[1];
    for (const s of inTour) s.to = tour;
    // Out of the tour there is no stop to come from: the thread takes the one ahead as it is.
    for (const s of atStop) { s.to = u; if (tour === 0) { s.x = u; s.v = 0; } }
  };
  const arrive = () => { for (const s of springs) { s.x = s.to; s.v = 0; } };

  // ---- drawing
  let K = 1, OX = 0, OY = 0, drag = -1, hover = -1, pointed = -1;
  const screen = (p) => [OX + K * p[0], OY + K * p[1]];
  let big = 1;
  const place = () => {
    const m = page.mark, small = at.small; big = Math.min(m.w / (x1 - x0 + 2 * MARGIN), m.h / (y1 - y0 + 2 * MARGIN));
    const w = wide ? 244 : 160, left = wide ? Math.max((W - 1240) / 2, W > 1100 ? 64 : 48) + 10 : 30;
    K = mix(big, w / (x1 - x0), small);
    OX = mix((m.l + m.r) / 2 - big * (x0 + x1) / 2, left - K * x0, small);
    OY = mix(m.t - at.y + m.h / 2 - big * (y0 + y1) / 2, (wide ? 22 : 18) - K * y0, small);
  };

  // The long line: out of the tail and over, a bow to the right, back across, a bow to the left,
  // and in. An s, mirrored. At home it goes in behind the picture above the words, shows its left
  // bow beyond it, and comes out under the words, at the dot. Drawn through knots: a place, the way
  // the line goes there, and where it matters how firmly it holds that way (before it, after it).
  const N = 110;
  // Knots with every hold worked out: a hold never reaches past the next knot along its own way, so
  // there is no bulge and no wobble.
  const held = (knots) => knots.map(([p, way, before, after], i) => {
    const t = unit(way), hold = (q) => { const l = len(p, q); return Math.min(l * 0.52, Math.abs((q[0] - p[0]) * t[0]) + Math.abs((q[1] - p[1]) * t[1])); };
    return [p, Math.atan2(t[1], t[0]), before ?? (i ? hold(knots[i - 1][0]) : 0), after ?? (i + 1 < knots.length ? hold(knots[i + 1][0]) : 0)];
  });
  const through = (knots) => {
    const pts = [knots[0][0]];
    for (let i = 0; i + 1 < knots.length; i++) {
      const [a, wa, , ha] = knots[i], [b, wb, hb] = knots[i + 1];
      const seg = [a, [a[0] + Math.cos(wa) * ha, a[1] + Math.sin(wa) * ha], [b[0] - Math.cos(wb) * hb, b[1] - Math.sin(wb) * hb], b];
      for (let k = 1; k <= N; k++) pts.push(cubic(seg, k / N));
    }
    return pts;
  };
  const long = (p0, dir) => {
    const { y, small } = at, s = page.shot, d = [page.dot[0], page.dot[1] - y], st = s.t - y, sb = s.b - y;
    // Out of the tail the way the pen was going, but never over the window's top edge.
    const top = dir[1] < 0 ? Math.max(p0[1] - 8, 4) / -dir[1] : 1e9;
    const start = (right) => {
      const bow = right - p0[0];
      const over = [p0[0] + bow * mix(0.4, 0.45, small), Math.max(p0[1] - mix(bow * 0.07, 12, small), 12)], l = len(p0, over);
      return [[p0, dir, 0, Math.min(l * mix(0.42, 0.25, small), top)], [over, [1, 0.03], l * 0.45]];
    };
    const t = inTour.map((q) => clamp(q.x, 0, 1.04)), u = atStop.map((q) => q.x), most = Math.max(...t), least = Math.min(...t);
    let home, there;
    if (least < 1) {
      if (wide) {
        const right = Math.min(W - 26, page.info.r + 30), left = Math.max(18, s.l - Math.min(s.l * 0.62, 120)), words = page.info.t - y;
        home = [...start(right),
          [[right, mix(p0[1], words, 0.46)], [-0.03, 1]],
          [[s.r - s.w * 0.12, words - 26], [-1, 0.22], (right - s.r) * 0.8],
          [[left, st + s.h * 0.56], [0, 1], s.h * 0.3, s.h * 0.34],
          [d, [1, -0.12], (d[0] - left) * 0.46],
        ];
      } else {
        home = [...start(W - 9),
          [[W - 9, mix(p0[1], st, 0.5)], [0, 1]],
          [[s.l + s.w * 0.5, st + s.h * 0.5], [-1, 0.42]],
          [[9, mix(sb, d[1], 0.55)], [0, 1]],
          [d, [1, -0.1]],
        ];
      }
      // Scrolled past, home's knots stay in order under the word rather than fold up over it.
      for (let i = 2; i < 5; i++) home[i][0][1] = Math.max(home[i][0][1], home[i - 1][0][1] + H * 0.09);
    }
    if (most > 0) {
      const g = page.fig, by = page.beadY, end = [beadX(u[5]), by];
      if (wide) {
        // Over the beads, down the right, in behind the picture, and up out of it to the bead.
        const right = Math.min(W - 24, g.r + (W - g.r) * 0.42), b3 = beadX(u[3]), b4 = beadX(u[4]), low = g.t + g.h * 0.34, mid = Math.min(Math.max(b3 + 190, g.l + g.w * 0.62), right - 70);
        there = [...start(right),
          [[right, mix(by, low, 0.55) + 8 * Math.sin(u[2] * 1.7)], [-0.02, 1], undefined, (low - by) * 0.34 + g.h * 0.06],
          [[mid, low + g.h * (0.2 + 0.05 * Math.sin(u[3] * 1.2 + 1))], [-1, 0.06], Math.min(g.w * 0.2, (right - mid) * 0.8)],
          [[clamp(b4 + 34, g.l + 22, g.r - 40), g.t + 14], [-0.34, -1]],
          [end, [-0.1, -1], Math.max((g.t - by) * 0.55, 20)],
        ];
      } else {
        // No room to go round: a small s between the word and the beads.
        const right = W - 13, b3 = beadX(u[3]), b4 = beadX(u[4]);
        there = [...start(right),
          [[right, 47], [-0.02, 1]],
          [[mix(right, b3, 0.4), by - 34], [-1, 0.04]],
          [[mix(right, b4, 0.82), by - 29], [-1, 0.16]],
          [end, [-0.12, 1], 12],
        ];
      }
    }
    const a = home && held(home), b = there && held(there);
    if (!a || !b) return through(a || b);
    // One stroke re-shaping, its head first: each knot goes over, and turns to its new way rather
    // than flips, so the line has no corner at any moment.
    return through(a.map((p, i) => {
      const q = b[i], turn = Math.atan2(Math.sin(q[1] - p[1]), Math.cos(q[1] - p[1]));
      return [mix2(p[0], q[0], t[i]), p[1] + turn * t[i], mix(p[2], q[2], t[i]), mix(p[3], q[3], t[i])];
    }));
  };

  const draw = () => {
    place();
    if (drag !== FIRST) bend[FIRST] = [first[0].x, first[1].x];
    if (drag !== TAIL) bend[TAIL] = [tail[0].x, tail[1].x];
    bx.clearRect(0, 0, W, H); fx.clearRect(0, 0, W, H);

    const line = REST.map((s, si) => s.map((p, pi) => screen(moved(p, WEIGHTS[si][pi]))));
    let total = 0; for (const s of line) for (let i = 1; i < s.length; i++) total += len(s[i - 1], s[i]);
    const scale = clamp(K * 2.4, 0.72, 1);
    // The light goes as the word shrinks to its corner: there it lies over the page, and has none.
    if (at.small < 0.98) {
      shine(big, Math.min(window.devicePixelRatio || 1, 2));
      const q = K / field.k; bx.globalAlpha = (1 - at.small) ** 1.5;
      bx.drawImage(light, OX + field.l * q, OY + field.t * q, field.w * q, field.h * q); bx.globalAlpha = 1;
    }

    // The long line first, under the word: in the corner's band over the page, elsewhere behind it.
    const s = line[2], n = s.length, p0 = s[n - 1], pts = long(p0, unit([p0[0] - s[n - 6][0], p0[1] - s[n - 6][1]]));
    // It carries the s's lavender on, into pink at its head.
    const colour = (i) => ink(mix(INK_AT + SPAN, 0.79, Math.min(1.3 * i / pts.length, 1)));
    const over = (i) => at.small * (1 - ease((pts[i][1] - (wide ? 104 : 118)) / 30));
    // Where it passes from one to the other both are whole: no dim spot.
    tube(bx, pts, scale, colour, (i) => Math.min(2 - 2 * over(i), 1));
    tube(fx, pts, scale, colour, (i) => Math.min(2 * over(i), 1));

    // The beads: quiet rings; the one the head comes to opens and lights as it arrives.
    const shown = ease(inTour[5].x), head = pts[pts.length - 1], pink = colour(pts.length);
    // Under the fade at the top they would drown: there they are the front's to draw.
    const top = over(pts.length - 1) > 0.5 ? fx : bx;
    if (shown > 0.002) {
      page.beads.forEach((x, i) => {
        const near = Math.exp(-((atStop[5].x - i) ** 2) / 0.16), p = [x, page.beadY], lit = i === pointed ? 0.25 : 0;
        if (near > 0.01) { disc(fx, p, 17, rgba(pink, 0.05 * near * shown)); disc(fx, p, 12, rgba(pink, 0.07 * near * shown)); }
        const c = [242, 240, 255].map((v, k) => mix(v, toWhite(pink, 0.35)[k], near));
        ring(fx, p, 2.6 + 4.9 * near + 3 * lit, 1.1, rgba(c, (0.36 + 0.34 * near + lit) * shown));
      });
    }
    bead(top, head, mix(4.4, 3.1, shown), pink);

    // The link's own dot is this head at rest: it goes out as the head leaves and lights as it lands.
    dot.style.opacity = shown > 0 ? clamp(1 - len(head, [page.dot[0], page.dot[1] - at.y]) / 90, 0, 1).toFixed(3) : 1;

    let run = 0;
    line.forEach((q) => {
      const al = [run]; for (let i = 1; i < q.length; i++) { run += len(q[i - 1], q[i]); al.push(run); }
      tube(fx, q, scale, (i) => ink(INK_AT + SPAN * al[i] / total));
      for (const k of [0, q.length - 1]) {
        const c = ink(INK_AT + SPAN * al[k] / total);
        disc(fx, q[k], 4.6 * scale, rgba(c, 0.06)); disc(fx, q[k], 3.2 * scale, rgba(c, 0.1)); disc(fx, q[k], 1.6 * scale, rgba(toWhite(c, 0.6), 1));
      }
    });
    // The handles: small open rings, the line showing through; lit under the pointer.
    HANDLES.forEach((_, i) => {
      const p = screen(handleAt(i)), on = i === hover || i === drag;
      grips[i].style.transform = `translate(${p[0].toFixed(1)}px,${p[1].toFixed(1)}px)`;
      if (on) bead(fx, p, 3.4 * scale, [200, 180, 255]);
      ring(fx, p, (on ? 6 : 3.3) * scale, 1.1 * scale, `rgba(242,240,255,${on ? 0.9 : 0.66})`);
    });

    fade.style.opacity = at.small;
    rail.classList.toggle('on', at.tour > 0.5);
    homeward.classList.toggle('on', at.small > 0.9);
    const [hx, hy] = screen([x0, y0]);
    Object.assign(homeward.style, { transform: `translate(${hx}px,${hy}px)`, width: K * (x1 - x0) + 'px', height: K * (y1 - y0) + 'px' });
  };
  beads.forEach((b, i) => {
    b.addEventListener('pointerenter', () => { pointed = i; wake(); });
    b.addEventListener('pointerleave', () => { pointed = -1; wake(); });
  });

  // ---- the loop: runs while something moves, then stops
  let asked = 0, last = 0;
  const tick = (now) => {
    asked = 0;
    const dt = last ? Math.min((now - last) / 1000, 0.05) : 1 / 60; last = now;
    at = where(); aim();
    let busy = false;
    if (still.matches) arrive();
    else for (let left = dt; left > 1e-6; left -= 1 / 240) busy = settle(Math.min(left, 1 / 240));
    draw();
    if (busy) wake(); else last = 0;
  };
  function wake() { if (!asked) asked = requestAnimationFrame(tick); }

  // ---- the handles, to drag. The outer two go back to where the page holds them.
  const grips = HANDLES.map((_, i) => {
    const el = document.createElement('div');
    el.className = 'grip'; el.setAttribute('aria-hidden', 'true');
    document.body.append(el);
    let off = [0, 0];
    el.addEventListener('pointerdown', (e) => {
      const p = screen(handleAt(i)); off = [p[0] - e.clientX, p[1] - e.clientY];
      drag = i; el.setPointerCapture(e.pointerId); e.preventDefault(); wake();
    });
    el.addEventListener('pointermove', (e) => {
      if (drag !== i) return;
      const x = clamp(e.clientX + off[0], 8, W - 8), y = clamp(e.clientY + off[1], 8, H - 8);
      bendTo(i, [(x - OX) / K, (y - OY) / K]); wake();
    });
    const drop = () => {
      if (drag !== i) return;
      drag = -1;
      if (i === FIRST) first.forEach((s, k) => { s.x = bend[i][k]; });
      if (i === TAIL) tail.forEach((s, k) => { s.x = bend[i][k]; });
      wake();
    };
    el.addEventListener('pointerup', drop);
    el.addEventListener('pointercancel', drop);
    el.addEventListener('pointerenter', () => { hover = i; wake(); });
    el.addEventListener('pointerleave', () => { if (hover === i) { hover = -1; wake(); } });
    return el;
  });

  addEventListener('scroll', wake, { passive: true });
  track.addEventListener('scroll', wake, { passive: true });
  addEventListener('resize', measure);
  addEventListener('load', measure);
  still.addEventListener('change', wake);
  if (document.fonts) document.fonts.ready.then(measure);
  if (window.ResizeObserver) new ResizeObserver(measure).observe($('.home'));
  if (window.IntersectionObserver) new IntersectionObserver(([e]) => e.target.classList.toggle('seen', e.isIntersecting)).observe($('.dot'));
  measure();
  // On arrival the line is already where the page is: no travel from the top.
  const here = () => { at = where(); aim(); arrive(); wake(); };
  addEventListener('tour:there', here);
  here();
})();

// The tour: home above, the stops side by side below it. The browser scrolls and snaps; this adds
// the wheel, the keys, the links and the address.
(() => {
  const track = document.querySelector('.tour'), stops = [...track.querySelectorAll('.stop')];
  const beads = [...document.querySelectorAll('.bead')], ids = ['home', ...stops.map((s) => s.id)];
  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  const top = () => track.getBoundingClientRect().top;
  // Which place is in view: 0 home, then the stops.
  const current = () => (top() > innerHeight * 0.5 ? 0 : 1 + Math.min(Math.max(Math.round(track.scrollLeft / track.clientWidth), 0), stops.length - 1));
  const named = () => Math.max(ids.indexOf(decodeURIComponent(location.hash.slice(1))), 0);
  const address = (n) => (n ? '#' + ids[n] : location.pathname + location.search);

  const [prev, next] = ['.prev', '.next'].map((q) => document.querySelector('.rail ' + q));

  // Goes to place n. From home the stop is put in place first, then the page glides down to it.
  // `goal` is where it is going, until it is there.
  let goal = -1, goalTimer = 0;
  const glide = () => (still.matches ? 'instant' : 'smooth');
  const toward = (n) => { goal = n; clearTimeout(goalTimer); goalTimer = setTimeout(() => { goal = -1; }, 1000); };
  const go = (n, behavior = glide()) => {
    const down = top() + scrollY;
    toward(n);
    // Only what is not there yet is moved: a scroll asked for where the browser is about to snap,
    // or has, would fight it.
    const left = (n - 1) * track.clientWidth;
    if (n && Math.abs(track.scrollLeft - left) > 1) track.scrollTo({ left, behavior: current() ? behavior : 'instant' });
    if (Math.abs(scrollY - (n ? down : 0)) > 1) scrollTo({ top: n ? down : 0, behavior });
  };
  // Up out of the tour: to the foot of home, where the dot is.
  const leave = () => { toward(0); scrollTo({ top: Math.max(top() + scrollY - innerHeight, 0), behavior: glide() }); };
  const visit = (n) => {
    if (n !== named()) history.pushState(null, '', address(n));
    go(n);
  };
  const show = () => {
    const n = current();
    beads.forEach((b, i) => { if (i === n - 1) b.setAttribute('aria-current', 'true'); else b.removeAttribute('aria-current'); });
    prev.setAttribute('aria-disabled', n < 2); next.setAttribute('aria-disabled', n === stops.length);
    return n;
  };

  // Once the page rests: it is not left between home and the tour, and the address names the place
  // in view. Leaving home (or coming back) by scrolling is a step in the history; stop to stop is
  // not. The stops themselves are the browser's to settle.
  let timer = 0, touching = false, inside = false;
  const rested = () => {
    if (touching) return;
    const t = top();
    // Part way, it goes on the way it was going: a small push out of the tour is enough.
    if (t > 2 && t < innerHeight * (inside ? 0.98 : 0.5) && goal !== 0) {
      if (inside && t > innerHeight * 0.14) leave(); else scrollTo({ top: t + scrollY, behavior: glide() });
      return;
    }
    const n = show(), was = named();
    inside = n > 0;
    if (n !== was) history[(n === 0) !== (was === 0) ? 'pushState' : 'replaceState'](null, '', address(n));
  };
  const later = () => { show(); clearTimeout(timer); timer = setTimeout(rested, 180); };
  addEventListener('scroll', later, { passive: true });
  track.addEventListener('scroll', later, { passive: true });
  addEventListener('touchstart', () => { touching = true; }, { passive: true });
  for (const k of ['touchend', 'touchcancel']) addEventListener(k, (e) => { touching = e.touches.length > 0; later(); }, { passive: true });

  // The wheel, a gesture at a time: a run of events with no pause in it, a trackpad's glide after
  // the fingers have left included. Its first event says what it is, and that holds to its end
  // (browsers decide by the first one too whether a gesture can be taken over):
  //   side  sideways: the browser's own scrolling and snapping, untouched;
  //   step  up or down in the tour: one stop, or home from the first;
  //   page  anything else, begun on home for one: the browser's own.
  const PAUSE = 170;
  let kind = '', lastAt = -1e9, lastD = 0, peak = 0, low = 1e9, sum = 0, armed = true, steppedAt = 0, from = 0, went = 0, after = 0;
  const step = (way) => {
    armed = false; steppedAt = lastAt; peak = 0; low = 1e9;
    const to = (goal > 0 ? goal : current()) + way;
    if (to > stops.length) return;
    if (to > 0) go(to); else leave();
  };
  // Some browsers snap a sideways wheel back between its notches (a trackpad they follow). Once such
  // a gesture is over, the track at rest where it was though it was pushed, it goes on by one.
  const nudge = (tries) => {
    const off = Math.abs(track.scrollLeft - from * track.clientWidth);
    went = Math.max(went, off);
    if (goal >= 0 || Math.abs(top()) > 2 || Math.abs(sum) < 40 || went > Math.abs(sum) * 0.5) return;
    if (off > 2) { if (tries) after = setTimeout(nudge, 90, tries - 1); return; }
    go(Math.min(Math.max(from + 1 + Math.sign(sum), 1), stops.length));
  };
  addEventListener('wheel', (e) => {
    if (e.ctrlKey) return;
    // Lines and pages are read as pixels (the mode first: some browsers convert if it is not asked).
    const unit = e.deltaMode === 1 ? 18 : e.deltaMode === 2 ? innerHeight : 1, dx = e.deltaX * unit, dy = e.deltaY * unit;
    const now = performance.now(), begins = now - lastAt > PAUSE;
    lastAt = now;
    if (begins) {
      const here = Math.abs(top()) < 2, stop = e.target.closest?.('.stop'), box = e.target.closest?.('.term');
      const room = (el) => el && (dy > 0 ? el.scrollTop + el.clientHeight < el.scrollHeight - 1 : el.scrollTop > 0);
      kind = Math.abs(dx) > Math.abs(dy) ? 'side' : here && !room(stop) && !room(box) ? 'step' : 'page';
      sum = 0; armed = true; went = 0; from = Math.round(track.scrollLeft / track.clientWidth);
    }
    clearTimeout(after);
    if (kind === 'side') {
      sum += dx; went = Math.max(went, Math.abs(track.scrollLeft - from * track.clientWidth));
      after = setTimeout(nudge, PAUSE + 20, 8);
      return;
    }
    if (kind !== 'step') return;
    if (e.cancelable) e.preventDefault();
    const d = Math.abs(dy);
    // Still the same gesture, but a new push: it grows again after dying away (a glide only dies
    // away), or a notched wheel is being turned on and on.
    if (!armed) {
      peak = Math.max(peak, d); if (d < peak * 0.6) low = Math.min(low, d);
      if (now - steppedAt > 420 && ((d >= 30 && d > low * 1.8) || (d >= 50 && d === lastD))) { armed = true; sum = 0; }
    }
    lastD = d; sum += dy;
    if (armed && Math.abs(sum) >= 6) step(Math.sign(sum));
  }, { passive: false });

  // Quick presses count on from the stop last asked for, not from where the page has got to.
  addEventListener('keydown', (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    const from = goal >= 0 ? goal : current(), to = Math.min(Math.max(from + step, 0), stops.length);
    if (to !== from) visit(to);
  });
  for (const [b, way] of [[prev, -1], [next, 1]]) b.addEventListener('click', () => {
    const to = (goal > 0 ? goal : current()) + way;
    if (to > 0 && to <= stops.length) visit(to);
  });
  document.addEventListener('click', (e) => {
    const a = e.target.closest('a[href^="#"]');
    if (!a || e.defaultPrevented || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const n = ids.indexOf(a.getAttribute('href').slice(1));
    if (n < 0) return;
    e.preventDefault(); visit(n);
    // Tabbing goes on from the place gone to (`detail` 0: pressed from the keyboard).
    if (n && !e.detail && !a.closest('.rail')) { stops[n - 1].tabIndex = -1; stops[n - 1].focus({ preventScroll: true }); }
  });

  // The browser's back and forward, an address opened at a stop, a window changing size.
  if ('scrollRestoration' in history) history.scrollRestoration = 'manual';
  addEventListener('popstate', () => go(named()));
  addEventListener('resize', () => { if (named()) go(named(), 'instant'); });
  const land = () => { if (named()) go(named(), 'instant'); show(); dispatchEvent(new Event('tour:there')); };
  land();
  addEventListener('load', land, { once: true });
})();

// The dark and light pictures, one over the other: drag the line between them.
(() => {
  const split = document.querySelector('.split'), bar = split.querySelector('.bar');
  let x = 66, held = false;
  const set = (v) => {
    x = Math.min(Math.max(v, 0), 100);
    split.style.setProperty('--x', x + '%');
    bar.setAttribute('aria-valuenow', Math.round(x)); bar.setAttribute('aria-valuetext', Math.round(x) + '% dark');
  };
  const at = (e) => { const r = split.getBoundingClientRect(); set((e.clientX - r.left) / r.width * 100); };
  split.addEventListener('pointerdown', (e) => {
    if (e.button) return;
    held = true; split.classList.add('held'); split.setPointerCapture(e.pointerId); at(e);
  });
  split.addEventListener('pointermove', (e) => { if (held) at(e); });
  const drop = () => { held = false; split.classList.remove('held'); };
  split.addEventListener('pointerup', drop);
  split.addEventListener('pointercancel', drop);
  bar.addEventListener('keydown', (e) => {
    const to = { ArrowLeft: x - 4, ArrowRight: x + 4, ArrowDown: x - 4, ArrowUp: x + 4, PageDown: x - 20, PageUp: x + 20, Home: 0, End: 100 }[e.key];
    if (to === undefined) return;
    e.preventDefault(); set(to);
  });
})();

// The download buttons, from the block at the top.
(() => {
  for (const a of document.querySelectorAll('.downloads a')) {
    const { label, href, note } = DOWNLOADS[a.dataset.platform], text = a.querySelector('span'), small = a.querySelector('small');
    text.firstChild.data = label; small.textContent = href ? note : note + ' · coming soon';
    if (href) { a.href = href; a.removeAttribute('aria-disabled'); }
  }
  document.getElementById('version').textContent = 'version ' + DOWNLOADS.version;
})();
